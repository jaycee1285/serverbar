use crate::config::ProcessConfig;
use serde::{Deserialize, Serialize};
use std::process::{Command, Stdio};
use tracing::{debug, info, warn};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProcessStatus {
    Running,
    Stopped,
    Unknown,
}

/// Status check policy: prefer systemd user units as the source of truth.
/// A user-provided `status_command` remains available as a compatibility
/// fallback for entries that do not map cleanly to a systemd unit yet.
pub fn check_status_blocking(p: &ProcessConfig) -> ProcessStatus {
    let unit = unit_name(p);
    match Command::new("systemctl")
        .args(["--user", "is-active", "--quiet", &unit])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
    {
        Ok(s) if s.success() => {
            debug!(nickname = %p.nickname, unit, "systemd unit is active");
            return ProcessStatus::Running;
        }
        Ok(s) => debug!(
            nickname = %p.nickname,
            unit,
            code = s.code(),
            "systemd unit is inactive"
        ),
        Err(e) => warn!(
            nickname = %p.nickname,
            unit,
            error = ?e,
            "systemctl failed; falling back to status_command"
        ),
    }

    let trimmed = p.status_command.trim();
    if !trimmed.is_empty() {
        match Command::new("sh")
            .arg("-c")
            .arg(trimmed)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
        {
            Ok(s) if s.success() => {
                debug!(nickname = %p.nickname, "status_command exited 0 → Running");
                return ProcessStatus::Running;
            }
            Ok(s) => debug!(
                nickname = %p.nickname,
                code = s.code(),
                "status_command exited nonzero"
            ),
            Err(e) => warn!(
                nickname = %p.nickname,
                error = ?e,
                "status_command failed to spawn"
            ),
        }
    }

    ProcessStatus::Stopped
}

pub fn start(p: &ProcessConfig) -> std::io::Result<()> {
    if check_status_blocking(p) == ProcessStatus::Running {
        warn!(nickname = %p.nickname, "process already running; skipping launch");
        return Ok(());
    }
    let unit = unit_name(p);
    let unit_arg = unit.trim_end_matches(".service");
    let status = Command::new("systemd-run")
        .args([
            "--user",
            "--unit",
            unit_arg,
            "--collect",
            "--property",
            "KillMode=control-group",
            "--property",
            "Restart=no",
            "sh",
            "-lc",
            &p.launch_command,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;

    if !status.success() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::Other,
            format!("systemd-run failed for {unit}"),
        ));
    }

    info!(nickname = %p.nickname, unit, cmd = %p.launch_command, "started transient user service");
    Ok(())
}

pub fn stop(p: &ProcessConfig) -> std::io::Result<()> {
    let unit = unit_name(p);
    let status = Command::new("systemctl")
        .args(["--user", "stop", &unit])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;

    if !status.success() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::Other,
            format!("systemctl --user stop failed for {unit}"),
        ));
    }

    info!(
        nickname = %p.nickname,
        unit,
        "stopped user service"
    );
    Ok(())
}

fn unit_name(p: &ProcessConfig) -> String {
    let configured = p.unit_name.as_deref().unwrap_or("").trim();
    let raw = if configured.is_empty() {
        format!("serverbar-{}", slugify_unit_part(&p.nickname))
    } else {
        configured.to_string()
    };

    if raw.ends_with(".service") {
        raw
    } else {
        format!("{raw}.service")
    }
}

fn slugify_unit_part(input: &str) -> String {
    let mut slug = String::new();
    let mut last_was_dash = false;

    for c in input.chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
            last_was_dash = false;
        } else if !last_was_dash {
            slug.push('-');
            last_was_dash = true;
        }
    }

    let trimmed = slug.trim_matches('-');
    if trimmed.is_empty() {
        "process".to_string()
    } else {
        trimmed.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(launch: &str, status_cmd: &str) -> ProcessConfig {
        ProcessConfig {
            nickname: "test".into(),
            unit_name: Some(format!("serverbar-test-{}", std::process::id())),
            launch_command: launch.into(),
            status_command: status_cmd.into(),
            poll_minutes: 1,
        }
    }

    #[test]
    fn default_unit_name_is_stable_and_service_suffixed() {
        let mut p = cfg("sleep 1", "");
        p.nickname = "Open Swarm!".into();
        p.unit_name = None;
        assert_eq!(unit_name(&p), "serverbar-open-swarm.service");
    }

    #[test]
    fn configured_unit_name_adds_service_suffix() {
        let mut p = cfg("sleep 1", "");
        p.unit_name = Some("my-worker".into());
        assert_eq!(unit_name(&p), "my-worker.service");
    }

    #[test]
    fn configured_unit_name_preserves_service_suffix() {
        let mut p = cfg("sleep 1", "");
        p.unit_name = Some("my-worker.service".into());
        assert_eq!(unit_name(&p), "my-worker.service");
    }

    #[test]
    fn status_command_success_marks_running() {
        assert_eq!(
            check_status_blocking(&cfg("sb-test-bogus-launch-cmd-9988", "true")),
            ProcessStatus::Running
        );
    }

    #[test]
    fn status_command_failure_marks_stopped() {
        assert_eq!(
            check_status_blocking(&cfg("sb-test-bogus-launch-cmd-7766", "false")),
            ProcessStatus::Stopped
        );
    }

    #[test]
    fn empty_status_command_marks_stopped_when_unit_is_inactive() {
        assert_eq!(
            check_status_blocking(&cfg("sb-test-bogus-launch-cmd-5544", "   ")),
            ProcessStatus::Stopped
        );
    }
}
