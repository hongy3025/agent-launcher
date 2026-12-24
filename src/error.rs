use std::path::PathBuf;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum LauncherError {
    #[error("{0}")]
    Usage(String),

    #[error("failed to determine current executable path: {0}")]
    CurrentExe(#[source] std::io::Error),

    #[error("invalid executable filename: {0}")]
    InvalidExeName(String),

    #[error("config file not found in {searched} (expected agent-launcher.yaml or agent-launcher.yml)")]
    ConfigNotFound { searched: String },

    #[error("failed to read config file {}: {source}", .path.display())]
    ConfigRead {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("failed to parse config file {}: {source}", .path.display())]
    ConfigParse {
        path: PathBuf,
        #[source]
        source: serde_yaml::Error,
    },

    #[error("group '{group}' not found in {} (add a '{group}:' section to configure it)", .config_path.display())]
    GroupNotFound {
        group: String,
        config_path: PathBuf,
    },

    #[error("invalid environment entry '{0}': expected KEY=VALUE with non-empty KEY")]
    InvalidEnvEntry(String),

    #[cfg(unix)]
    #[error("invalid args: unmatched shell quote")]
    InvalidArgs,

    #[error("command '{command}' not found (PATH lookup skipped launcher directory {})", .self_dir.display())]
    CommandNotFound {
        command: String,
        self_dir: PathBuf,
    },

    #[error("failed to launch {}: {source}", .program.display())]
    SpawnFailed {
        program: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("failed while waiting for {}: {source}", .program.display())]
    WaitFailed {
        program: PathBuf,
        #[source]
        source: std::io::Error,
    },
}

impl LauncherError {
    pub fn exit_code(&self) -> i32 {
        match self {
            LauncherError::Usage(_) => 2,
            LauncherError::CommandNotFound { .. } => 127,
            _ => 1,
        }
    }
}
