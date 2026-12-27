use std::path::PathBuf;
use thiserror::Error;

pub type Result<T> = std::result::Result<T, PyHornetError>;

#[derive(Debug, Error)]
pub enum PyHornetError {
    #[error("process {0} was not found")]
    ProcessNotFound(u32),

    #[error("access denied for process {pid} (Windows error {code})")]
    AccessDenied { pid: u32, code: u32 },

    #[error("file or directory not found: '{0}'")]
    NotFound(PathBuf),

    #[error("invalid path '{path}': {reason}")]
    InvalidPath { path: PathBuf, reason: String },

    #[error("runtime error: {0}")]
    Runtime(String),

    #[error("debugger error: {0}")]
    Debugger(String),

    #[error("profiler error: {0}")]
    Profiler(String),

    #[error("workflow error: {0}")]
    Workflow(String),

    #[error("IPC error: {0}")]
    Ipc(String),

    #[error("storage error: {0}")]
    Storage(String),

    #[error("plugin error: {0}")]
    Plugin(String),

    #[error("security policy rejected operation: {0}")]
    SecurityRejected(String),

    #[error("Windows API '{api}' failed with error {code}")]
    WindowsApi { api: &'static str, code: u32 },

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("serialization error: {0}")]
    Serialization(#[from] serde_json::Error),
}
