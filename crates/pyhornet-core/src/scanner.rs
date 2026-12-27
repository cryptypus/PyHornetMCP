use crate::process::Architecture;
use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfidenceLevel {
    NotDetected,
    Possible,
    HighlyLikely,
    Confirmed,
}

impl fmt::Display for ConfidenceLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfidenceLevel::Confirmed => write!(f, "Confirmed"),
            ConfidenceLevel::HighlyLikely => write!(f, "Highly Likely"),
            ConfidenceLevel::Possible => write!(f, "Possible"),
            ConfidenceLevel::NotDetected => write!(f, "Not Detected"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PackagingTechnology {
    StandardSource,
    PythonBytecode,
    NativeExtension,
    WheelArchive,
    ZipApplication,
    PyInstaller,
    PyInstallerSpec,
    CxFreeze,
    Nuitka,
    EmbeddedRuntime,
    Unknown,
}

impl fmt::Display for PackagingTechnology {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PackagingTechnology::StandardSource => write!(f, "Python Source"),
            PackagingTechnology::PythonBytecode => write!(f, "Python Bytecode (.pyc)"),
            PackagingTechnology::NativeExtension => write!(f, "Native Extension (.pyd)"),
            PackagingTechnology::WheelArchive => write!(f, "Python Wheel (.whl)"),
            PackagingTechnology::ZipApplication => write!(f, "Python ZipApp (.pyz/.zip)"),
            PackagingTechnology::PyInstaller => write!(f, "PyInstaller Bundle"),
            PackagingTechnology::PyInstallerSpec => write!(f, "PyInstaller Spec"),
            PackagingTechnology::CxFreeze => write!(f, "cx_Freeze Bundle"),
            PackagingTechnology::Nuitka => write!(f, "Nuitka Executable"),
            PackagingTechnology::EmbeddedRuntime => write!(f, "Embedded Python Runtime"),
            PackagingTechnology::Unknown => write!(f, "Unknown"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetectionIndicator {
    pub kind: String,
    pub detail: String,
    pub weight: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileDetectionReport {
    pub path: String,
    pub file_size: u64,
    pub extension: String,
    pub python_detected: bool,
    pub confidence: ConfidenceLevel,
    pub score: u32,
    pub detected_version: Option<String>,
    pub packaging: PackagingTechnology,
    pub embedded_runtime: bool,
    pub identified_modules: Vec<String>,
    pub bundled_dependencies: Vec<String>,
    pub architecture: Architecture,
    pub indicators: Vec<DetectionIndicator>,
    pub warnings: Vec<String>,
}
