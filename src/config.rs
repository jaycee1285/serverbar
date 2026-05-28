use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use tracing::{info, warn};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessConfig {
    pub nickname: String,
    #[serde(default)]
    pub unit_name: Option<String>,
    pub launch_command: String,
    #[serde(default)]
    pub status_command: String,
    pub poll_minutes: u32,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct StoredConfig {
    #[serde(default)]
    pub processes: Vec<ProcessConfig>,
}

pub fn config_path() -> PathBuf {
    let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
    base.join("serverbar").join("config.toml")
}

pub fn load() -> StoredConfig {
    let path = config_path();
    match std::fs::read_to_string(&path) {
        Ok(s) => match toml::from_str::<StoredConfig>(&s) {
            Ok(c) => {
                info!(path = %path.display(), count = c.processes.len(), "loaded config");
                c
            }
            Err(e) => {
                warn!(error = ?e, "failed to parse config; starting empty");
                StoredConfig::default()
            }
        },
        Err(_) => {
            info!(path = %path.display(), "no config; starting empty");
            StoredConfig::default()
        }
    }
}

pub fn save(cfg: &StoredConfig) -> std::io::Result<()> {
    let path = config_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let s = toml::to_string_pretty(cfg)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    std::fs::write(&path, s)?;
    info!(path = %path.display(), "saved config");
    Ok(())
}
