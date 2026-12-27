use crate::auth::DebugAuthorizationStatus;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Architecture {
    X64,
    X86,
    Arm64,
    Unknown,
}

impl fmt::Display for Architecture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Architecture::X64 => write!(f, "x64"),
            Architecture::X86 => write!(f, "x86"),
            Architecture::Arm64 => write!(f, "arm64"),
            Architecture::Unknown => write!(f, "unknown"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DebugAvailability {
    /// Authorized via `--debuggable` and/or launched via PyHornet managed launcher.
    ManagedReady,
    /// Python runtime DLL is loaded, but `--debuggable` was not detected.
    RuntimeLoadedNotAttached,
    /// Process contains a Python DLL that may be uninitialized or embedded.
    EmbeddedOrUninitialized,
    /// Insufficient OS permissions to inspect runtime state or command line.
    AccessRestricted,
}

impl fmt::Display for DebugAvailability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DebugAvailability::ManagedReady => write!(f, "Debuggable"),
            DebugAvailability::RuntimeLoadedNotAttached => write!(f, "Not Debuggable"),
            DebugAvailability::EmbeddedOrUninitialized => write!(f, "Embedded"),
            DebugAvailability::AccessRestricted => write!(f, "Restricted"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProcessInfo {
    pub pid: u32,
    pub base_name: String,
    pub python_dll: String,
    pub python_version: String,
    pub architecture: Architecture,
    pub executable_path: String,
    pub runtime_path: String,
    pub runtime_type: String,
    pub command_line: Option<String>,
    pub command_line_args: Vec<String>,
    pub authorization: DebugAuthorizationStatus,
    pub authorization_detail: String,
    pub attachment_compatible: bool,
    pub is_debuggable: bool,
    pub debug_status: DebugAvailability,
    pub memory_bytes: u64,
    pub cpu_percent: f32,
    pub is_embedded: bool,
    pub is_managed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModuleInfo {
    pub name: String,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadInfo {
    pub thread_id: u32,
    pub base_priority: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProcessDetail {
    pub process: ProcessInfo,
    pub modules: Vec<ModuleInfo>,
    pub threads: Vec<ThreadInfo>,
    pub environment: BTreeMap<String, String>,
    pub access_warnings: Vec<String>,
}
