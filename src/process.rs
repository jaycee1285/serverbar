use crate::config::ProcessConfig;
use serde::{Deserialize, Serialize};
use std::fs;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use tracing::{debug, info, warn};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProcessStatus {
    Running,
    Stopped,
    Unknown,
}

/// Status check policy: run the user's status command first; if it doesn't exit 0,
/// fall back to a /proc scan for any process whose joined command line contains
/// the launch command.
///
/// We deliberately avoid `pgrep`/`pkill` because:
///   * they're external binaries that can be missing from PATH at runtime
///     (especially when serverbar is launched outside a shell);
///   * `pgrep -f` treats its argument as a regex, where dots/brackets in
///     paths produce surprising matches;
///   * scanning /proc directly is just as fast for the cardinalities we care
///     about and gives clean substring semantics.
pub fn check_status_blocking(p: &ProcessConfig) -> ProcessStatus {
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
                "status_command exited nonzero; falling back to /proc scan"
            ),
            Err(e) => warn!(
                nickname = %p.nickname,
                error = ?e,
                "status_command failed to spawn; falling back to /proc scan"
            ),
        }
    }

    let pattern = p.launch_command.trim();
    if pattern.is_empty() {
        debug!(nickname = %p.nickname, "no launch_command pattern → Stopped");
        return ProcessStatus::Stopped;
    }

    let self_pid = std::process::id();
    let matches = scan_proc_for_pattern(pattern, Some(self_pid));
    debug!(
        nickname = %p.nickname,
        pattern,
        match_count = matches.len(),
        "/proc scan complete"
    );
    if matches.is_empty() {
        ProcessStatus::Stopped
    } else {
        ProcessStatus::Running
    }
}

pub fn start(p: &ProcessConfig) -> std::io::Result<()> {
    if check_status_blocking(p) == ProcessStatus::Running {
        warn!(nickname = %p.nickname, "process already running; skipping launch");
        return Ok(());
    }
    let mut cmd = Command::new("sh");
    cmd.arg("-c")
        .arg(&p.launch_command)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // Detach into a new session so the child outlives serverbar.
    unsafe {
        cmd.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    cmd.spawn()?;
    info!(nickname = %p.nickname, cmd = %p.launch_command, "started");
    Ok(())
}

pub fn stop(p: &ProcessConfig) -> std::io::Result<()> {
    let pattern = p.launch_command.trim();
    if pattern.is_empty() {
        return Ok(());
    }
    let self_pid = std::process::id();
    let pids = scan_proc_for_pattern(pattern, Some(self_pid));
    let mut killed = 0usize;
    for pid in &pids {
        // Safety: libc::kill is safe to call with arbitrary pid; signal
        // delivery may fail if the process is gone or owned by another user.
        let rc = unsafe { libc::kill(*pid as libc::pid_t, libc::SIGTERM) };
        if rc == 0 {
            killed += 1;
        }
    }
    info!(
        nickname = %p.nickname,
        pattern,
        matched = pids.len(),
        killed,
        "stop: SIGTERM via /proc scan"
    );
    Ok(())
}

/// Scan `/proc/<pid>/cmdline` for entries whose joined command line contains
/// `pattern` as a substring. Optionally exclude `excluded_pid` (typically self).
///
/// Pids 1 (init) and 2 (kthreadd) are excluded as a safety measure — we should
/// never be matching system processes in this app's domain.
fn scan_proc_for_pattern(pattern: &str, excluded_pid: Option<u32>) -> Vec<u32> {
    let mut out = Vec::new();
    let entries = match fs::read_dir("/proc") {
        Ok(d) => d,
        Err(e) => {
            warn!(error = ?e, "failed to read /proc");
            return out;
        }
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        let Ok(pid) = name_str.parse::<u32>() else {
            continue;
        };
        if pid <= 2 {
            continue;
        }
        if Some(pid) == excluded_pid {
            continue;
        }
        let cmdline_path: PathBuf = entry.path().join("cmdline");
        let Ok(bytes) = fs::read(&cmdline_path) else {
            continue;
        };
        // /proc/<pid>/cmdline is null-separated argv; join with spaces.
        let joined: String = bytes
            .split(|&b| b == 0)
            .map(|seg| String::from_utf8_lossy(seg).into_owned())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        if joined.contains(pattern) {
            out.push(pid);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn cfg(launch: &str, status_cmd: &str) -> ProcessConfig {
        ProcessConfig {
            nickname: "test".into(),
            launch_command: launch.into(),
            status_command: status_cmd.into(),
            poll_minutes: 1,
        }
    }

    /// Spawn a real long-running `sleep` with a unique-enough duration token,
    /// then verify check_status_blocking finds it via /proc scan.
    #[test]
    fn proc_scan_detects_running_process() {
        let unique_secs = "987654321";
        let mut child = Command::new("sleep")
            .arg(unique_secs)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn sleep");
        std::thread::sleep(Duration::from_millis(150));

        let pattern = format!("sleep {unique_secs}");
        let result = check_status_blocking(&cfg(&pattern, ""));
        let _ = child.kill();
        let _ = child.wait();
        assert_eq!(result, ProcessStatus::Running, "pattern: {pattern}");
    }

    #[test]
    fn proc_scan_returns_stopped_when_no_match() {
        let pat = "sb-test-nonexistent-pattern-xyzzy-01928374";
        assert_eq!(check_status_blocking(&cfg(pat, "")), ProcessStatus::Stopped);
    }

    /// Critical: serverbar should not match itself when scanning /proc, even
    /// if the launch_command happens to occur somewhere in its own argv
    /// (e.g. via `cargo run -- status` after the user typed the pattern).
    #[test]
    fn proc_scan_excludes_self() {
        // Use the test binary's own basename in the pattern. If the scan
        // didn't exclude self, this would match (the test process is alive).
        let exe = std::env::current_exe().unwrap();
        let basename = exe.file_name().unwrap().to_string_lossy().into_owned();
        let result = check_status_blocking(&cfg(&basename, ""));
        // We can't strictly require Stopped (other test processes might have
        // the same name) but at minimum the scan-self exclusion should
        // prevent the test process from being a positive match by itself.
        // Spot-check via the helper directly:
        let matches = scan_proc_for_pattern(&basename, Some(std::process::id()));
        assert!(
            !matches.contains(&std::process::id()),
            "self-pid should be excluded"
        );
        // result is whatever the system says; the assertion above is the real one.
        let _ = result;
    }

    #[test]
    fn status_command_success_marks_running() {
        assert_eq!(
            check_status_blocking(&cfg("sb-test-bogus-launch-cmd-9988", "true")),
            ProcessStatus::Running
        );
    }

    #[test]
    fn status_command_failure_falls_back_to_proc_scan() {
        assert_eq!(
            check_status_blocking(&cfg("sb-test-bogus-launch-cmd-7766", "false")),
            ProcessStatus::Stopped
        );
    }

    #[test]
    fn empty_status_command_uses_proc_scan_directly() {
        assert_eq!(
            check_status_blocking(&cfg("sb-test-bogus-launch-cmd-5544", "   ")),
            ProcessStatus::Stopped
        );
    }
}
