use gtk::prelude::*;
use std::sync::{Arc, Mutex, OnceLock};
use tokio::runtime::Handle;
use tokio::sync::Notify;
use tracing::{error, info, warn};
use tracing_subscriber::EnvFilter;

mod config;
mod dialog;
mod process;
mod state;
mod tray;

use crate::config::{ProcessConfig, StoredConfig};
use crate::process::ProcessStatus;
use crate::state::{AppState, ManagedProcess, SharedState};
use crate::tray::{ServerbarTray, TrayEvent};

const APP_ID: &str = "com.johncurran.Serverbar";

static RT_HANDLE: OnceLock<Handle> = OnceLock::new();
fn rt() -> &'static Handle {
    RT_HANDLE.get().expect("tokio runtime not initialized")
}

fn main() -> glib::ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("serverbar=info")),
        )
        .init();

    let mut args = std::env::args().skip(1);
    if let Some(sub) = args.next() {
        match sub.as_str() {
            "status" => return run_status_subcommand(),
            other => {
                eprintln!("unknown subcommand: {other}");
                eprintln!("usage: serverbar [status]");
                return glib::ExitCode::FAILURE;
            }
        }
    }

    // GTK Application enforces single-instance via D-Bus name acquisition on APP_ID.
    let app = gtk::Application::new(Some(APP_ID), gio::ApplicationFlags::FLAGS_NONE);
    app.connect_activate(on_activate);
    app.run()
}

fn run_status_subcommand() -> glib::ExitCode {
    let stored = config::load();
    let mut active = Vec::new();
    let mut inactive = Vec::new();
    for cfg in &stored.processes {
        match process::check_status_blocking(cfg) {
            ProcessStatus::Running => active.push(cfg.nickname.clone()),
            ProcessStatus::Stopped | ProcessStatus::Unknown => inactive.push(cfg.nickname.clone()),
        }
    }
    let body = format_status_body(&active, &inactive);
    println!("{body}");
    if let Err(e) = std::process::Command::new("notify-send")
        .args(["-a", "serverbar", "Serverbar", &body])
        .status()
    {
        warn!(error = ?e, "notify-send failed; is libnotify installed?");
    }
    glib::ExitCode::SUCCESS
}

fn format_status_body(active: &[String], inactive: &[String]) -> String {
    if active.is_empty() && inactive.is_empty() {
        return "(no processes configured)".into();
    }
    let running = if active.is_empty() {
        "Running: (none)".to_string()
    } else {
        format!("Running: {}", active.join(", "))
    };
    let stopped = if inactive.is_empty() {
        "Stopped: (none)".to_string()
    } else {
        format!("Stopped: {}", inactive.join(", "))
    };
    format!("{running}\n{stopped}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_differentiates_running_and_stopped() {
        let body = format_status_body(
            &["openswarm".to_string()],
            &["ping".to_string(), "tailscale".to_string()],
        );
        assert!(body.contains("Running: openswarm"), "got: {body}");
        assert!(body.contains("Stopped: ping, tailscale"), "got: {body}");
    }

    #[test]
    fn format_handles_empty_running() {
        let body = format_status_body(&[], &["ping".to_string()]);
        assert!(body.contains("Running: (none)"), "got: {body}");
        assert!(body.contains("Stopped: ping"), "got: {body}");
    }

    #[test]
    fn format_handles_empty_stopped() {
        let body = format_status_body(&["openswarm".to_string()], &[]);
        assert!(body.contains("Running: openswarm"), "got: {body}");
        assert!(body.contains("Stopped: (none)"), "got: {body}");
    }

    #[test]
    fn format_handles_no_processes() {
        let body = format_status_body(&[], &[]);
        assert!(body.contains("no processes"), "got: {body}");
    }
}

fn on_activate(app: &gtk::Application) {
    // Re-activations (e.g. second invocation) just no-op; we set up exactly once.
    static STARTED: OnceLock<()> = OnceLock::new();
    if STARTED.set(()).is_err() {
        return;
    }

    let stored = config::load();
    let processes: Vec<ManagedProcess> = stored
        .processes
        .into_iter()
        .map(|cfg| ManagedProcess {
            config: cfg,
            status: ProcessStatus::Unknown,
            kick: Arc::new(Notify::new()),
        })
        .collect();
    let state: SharedState = Arc::new(Mutex::new(AppState { processes }));

    let (tx, rx) = async_channel::unbounded::<TrayEvent>();

    // Background tokio runtime hosts ksni service and per-process pollers.
    let state_for_rt = state.clone();
    let tx_for_rt = tx.clone();
    let (handle_tx, handle_rx) =
        std::sync::mpsc::sync_channel::<ksni::Handle<ServerbarTray>>(1);
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("failed to build tokio runtime");
        let _ = RT_HANDLE.set(rt.handle().clone());
        rt.block_on(async move {
            let tray = ServerbarTray {
                processes: snapshot_processes(&state_for_rt),
                events: tx_for_rt,
                tick: 0,
            };
            let service = ksni::TrayService::new(tray);
            let handle = service.handle();
            service.spawn();
            let _ = handle_tx.send(handle.clone());

            let nicknames: Vec<String> = state_for_rt
                .lock()
                .unwrap()
                .snapshot_configs()
                .into_iter()
                .map(|c| c.nickname)
                .collect();
            for nick in nicknames {
                spawn_poller(state_for_rt.clone(), handle.clone(), nick);
            }

            std::future::pending::<()>().await;
        });
    });

    let tray_handle = handle_rx
        .recv()
        .expect("tray runtime failed to start");

    // Keep the application alive even though we don't open a window at startup.
    // The guard is intentionally leaked: we want the hold to last the process lifetime.
    std::mem::forget(app.hold());

    let app_weak = app.downgrade();
    let state_for_events = state.clone();
    let handle_for_events = tray_handle.clone();
    glib::spawn_future_local(async move {
        while let Ok(event) = rx.recv().await {
            let Some(app) = app_weak.upgrade() else { break };
            handle_event(event, &app, &state_for_events, &handle_for_events);
        }
    });
}

fn handle_event(
    event: TrayEvent,
    app: &gtk::Application,
    state: &SharedState,
    tray_handle: &ksni::Handle<ServerbarTray>,
) {
    match event {
        TrayEvent::AddProcess => {
            let state_for_dlg = state.clone();
            let handle_for_dlg = tray_handle.clone();
            dialog::open(app, move |cfg| {
                add_new_process(cfg, &state_for_dlg, &handle_for_dlg);
            });
        }
        TrayEvent::Start(nickname) => {
            if let Some(cfg) = config_for(state, &nickname) {
                if let Err(e) = process::start(&cfg) {
                    warn!(error = ?e, %nickname, "failed to start");
                }
                kick(state, &nickname);
            }
        }
        TrayEvent::Stop(nickname) => {
            if let Some(cfg) = config_for(state, &nickname) {
                if let Err(e) = process::stop(&cfg) {
                    warn!(error = ?e, %nickname, "failed to stop");
                }
                kick(state, &nickname);
            }
        }
        TrayEvent::Refresh => {
            info!("refresh requested; kicking all pollers");
            let s = state.lock().unwrap();
            for p in &s.processes {
                p.kick.notify_one();
            }
        }
        TrayEvent::Quit => {
            info!("quit requested from tray");
            app.quit();
        }
    }
}

fn config_for(state: &SharedState, nickname: &str) -> Option<ProcessConfig> {
    state.lock().unwrap().find(nickname).map(|p| p.config.clone())
}

fn kick(state: &SharedState, nickname: &str) {
    if let Some(p) = state.lock().unwrap().find(nickname) {
        p.kick.notify_one();
    }
}

fn add_new_process(
    cfg: ProcessConfig,
    state: &SharedState,
    tray_handle: &ksni::Handle<ServerbarTray>,
) {
    {
        let mut s = state.lock().unwrap();
        if s.find(&cfg.nickname).is_some() {
            warn!(nickname = %cfg.nickname, "duplicate nickname; ignoring");
            return;
        }
        s.processes.push(ManagedProcess {
            config: cfg.clone(),
            status: ProcessStatus::Unknown,
            kick: Arc::new(Notify::new()),
        });
    }

    persist(state);
    push_snapshot(state, tray_handle);

    spawn_poller(state.clone(), tray_handle.clone(), cfg.nickname);
}

fn snapshot_processes(state: &SharedState) -> Vec<(String, ProcessStatus)> {
    state
        .lock()
        .unwrap()
        .processes
        .iter()
        .map(|p| (p.config.nickname.clone(), p.status))
        .collect()
}

fn push_snapshot(state: &SharedState, tray_handle: &ksni::Handle<ServerbarTray>) {
    let snapshot = snapshot_processes(state);
    let running = snapshot
        .iter()
        .filter(|(_, s)| matches!(s, ProcessStatus::Running))
        .count();
    info!(
        total = snapshot.len(),
        running, "pushing tray snapshot"
    );
    tray_handle.update(move |tray| {
        tray.processes = snapshot;
        tray.tick = tray.tick.wrapping_add(1);
    });
}

fn persist(state: &SharedState) {
    let stored = StoredConfig {
        processes: state.lock().unwrap().snapshot_configs(),
    };
    if let Err(e) = config::save(&stored) {
        error!(error = ?e, "failed to persist config");
    }
}

fn spawn_poller(
    state: SharedState,
    tray_handle: ksni::Handle<ServerbarTray>,
    nickname: String,
) {
    rt().spawn(poller_task(state, tray_handle, nickname));
}

async fn poller_task(
    state: SharedState,
    tray_handle: ksni::Handle<ServerbarTray>,
    nickname: String,
) {
    use std::time::Duration;
    use tokio::time::sleep;

    // Initial check shortly after the poller starts so newly added processes
    // get a status indicator without waiting `poll_minutes`.
    sleep(Duration::from_secs(1)).await;
    if !do_check(&state, &tray_handle, &nickname).await {
        return;
    }

    loop {
        let (interval_secs, kick_handle) = {
            let s = state.lock().unwrap();
            match s.find(&nickname) {
                Some(p) => ((p.config.poll_minutes as u64).max(1) * 60, p.kick.clone()),
                None => return,
            }
        };

        tokio::select! {
            _ = sleep(Duration::from_secs(interval_secs)) => {}
            _ = kick_handle.notified() => {
                // After a start/stop, force the next poll into the 5–10s window.
                sleep(Duration::from_secs(7)).await;
            }
        }

        if !do_check(&state, &tray_handle, &nickname).await {
            return;
        }
    }
}

/// Runs the status check for `nickname` and pushes the result into shared state.
/// Returns `false` if the process was removed mid-flight (caller should exit).
async fn do_check(
    state: &SharedState,
    tray_handle: &ksni::Handle<ServerbarTray>,
    nickname: &str,
) -> bool {
    let cfg = match state.lock().unwrap().find(nickname) {
        Some(p) => p.config.clone(),
        None => return false,
    };
    let new_status =
        tokio::task::spawn_blocking(move || process::check_status_blocking(&cfg))
            .await
            .unwrap_or(ProcessStatus::Unknown);

    let was = {
        let mut s = state.lock().unwrap();
        match s.find_mut(nickname) {
            Some(p) => {
                let was = p.status;
                p.status = new_status;
                was
            }
            None => return false,
        }
    };
    info!(%nickname, was = ?was, now = ?new_status, "status check completed");
    // Always push — eliminates any uncertainty about whether ksni's diff caught the change.
    push_snapshot(state, tray_handle);
    true
}
