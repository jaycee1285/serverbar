use crate::config::ProcessConfig;
use crate::process::ProcessStatus;
use std::sync::{Arc, Mutex};
use tokio::sync::Notify;

#[derive(Debug)]
pub struct ManagedProcess {
    pub config: ProcessConfig,
    pub status: ProcessStatus,
    /// Notified to break the poller out of its current sleep and force a quick re-poll.
    pub kick: Arc<Notify>,
}

#[derive(Debug, Default)]
pub struct AppState {
    pub processes: Vec<ManagedProcess>,
}

impl AppState {
    pub fn find(&self, nickname: &str) -> Option<&ManagedProcess> {
        self.processes.iter().find(|p| p.config.nickname == nickname)
    }
    pub fn find_mut(&mut self, nickname: &str) -> Option<&mut ManagedProcess> {
        self.processes.iter_mut().find(|p| p.config.nickname == nickname)
    }
    pub fn snapshot_configs(&self) -> Vec<ProcessConfig> {
        self.processes.iter().map(|p| p.config.clone()).collect()
    }
}

pub type SharedState = Arc<Mutex<AppState>>;
