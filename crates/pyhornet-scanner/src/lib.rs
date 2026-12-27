use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;

use pyhornet_core::debugger::{
    DebugCapabilities, DebugMode, DebugTargetKind, TargetInspectionReport,
};
use pyhornet_core::process::Architecture;
use pyhornet_core::scanner::{
    ConfidenceLevel, DetectionIndicator, FileDetectionReport, PackagingTechnology,
};
use pyhornet_core::{PyHornetError, Result};
use regex::Regex;
use zip::ZipArchive;

/// Maximum bytes scanned from large binary executables (16 MiB cap for responsive static analysis).
const MAX_BINARY_SCAN_BYTES: usize = 16 * 1024 * 1024;

/// Statically analyze a file to determine whether it contains or bundles Python code/runtimes.
///
/// Never executes the target file and never declares Python based on a single isolated string.
pub fn analyze_file(path: &Path) -> Result<FileDetectionReport> {
    if !path.exists() {
        return Err(PyHornetError::NotFound(path.to_path_buf()));
    }
    let meta = fs::metadata(path)?;
    if !meta.is_file() {
        return Err(PyHornetError::InvalidPath {
            path: path.to_path_buf(),
            reason: "target is not a regular file".to_string(),
        });
    }

    let file_size = meta.len();
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    let mut indicators: Vec<DetectionIndicator> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut modules = BTreeSet::new();
    let mut bundled_deps = BTreeSet::new();
    let mut detected_version: Option<String> = None;
    let mut packaging = PackagingTechnology::Unknown;
    let mut embedded_runtime = false;
    let mut architecture = Architecture::Unknown;

    // Read bounded prefix + tail for static inspection.
    let bytes = read_bounded_bytes(path, file_size, &mut warnings)?;

    if bytes.starts_with(b"MZ") {
        architecture = parse_pe_architecture(&bytes);
        analyze_pe_binary(
            &bytes,
            &extension,
            &mut indicators,
            &mut detected_version,
            &mut packaging,
            &mut embedded_runtime,
            &mut modules,
            &mut bundled_deps,
            &mut warnings,
        );
        if extension == "exe" {
            analyze_exe_sibling_layout(
                path,
                &mut indicators,
                &mut detected_version,
                &mut packaging,
                &mut embedded_runtime,
                &mut bundled_deps,
            );
        }
    }

    if bytes.starts_with(b"PK\x03\x04") || matches!(extension.as_str(), "zip" | "whl" | "pyz") {
        analyze_zip_archive(
            path,
            &extension,
            &mut indicators,
            &mut detected_version,
            &mut packaging,
            &mut embedded_runtime,
            &mut modules,
            &mut bundled_deps,
        );
    }

    if extension == "pyc" {
        analyze_pyc_header(&bytes, &mut indicators, &mut detected_version, &mut packaging);
    } else if matches!(extension.as_str(), "py" | "pyw" | "spec") {
        analyze_python_source(
            &bytes,
            &extension,
            &mut indicators,
            &mut detected_version,
            &mut packaging,
            &mut modules,
        );
    } else if !bytes.starts_with(b"MZ") && !bytes.starts_with(b"PK\x03\x04") {
        // Generic unknown extension: check for Python shebang or bytecode magic.
        analyze_pyc_header(&bytes, &mut indicators, &mut detected_version, &mut packaging);
        if let Ok(text) = std::str::from_utf8(&bytes)
            && text.starts_with("#!")
            && text.lines().next().unwrap_or("").to_ascii_lowercase().contains("python")
        {
            indicators.push(DetectionIndicator {
                kind: "shebang".to_string(),
                detail: "Contains Python interpreter shebang".to_string(),
                weight: 45,
            });
            analyze_python_source(
                &bytes,
                "py",
                &mut indicators,
                &mut detected_version,
                &mut packaging,
                &mut modules,
            );
        }
    }

    // Score & confidence calibration:
    // Enforce the rule that a single low-weight string match never produces Confirmed/HighlyLikely.
    let score: u32 = indicators.iter().map(|i| i.weight as u32).sum();
    let indicator_count = indicators.len();
    let has_strong_structural = indicators.iter().any(|i| i.weight >= 55);

    let confidence = if score >= 80 && (indicator_count >= 2 || has_strong_structural) {
        ConfidenceLevel::Confirmed
    } else if score >= 50 && indicator_count >= 2 {
        ConfidenceLevel::HighlyLikely
    } else if score >= 25 {
        ConfidenceLevel::Possible
    } else {
        ConfidenceLevel::NotDetected
    };

    let python_detected = confidence != ConfidenceLevel::NotDetected;
    if indicator_count == 1 && !has_strong_structural && python_detected {
        warnings.push(
            "Only a single heuristic indicator was matched; treat as Possible rather than definitive."
                .to_string(),
        );
    }

    Ok(FileDetectionReport {
        path: path.to_string_lossy().into_owned(),
        file_size,
        extension,
        python_detected,
        confidence,
        score,
        detected_version,
        packaging,
        embedded_runtime,
        identified_modules: modules.into_iter().take(250).collect(),
        bundled_dependencies: bundled_deps.into_iter().take(250).collect(),
        architecture,
        indicators,
        warnings,
    })
}

/// Inspect a candidate executable or Python script for PyHornet debugging compatibility.
///
/// Classifies the file strictly using static inspection without ever assuming an arbitrary
/// `.exe` contains Python.
pub fn inspect_debug_target(path: &Path) -> Result<TargetInspectionReport> {
    let report = analyze_file(path)?;
    let file_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_string();
    let lower_name = file_name.to_ascii_lowercase();
    let ext = report.extension.as_str();
    let default_working_dir = path
        .parent()
        .map(|p| p.to_string_lossy().into_owned());

    let mut notes = Vec::new();

    // 1. Standard Python script (.py / .pyw)
    if matches!(ext, "py" | "pyw") {
        notes.push("Full Python DAP debugging via selected interpreter with breakpoints, stepping, and variable inspection.".to_string());
        return Ok(TargetInspectionReport {
            path: report.path.clone(),
            file_name,
            target_kind: DebugTargetKind::PythonScript,
            target_kind_label: DebugTargetKind::PythonScript.label().to_string(),
            supported: true,
            recommended_mode: DebugMode::FullDap,
            available_modes: vec![DebugMode::FullDap, DebugMode::LaunchMonitor],
            requires_interpreter: true,
            detected_python_version: report.detected_version.clone(),
            architecture: report.architecture,
            default_working_dir,
            capabilities: DebugCapabilities::full_dap(),
            summary: format!(
                "Python source script (.{ext}) — full PyHornet DAP debugging supported."
            ),
            scanner_report: report,
            notes,
        });
    }

    // 2. Python ZipApp (.pyz)
    if ext == "pyz" && report.python_detected {
        notes.push("Python ZipApp archive can be launched through a Python interpreter with --debuggable.".to_string());
        return Ok(TargetInspectionReport {
            path: report.path.clone(),
            file_name,
            target_kind: DebugTargetKind::PackagedPythonApp,
            target_kind_label: DebugTargetKind::PackagedPythonApp.label().to_string(),
            supported: true,
            recommended_mode: DebugMode::LaunchMonitor,
            available_modes: vec![DebugMode::LaunchMonitor],
            requires_interpreter: true,
            detected_python_version: report.detected_version.clone(),
            architecture: report.architecture,
            default_working_dir,
            capabilities: DebugCapabilities::packaged_launch(),
            summary: "Packaged Python ZipApp (.pyz) — launch & monitor debugging supported.".to_string(),
            scanner_report: report,
            notes,
        });
    }

    // 3. Executables (.exe): check standard Python launchers/interpreters first
    let is_std_python_name = matches!(
        lower_name.as_str(),
        "python.exe" | "pythonw.exe" | "python3.exe" | "py.exe"
    ) || (lower_name.starts_with("python3") && lower_name.ends_with(".exe"));

    if ext == "exe" && is_std_python_name && (report.python_detected || lower_name == "py.exe") {
        notes.push(
            "Standard Python executable or launcher. Pass a .py script in launch arguments for full DAP debugging, or run in Launch & Monitor mode."
                .to_string(),
        );
        return Ok(TargetInspectionReport {
            path: report.path.clone(),
            file_name,
            target_kind: DebugTargetKind::PythonExecutable,
            target_kind_label: DebugTargetKind::PythonExecutable.label().to_string(),
            supported: true,
            recommended_mode: DebugMode::FullDap,
            available_modes: vec![DebugMode::FullDap, DebugMode::LaunchMonitor],
            requires_interpreter: false,
            detected_python_version: report.detected_version.clone(),
            architecture: report.architecture,
            default_working_dir,
            capabilities: DebugCapabilities::full_dap(),
            summary: "Python executable / launcher detected — launch debugging supported.".to_string(),
            scanner_report: report,
            notes,
        });
    }

    // 4. PyInstaller-packaged executable
    if ext == "exe"
        && report.packaging == PackagingTechnology::PyInstaller
        && report.confidence >= ConfidenceLevel::HighlyLikely
    {
        notes.push(
            "PyInstaller bundle detected. PyHornet will launch with --debuggable, capture execution output, and inspect the live Python runtime."
                .to_string(),
        );
        return Ok(TargetInspectionReport {
            path: report.path.clone(),
            file_name,
            target_kind: DebugTargetKind::PyInstallerApp,
            target_kind_label: DebugTargetKind::PyInstallerApp.label().to_string(),
            supported: true,
            recommended_mode: DebugMode::LaunchMonitor,
            available_modes: vec![DebugMode::LaunchMonitor],
            requires_interpreter: false,
            detected_python_version: report.detected_version.clone(),
            architecture: report.architecture,
            default_working_dir,
            capabilities: DebugCapabilities::packaged_launch(),
            summary: format!(
                "PyInstaller Python application ({}) — launch, output capture & live runtime inspection supported.",
                report.detected_version.as_deref().unwrap_or("version detected at runtime")
            ),
            scanner_report: report,
            notes,
        });
    }

    // 5. Other packaged Python applications (cx_Freeze, Nuitka)
    if ext == "exe"
        && matches!(
            report.packaging,
            PackagingTechnology::CxFreeze | PackagingTechnology::Nuitka
        )
        && report.confidence >= ConfidenceLevel::HighlyLikely
    {
        let pkg = report.packaging.to_string();
        notes.push(format!(
            "{pkg} detected. PyHornet launches directly with --debuggable preserved, captures output, and inspects loaded runtime state."
        ));
        return Ok(TargetInspectionReport {
            path: report.path.clone(),
            file_name,
            target_kind: DebugTargetKind::PackagedPythonApp,
            target_kind_label: DebugTargetKind::PackagedPythonApp.label().to_string(),
            supported: true,
            recommended_mode: DebugMode::LaunchMonitor,
            available_modes: vec![DebugMode::LaunchMonitor],
            requires_interpreter: false,
            detected_python_version: report.detected_version.clone(),
            architecture: report.architecture,
            default_working_dir,
            capabilities: DebugCapabilities::packaged_launch(),
            summary: format!(
                "Packaged Python application ({pkg}) — launch & runtime inspection supported."
            ),
            scanner_report: report,
            notes,
        });
    }

    // 6. Executable with identifiable embedded Python runtime
    if ext == "exe"
        && report.embedded_runtime
        && report.confidence >= ConfidenceLevel::HighlyLikely
    {
        notes.push(
            "Embedded CPython runtime detected via DLL reference/layout and C API markers. PyHornet launches with --debuggable and inspects the live runtime."
                .to_string(),
        );
        return Ok(TargetInspectionReport {
            path: report.path.clone(),
            file_name,
            target_kind: DebugTargetKind::EmbeddedPythonExecutable,
            target_kind_label: DebugTargetKind::EmbeddedPythonExecutable.label().to_string(),
            supported: true,
            recommended_mode: DebugMode::LaunchMonitor,
            available_modes: vec![DebugMode::LaunchMonitor],
            requires_interpreter: false,
            detected_python_version: report.detected_version.clone(),
            architecture: report.architecture,
            default_working_dir,
            capabilities: DebugCapabilities::packaged_launch(),
            summary: format!(
                "Executable with embedded Python {} runtime — launch & runtime inspection supported.",
                report.detected_version.as_deref().unwrap_or("3.x")
            ),
            scanner_report: report,
            notes,
        });
    }

    // 7. Unsupported or unrecognized executable / file
    let reason = if ext == "exe" {
        "No identifiable Python runtime, PyInstaller archive, or Python packaging structure was detected in this executable."
            .to_string()
    } else {
        format!(
            "File type '.{ext}' is not a launchable Python script (.py/.pyw) or supported Python executable (.exe)."
        )
    };
    notes.push(reason.clone());
    Ok(TargetInspectionReport {
        path: report.path.clone(),
        file_name,
        target_kind: DebugTargetKind::UnsupportedExecutable,
        target_kind_label: DebugTargetKind::UnsupportedExecutable.label().to_string(),
        supported: false,
        recommended_mode: DebugMode::Unsupported,
        available_modes: Vec::new(),
        requires_interpreter: false,
        detected_python_version: report.detected_version.clone(),
        architecture: report.architecture,
        default_working_dir,
        capabilities: DebugCapabilities::unsupported(reason.clone()),
        summary: format!("Unsupported executable: {reason}"),
        scanner_report: report,
        notes,
    })
}

fn analyze_exe_sibling_layout(
    path: &Path,
    indicators: &mut Vec<DetectionIndicator>,
    detected_version: &mut Option<String>,
    packaging: &mut PackagingTechnology,
    embedded_runtime: &mut bool,
    bundled_deps: &mut BTreeSet<String>,
) {
    let Some(parent) = path.parent() else {
        return;
    };
    let search_dirs = [parent.to_path_buf(), parent.join("_internal")];
    let dll_re = Regex::new(r"(?i)^python([23][0-9]{1,2})\.dll$").unwrap();
    let mut found_sibling_dll = false;
    let mut found_base_library_zip = false;
    let mut found_library_zip = false;
    let mut found_pth = false;

    for dir in &search_dirs {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        let is_internal = dir.file_name().and_then(|s| s.to_str()) == Some("_internal");
        for entry in entries.flatten().take(256) {
            let name = entry.file_name().to_string_lossy().into_owned();
            let lower = name.to_ascii_lowercase();
            if let Some(cap) = dll_re.captures(&name) {
                found_sibling_dll = true;
                bundled_deps.insert(lower.clone());
                let digits = &cap[1];
                if detected_version.is_none() && digits.len() >= 2 {
                    *detected_version = Some(format!("{}.{}", &digits[..1], &digits[1..]));
                }
                if is_internal && *packaging == PackagingTechnology::Unknown {
                    *packaging = PackagingTechnology::PyInstaller;
                }
            } else if lower == "base_library.zip" {
                found_base_library_zip = true;
            } else if lower == "library.zip" {
                found_library_zip = true;
            } else if lower.ends_with("._pth") {
                found_pth = true;
            }
        }
    }

    if found_sibling_dll {
        *embedded_runtime = true;
        indicators.push(DetectionIndicator {
            kind: "sibling_python_dll".to_string(),
            detail: "Found CPython runtime DLL adjacent to executable".to_string(),
            weight: 45,
        });
    }
    if found_base_library_zip {
        *packaging = PackagingTechnology::PyInstaller;
        *embedded_runtime = true;
        indicators.push(DetectionIndicator {
            kind: "pyinstaller_onedir_layout".to_string(),
            detail: "Found PyInstaller base_library.zip beside executable".to_string(),
            weight: 50,
        });
    } else if found_library_zip && found_sibling_dll {
        if *packaging == PackagingTechnology::Unknown {
            *packaging = PackagingTechnology::CxFreeze;
        }
        indicators.push(DetectionIndicator {
            kind: "packaged_library_zip".to_string(),
            detail: "Found packaged Python library.zip alongside runtime DLL".to_string(),
            weight: 40,
        });
    }
    if found_pth && found_sibling_dll {
        if *packaging == PackagingTechnology::Unknown {
            *packaging = PackagingTechnology::EmbeddedRuntime;
        }
        indicators.push(DetectionIndicator {
            kind: "embedded_pth_marker".to_string(),
            detail: "Found embedded Python ._pth configuration next to executable".to_string(),
            weight: 40,
        });
    }
}

fn read_bounded_bytes(path: &Path, file_size: u64, warnings: &mut Vec<String>) -> Result<Vec<u8>> {
    let mut file = File::open(path)?;
    if file_size as usize <= MAX_BINARY_SCAN_BYTES {
        let mut buf = Vec::with_capacity(file_size as usize);
        file.read_to_end(&mut buf)?;
        return Ok(buf);
    }

    warnings.push(format!(
        "File is {:.1} MiB; statically scanned first 12 MiB and last 4 MiB.",
        file_size as f64 / (1024.0 * 1024.0)
    ));
    let head_len = 12 * 1024 * 1024;
    let tail_len = 4 * 1024 * 1024;
    let mut buf = vec![0u8; head_len + tail_len];
    file.read_exact(&mut buf[..head_len])?;
    use std::io::{Seek, SeekFrom};
    file.seek(SeekFrom::End(-(tail_len as i64)))?;
    file.read_exact(&mut buf[head_len..])?;
    Ok(buf)
}

/// Parse PE COFF machine type directly from DOS + NT headers without unsafe code.
pub fn parse_pe_architecture(bytes: &[u8]) -> Architecture {
    if bytes.len() < 0x40 || !bytes.starts_with(b"MZ") {
        return Architecture::Unknown;
    }
    let pe_offset = u32::from_le_bytes([bytes[0x3c], bytes[0x3d], bytes[0x3e], bytes[0x3f]]) as usize;
    if pe_offset + 6 > bytes.len() || &bytes[pe_offset..pe_offset + 4] != b"PE\0\0" {
        return Architecture::Unknown;
    }
    let machine = u16::from_le_bytes([bytes[pe_offset + 4], bytes[pe_offset + 5]]);
    match machine {
        0x8664 => Architecture::X64,
        0x014c => Architecture::X86,
        0xaa64 => Architecture::Arm64,
        _ => Architecture::Unknown,
    }
}

#[allow(clippy::too_many_arguments)]
fn analyze_pe_binary(
    bytes: &[u8],
    extension: &str,
    indicators: &mut Vec<DetectionIndicator>,
    detected_version: &mut Option<String>,
    packaging: &mut PackagingTechnology,
    embedded_runtime: &mut bool,
    modules: &mut BTreeSet<String>,
    bundled_deps: &mut BTreeSet<String>,
    warnings: &mut Vec<String>,
) {
    // 1. PyInstaller CArchive cookie: `MEI\014\013\012\013\016`
    const PYINSTALLER_COOKIE: &[u8] = b"MEI\x0c\x0b\x0a\x0b\x0e";
    if contains_subslice(bytes, PYINSTALLER_COOKIE) {
        *packaging = PackagingTechnology::PyInstaller;
        *embedded_runtime = true;
        indicators.push(DetectionIndicator {
            kind: "pyinstaller_cookie".to_string(),
            detail: "Found PyInstaller CArchive magic cookie (MEI\\x0c\\x0b\\x0a\\x0b\\x0e)".to_string(),
            weight: 70,
        });
    }
    if contains_subslice(bytes, b"pyi-windows-manifest-filename")
        || contains_subslice(bytes, b"PYZ-00.pyz")
        || contains_subslice(bytes, b"pyimod01_archive")
    {
        if *packaging == PackagingTechnology::Unknown {
            *packaging = PackagingTechnology::PyInstaller;
        }
        indicators.push(DetectionIndicator {
            kind: "pyinstaller_metadata".to_string(),
            detail: "Found PyInstaller bootloader/archive strings".to_string(),
            weight: 30,
        });
    }

    // 2. Nuitka & cx_Freeze markers
    if contains_subslice(bytes, b"__nuitka") || contains_subslice(bytes, b"nuitka_version") {
        *packaging = PackagingTechnology::Nuitka;
        indicators.push(DetectionIndicator {
            kind: "nuitka_marker".to_string(),
            detail: "Found Nuitka compiled binary metadata".to_string(),
            weight: 55,
        });
    }
    if contains_subslice(bytes, b"cx_Freeze") || contains_subslice(bytes, b"cx_freeze") {
        *packaging = PackagingTechnology::CxFreeze;
        indicators.push(DetectionIndicator {
            kind: "cx_freeze_marker".to_string(),
            detail: "Found cx_Freeze bootstrap markers".to_string(),
            weight: 55,
        });
    }

    // 3. CPython DLL references (`python311.dll`, etc.) and C API symbols
    let ascii_lossy = String::from_utf8_lossy(bytes);
    let dll_re = Regex::new(r"(?i)python([23][0-9]{1,2})\.dll").unwrap();
    for cap in dll_re.captures_iter(&ascii_lossy).take(16) {
        let full = cap[0].to_ascii_lowercase();
        let digits = &cap[1];
        bundled_deps.insert(full.clone());
        if detected_version.is_none() && digits.len() >= 2 {
            *detected_version = Some(format!("{}.{}", &digits[..1], &digits[1..]));
        }
    }
    if !bundled_deps.is_empty() {
        *embedded_runtime = true;
        if *packaging == PackagingTechnology::Unknown {
            *packaging = if extension == "pyd" {
                PackagingTechnology::NativeExtension
            } else {
                PackagingTechnology::EmbeddedRuntime
            };
        }
        indicators.push(DetectionIndicator {
            kind: "python_dll_reference".to_string(),
            detail: format!(
                "References CPython runtime DLL(s): {}",
                bundled_deps.iter().cloned().collect::<Vec<_>>().join(", ")
            ),
            weight: 45,
        });
    }

    // 4. Native extension `PyInit_<mod>` exports & core C API symbols
    let pyinit_re = Regex::new(r"PyInit_([A-Za-z_][A-Za-z0-9_]*)").unwrap();
    let mut found_pyinit = false;
    for cap in pyinit_re.captures_iter(&ascii_lossy).take(32) {
        found_pyinit = true;
        modules.insert(cap[1].to_string());
    }
    if found_pyinit {
        if extension == "pyd" || *packaging == PackagingTechnology::Unknown {
            *packaging = PackagingTechnology::NativeExtension;
        }
        indicators.push(DetectionIndicator {
            kind: "pyinit_export".to_string(),
            detail: "Found CPython PyInit_<module> extension entry point(s)".to_string(),
            weight: 60,
        });
    }

    let capi_symbols = [
        "Py_Initialize",
        "PyGILState_Ensure",
        "PyRun_SimpleString",
        "PyModule_Create2",
        "PyObject_GetAttrString",
    ];
    let matched_capi: Vec<&str> = capi_symbols
        .iter()
        .copied()
        .filter(|sym| contains_subslice(bytes, sym.as_bytes()))
        .collect();
    if matched_capi.len() >= 2 {
        indicators.push(DetectionIndicator {
            kind: "cpython_capi_symbols".to_string(),
            detail: format!("Found CPython C API symbols: {}", matched_capi.join(", ")),
            weight: 40,
        });
    } else if matched_capi.len() == 1 {
        indicators.push(DetectionIndicator {
            kind: "single_capi_string".to_string(),
            detail: format!("Matched single symbol string: {}", matched_capi[0]),
            weight: 15,
        });
        warnings.push("Single C API string without structural confirmation is insufficient.".to_string());
    }
}

#[allow(clippy::too_many_arguments)]
fn analyze_zip_archive(
    path: &Path,
    extension: &str,
    indicators: &mut Vec<DetectionIndicator>,
    detected_version: &mut Option<String>,
    packaging: &mut PackagingTechnology,
    embedded_runtime: &mut bool,
    modules: &mut BTreeSet<String>,
    bundled_deps: &mut BTreeSet<String>,
) {
    let Ok(file) = File::open(path) else {
        return;
    };
    let Ok(mut archive) = ZipArchive::new(file) else {
        return;
    };

    let mut py_count = 0usize;
    let mut pyc_count = 0usize;
    let mut has_wheel_meta = false;
    let mut has_main_py = false;

    for idx in 0..archive.len().min(2000) {
        let Ok(mut entry) = archive.by_index(idx) else {
            continue;
        };
        let name = entry.name().to_string();
        let lower = name.to_ascii_lowercase();

        if lower.ends_with(".py") {
            py_count += 1;
            if lower == "__main__.py" {
                has_main_py = true;
            }
            let mod_name = name
                .trim_end_matches(".py")
                .replace(['/', '\\'], ".")
                .trim_end_matches(".__init__")
                .to_string();
            if !mod_name.is_empty() {
                modules.insert(mod_name);
            }
        } else if lower.ends_with(".pyc") {
            pyc_count += 1;
            if detected_version.is_none() {
                let mut hdr = [0u8; 4];
                if entry.read_exact(&mut hdr).is_ok() {
                    *detected_version = pyc_magic_to_version(u16::from_le_bytes([hdr[0], hdr[1]]));
                }
            }
        } else if lower.ends_with(".dist-info/metadata") || lower.ends_with(".dist-info/wheel") {
            has_wheel_meta = true;
            let mut text = String::new();
            if entry.take(65_536).read_to_string(&mut text).is_ok() {
                for line in text.lines() {
                    if let Some(req) = line.strip_prefix("Requires-Dist:") {
                        let dep = req.trim().split([' ', ';', '(', '>', '<', '=', '~', '!']).next().unwrap_or("");
                        if !dep.is_empty() {
                            bundled_deps.insert(dep.to_string());
                        }
                    } else if let Some(py_req) = line.strip_prefix("Requires-Python:")
                        && detected_version.is_none()
                    {
                        *detected_version = Some(py_req.trim().to_string());
                    }
                }
            }
        } else if lower.starts_with("python") && lower.ends_with(".dll") {
            *embedded_runtime = true;
            bundled_deps.insert(name);
        }
    }

    if has_wheel_meta || extension == "whl" {
        *packaging = PackagingTechnology::WheelArchive;
        indicators.push(DetectionIndicator {
            kind: "wheel_metadata".to_string(),
            detail: "Contains standard Python .dist-info wheel metadata".to_string(),
            weight: 70,
        });
    } else if has_main_py || extension == "pyz" {
        *packaging = PackagingTechnology::ZipApplication;
        indicators.push(DetectionIndicator {
            kind: "zipapp_entrypoint".to_string(),
            detail: "Archive contains __main__.py ZipApp entry point".to_string(),
            weight: 60,
        });
    }

    if py_count > 0 || pyc_count > 0 {
        if *packaging == PackagingTechnology::Unknown {
            *packaging = PackagingTechnology::ZipApplication;
        }
        indicators.push(DetectionIndicator {
            kind: "archive_python_entries".to_string(),
            detail: format!("Archive contains {py_count} .py and {pyc_count} .pyc files"),
            weight: 45,
        });
    }
}

fn analyze_pyc_header(
    bytes: &[u8],
    indicators: &mut Vec<DetectionIndicator>,
    detected_version: &mut Option<String>,
    packaging: &mut PackagingTechnology,
) {
    if bytes.len() < 16 || bytes[2] != b'\r' || bytes[3] != b'\n' {
        return;
    }
    let magic = u16::from_le_bytes([bytes[0], bytes[1]]);
    if let Some(ver) = pyc_magic_to_version(magic) {
        *detected_version = Some(ver.clone());
        *packaging = PackagingTechnology::PythonBytecode;
        indicators.push(DetectionIndicator {
            kind: "pyc_magic_header".to_string(),
            detail: format!("Valid CPython bytecode magic {magic} (Python {ver})"),
            weight: 85,
        });
    }
}

/// Map CPython `.pyc` 16-bit magic numbers to their corresponding CPython minor version.
pub fn pyc_magic_to_version(magic: u16) -> Option<String> {
    match magic {
        3390..=3394 => Some("3.7".to_string()),
        3400..=3413 => Some("3.8".to_string()),
        3420..=3425 => Some("3.9".to_string()),
        3430..=3439 => Some("3.10".to_string()),
        3450..=3495 => Some("3.11".to_string()),
        3500..=3531 => Some("3.12".to_string()),
        3550..=3571 => Some("3.13".to_string()),
        3600..=3627 => Some("3.14".to_string()),
        _ => None,
    }
}

fn analyze_python_source(
    bytes: &[u8],
    extension: &str,
    indicators: &mut Vec<DetectionIndicator>,
    detected_version: &mut Option<String>,
    packaging: &mut PackagingTechnology,
    modules: &mut BTreeSet<String>,
) {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return;
    };

    let import_re = Regex::new(r"(?m)^\s*(?:import|from)\s+([A-Za-z_][A-Za-z0-9_\.]*)").unwrap();
    let mut import_hits = 0usize;
    for cap in import_re.captures_iter(text) {
        import_hits += 1;
        let root = cap[1].split('.').next().unwrap_or("");
        if !root.is_empty() {
            modules.insert(root.to_string());
        }
    }

    let syntax_re =
        Regex::new(r"(?m)^\s*(?:def\s+\w+\(|class\s+\w+|async\s+def\s+\w+|if\s+__name__\s*==)")
            .unwrap();
    let syntax_hits = syntax_re.find_iter(text).count();

    if extension == "spec" && text.contains("Analysis(") && text.contains("PYZ(") {
        *packaging = PackagingTechnology::PyInstallerSpec;
        indicators.push(DetectionIndicator {
            kind: "pyinstaller_spec".to_string(),
            detail: "Contains PyInstaller Analysis() and PYZ() spec directives".to_string(),
            weight: 85,
        });
        return;
    }

    if matches!(extension, "py" | "pyw") {
        *packaging = PackagingTechnology::StandardSource;
        indicators.push(DetectionIndicator {
            kind: "python_extension".to_string(),
            detail: format!("Standard Python source extension (.{extension})"),
            weight: 35,
        });
    }

    if import_hits > 0 {
        indicators.push(DetectionIndicator {
            kind: "python_imports".to_string(),
            detail: format!("Detected {import_hits} Python import statement(s)"),
            weight: 35,
        });
    }

    if syntax_hits > 0 {
        indicators.push(DetectionIndicator {
            kind: "python_syntax".to_string(),
            detail: format!("Detected {syntax_hits} Python def/class/main construct(s)"),
            weight: 35,
        });
    }

    if detected_version.is_none() && text.contains("match ") && text.contains("case ") {
        *detected_version = Some("3.10+".to_string());
    }
}

fn contains_subslice(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() || needle.len() > haystack.len() {
        return false;
    }
    haystack.windows(needle.len()).any(|w| w == needle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn confirms_python_source_file() {
        let p = std::env::temp_dir().join("pyhornet_scan_src.py");
        fs::write(&p, "import os\ndef main():\n    return os.getcwd()\n").unwrap();
        let report = analyze_file(&p).unwrap();
        assert!(report.python_detected);
        assert_eq!(report.confidence, ConfidenceLevel::Confirmed);
        assert_eq!(report.packaging, PackagingTechnology::StandardSource);
        assert!(report.identified_modules.contains(&"os".to_string()));
        let _ = fs::remove_file(p);
    }

    #[test]
    fn confirms_pyc_magic_and_version() {
        let p = std::env::temp_dir().join("pyhornet_scan_byte.pyc");
        let mut data = vec![0u8; 32];
        // Python 3.11 magic = 3495 (0x0da7) + \r\n
        let m = 3495u16.to_le_bytes();
        data[0] = m[0];
        data[1] = m[1];
        data[2] = b'\r';
        data[3] = b'\n';
        fs::write(&p, data).unwrap();
        let report = analyze_file(&p).unwrap();
        assert_eq!(report.confidence, ConfidenceLevel::Confirmed);
        assert_eq!(report.detected_version.as_deref(), Some("3.11"));
        assert_eq!(report.packaging, PackagingTechnology::PythonBytecode);
        let _ = fs::remove_file(p);
    }

    #[test]
    fn detects_pyinstaller_pe_bundle_without_execution() {
        let p = std::env::temp_dir().join("pyhornet_scan_pyi.exe");
        let mut pe = vec![0u8; 256];
        pe[0] = b'M';
        pe[1] = b'Z';
        pe[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        pe[0x80..0x84].copy_from_slice(b"PE\0\0");
        pe[0x84..0x86].copy_from_slice(&0x8664u16.to_le_bytes()); // x64
        pe.extend_from_slice(b"python312.dll\0");
        pe.extend_from_slice(b"MEI\x0c\x0b\x0a\x0b\x0e");
        fs::write(&p, pe).unwrap();

        let report = analyze_file(&p).unwrap();
        assert_eq!(report.architecture, Architecture::X64);
        assert_eq!(report.packaging, PackagingTechnology::PyInstaller);
        assert_eq!(report.confidence, ConfidenceLevel::Confirmed);
        assert_eq!(report.detected_version.as_deref(), Some("3.12"));
        assert!(report.embedded_runtime);
        let _ = fs::remove_file(p);
    }

    #[test]
    fn does_not_false_positive_on_single_string_in_non_python_pe() {
        let p = std::env::temp_dir().join("pyhornet_scan_plain.exe");
        let mut pe = vec![0u8; 256];
        pe[0] = b'M';
        pe[1] = b'Z';
        pe[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        pe[0x80..0x84].copy_from_slice(b"PE\0\0");
        pe[0x84..0x86].copy_from_slice(&0x8664u16.to_le_bytes());
        pe.extend_from_slice(b"Py_Initialize");
        fs::write(&p, pe).unwrap();

        let report = analyze_file(&p).unwrap();
        assert!(!report.python_detected);
        assert_eq!(report.confidence, ConfidenceLevel::NotDetected);
        let _ = fs::remove_file(p);
    }

    #[test]
    fn detects_wheel_archive() {
        let p = std::env::temp_dir().join("pyhornet_scan_demo.whl");
        let file = File::create(&p).unwrap();
        let mut zw = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default();
        zw.start_file("demo/__init__.py", opts).unwrap();
        zw.write_all(b"VERSION = '1.0'\n").unwrap();
        zw.start_file("demo-1.0.dist-info/METADATA", opts).unwrap();
        zw.write_all(b"Name: demo\nRequires-Python: >=3.10\nRequires-Dist: httpx>=0.27\n")
            .unwrap();
        zw.finish().unwrap();

        let report = analyze_file(&p).unwrap();
        assert_eq!(report.confidence, ConfidenceLevel::Confirmed);
        assert_eq!(report.packaging, PackagingTechnology::WheelArchive);
        assert!(report.bundled_dependencies.contains(&"httpx".to_string()));
        let _ = fs::remove_file(p);
    }

    #[test]
    fn classifies_debug_targets_accurately_and_rejects_non_python_exe() {
        let dir = std::env::temp_dir().join(format!("pyhornet_target_cls_{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);

        // 1. Regular Python script (.py)
        let py_file = dir.join("app.py");
        fs::write(&py_file, "import sys\nprint(sys.argv)\n").unwrap();
        let py_insp = inspect_debug_target(&py_file).unwrap();
        assert_eq!(py_insp.target_kind, DebugTargetKind::PythonScript);
        assert!(py_insp.supported);
        assert!(py_insp.capabilities.breakpoints);

        // 2. PyInstaller single-file PE
        let pyi_exe = dir.join("bundled.exe");
        let mut pe = vec![0u8; 256];
        pe[0] = b'M';
        pe[1] = b'Z';
        pe[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        pe[0x80..0x84].copy_from_slice(b"PE\0\0");
        pe[0x84..0x86].copy_from_slice(&0x8664u16.to_le_bytes());
        pe.extend_from_slice(b"python311.dll\0MEI\x0c\x0b\x0a\x0b\x0e");
        fs::write(&pyi_exe, &pe).unwrap();
        let pyi_insp = inspect_debug_target(&pyi_exe).unwrap();
        assert_eq!(pyi_insp.target_kind, DebugTargetKind::PyInstallerApp);
        assert!(pyi_insp.supported);
        assert!(!pyi_insp.capabilities.breakpoints);
        assert!(pyi_insp.capabilities.execution_output);

        // 3. Embedded Python executable (DLL ref + C API symbols)
        let emb_exe = dir.join("embedded_host.exe");
        let mut emb_pe = vec![0u8; 256];
        emb_pe[0] = b'M';
        emb_pe[1] = b'Z';
        emb_pe[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        emb_pe[0x80..0x84].copy_from_slice(b"PE\0\0");
        emb_pe[0x84..0x86].copy_from_slice(&0x8664u16.to_le_bytes());
        emb_pe.extend_from_slice(b"python311.dll\0Py_Initialize\0PyGILState_Ensure\0");
        fs::write(&emb_exe, &emb_pe).unwrap();
        let emb_insp = inspect_debug_target(&emb_exe).unwrap();
        assert_eq!(emb_insp.target_kind, DebugTargetKind::EmbeddedPythonExecutable);
        assert!(emb_insp.supported);

        // 4. Plain native non-Python .exe -> Unsupported!
        let native_dir = dir.join("native_only");
        let _ = fs::create_dir_all(&native_dir);
        let native_exe = native_dir.join("notepad_clone.exe");
        let mut plain_pe = vec![0u8; 256];
        plain_pe[0] = b'M';
        plain_pe[1] = b'Z';
        plain_pe[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        plain_pe[0x80..0x84].copy_from_slice(b"PE\0\0");
        plain_pe[0x84..0x86].copy_from_slice(&0x8664u16.to_le_bytes());
        plain_pe.extend_from_slice(b"kernel32.dll\0user32.dll\0");
        fs::write(&native_exe, &plain_pe).unwrap();
        let native_insp = inspect_debug_target(&native_exe).unwrap();
        assert_eq!(native_insp.target_kind, DebugTargetKind::UnsupportedExecutable);
        assert!(!native_insp.supported);
        assert!(!native_insp.capabilities.can_launch_debug);

        let _ = fs::remove_dir_all(&dir);
    }
}
