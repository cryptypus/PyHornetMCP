//! End-to-end installation, upgrade, and uninstallation engine for PyHornet.

use std::fs::{self, File};
use std::io::{self, Cursor};
use std::path::{Path, PathBuf};

use chrono::Utc;
use pyhornet_core::{PyHornetError, Result};
use serde::{Deserialize, Serialize};
use zip::ZipArchive;

use crate::path_env::{
    add_cli_dir_to_windows_path, remove_cli_dir_from_windows_path, InstallScope,
};
use crate::registry::{register_uninstall_entry, remove_uninstall_entry};
use crate::shortcuts::{create_shortcut, desktop_dir, start_menu_programs_dir};

pub const APP_VERSION: &str = "0.2.0";

#[derive(Debug, Clone)]
pub struct InstallOptions {
    pub install_dir: PathBuf,
    pub scope: InstallScope,
    pub add_to_path: bool,
    pub create_desktop_shortcut: bool,
    pub create_start_menu_shortcuts: bool,
    pub register_in_windows: bool,
    pub copy_uninstaller_from: Option<PathBuf>,
}

impl InstallOptions {
    pub fn default_install_dir(scope: InstallScope) -> PathBuf {
        match scope {
            InstallScope::Machine => PathBuf::from(r"C:\Program Files\PyHornet"),
            InstallScope::User => dirs::data_local_dir()
                .unwrap_or_else(|| PathBuf::from(r"C:\PyHornet"))
                .join("PyHornet"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstallManifest {
    pub version: String,
    pub installed_at: String,
    pub install_dir: String,
    pub cli_dir: String,
    pub studio_dir: String,
    pub scope: InstallScope,
    pub path_entry_added: Option<String>,
    pub registered_in_windows: bool,
    pub shortcuts: Vec<String>,
    pub start_menu_folder: Option<String>,
    pub files: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstalledConfig {
    pub version: String,
    pub install_dir: String,
    pub cli_exe: String,
    pub studio_exe: String,
    pub python_agent_dir: String,
    pub examples_dir: String,
    pub icon_path: String,
}

#[derive(Debug, Clone)]
pub struct InstallSummary {
    pub install_dir: PathBuf,
    pub cli_exe: PathBuf,
    pub studio_exe: PathBuf,
    pub path_updated: bool,
    pub shortcuts_created: usize,
}

/// Check whether `dir` (or its nearest existing ancestor) is writable by the current process.
pub fn is_directory_writable(dir: &Path) -> bool {
    let probe_root = find_existing_ancestor(dir);
    let probe = probe_root.join(format!(".pyhornet_write_probe_{}", std::process::id()));
    match File::create(&probe) {
        Ok(_) => {
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

fn find_existing_ancestor(path: &Path) -> PathBuf {
    let mut cur = path.to_path_buf();
    while !cur.exists() {
        let Some(parent) = cur.parent() else {
            break;
        };
        cur = parent.to_path_buf();
    }
    cur
}

/// Perform a full installation or in-place upgrade from an embedded ZIP payload,
/// reporting real `(percent 0..=100, status_message)` progress updates.
pub fn run_install<F>(
    payload_zip: &[u8],
    opts: &InstallOptions,
    mut on_progress: F,
) -> Result<InstallSummary>
where
    F: FnMut(u8, &str),
{
    if opts.install_dir.as_os_str().is_empty() {
        return Err(PyHornetError::InvalidPath {
            path: opts.install_dir.clone(),
            reason: "installation directory cannot be empty".to_string(),
        });
    }

    on_progress(5, "Preparing installation directory...");
    fs::create_dir_all(&opts.install_dir).map_err(|e| {
        PyHornetError::Runtime(format!(
            "Cannot write to '{}': {e}. Choose a writable folder or run Setup as Administrator.",
            opts.install_dir.display()
        ))
    })?;

    // Preserve previous manifest's PATH entry if upgrading so we never lose track of it.
    let prev_manifest = read_manifest(&opts.install_dir).ok();

    let cursor = Cursor::new(payload_zip);
    let mut archive = ZipArchive::new(cursor)
        .map_err(|e| PyHornetError::Runtime(format!("corrupt installer payload: {e}")))?;

    let total_entries = archive.len().max(1);
    let mut extracted_files = Vec::new();
    let mut total_bytes: u64 = 0;

    for idx in 0..archive.len() {
        let mut entry = archive
            .by_index(idx)
            .map_err(|e| PyHornetError::Runtime(format!("failed reading payload entry: {e}")))?;
        let Some(rel_path) = entry.enclosed_name() else {
            continue;
        };
        let out_path = opts.install_dir.join(&rel_path);
        let pct = 10 + (((idx + 1) * 60) / total_entries) as u8;
        on_progress(pct.min(70), &format!("Installing {}...", rel_path.display()));

        if entry.is_dir() {
            fs::create_dir_all(&out_path)?;
        } else {
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut outfile = File::create(&out_path)?;
            let copied = io::copy(&mut entry, &mut outfile)?;
            total_bytes += copied;
            extracted_files.push(rel_path.to_string_lossy().into_owned());
        }
    }

    let cli_dir = opts.install_dir.join("cli");
    let studio_dir = opts.install_dir.join("studio");
    let config_dir = opts.install_dir.join("config");
    let cli_exe = cli_dir.join("pyhornet.exe");
    let studio_exe = studio_dir.join("pyhornet-studio.exe");
    let icon_path = opts.install_dir.join("assets").join("pyhornet.ico");
    fs::create_dir_all(&config_dir)?;

    // Copy uninstaller executable into `<InstallDir>\PyHornet-Uninstall.exe`.
    on_progress(74, "Installing uninstaller...");
    let uninstaller_dest = opts.install_dir.join("PyHornet-Uninstall.exe");
    if let Some(src) = &opts.copy_uninstaller_from
        && src.is_file()
        && !same_path(src, &uninstaller_dest)
    {
        fs::copy(src, &uninstaller_dest)?;
        extracted_files.push("PyHornet-Uninstall.exe".to_string());
    }

    // Write application runtime configuration (`config/pyhornet.json`).
    on_progress(78, "Writing PyHornet configuration...");
    let app_cfg = InstalledConfig {
        version: APP_VERSION.to_string(),
        install_dir: opts.install_dir.to_string_lossy().into_owned(),
        cli_exe: cli_exe.to_string_lossy().into_owned(),
        studio_exe: studio_exe.to_string_lossy().into_owned(),
        python_agent_dir: opts
            .install_dir
            .join("python-agent")
            .to_string_lossy()
            .into_owned(),
        examples_dir: opts
            .install_dir
            .join("examples")
            .to_string_lossy()
            .into_owned(),
        icon_path: icon_path.to_string_lossy().into_owned(),
    };
    fs::write(
        config_dir.join("pyhornet.json"),
        serde_json::to_string_pretty(&app_cfg)?,
    )?;
    extracted_files.push(r"config\pyhornet.json".to_string());

    // Update PATH strictly with `<InstallDir>\cli` (NOT studio!).
    let mut path_entry_added = prev_manifest.and_then(|m| m.path_entry_added);
    let mut path_updated = false;
    if opts.add_to_path {
        on_progress(84, "Adding PyHornet CLI to Windows PATH...");
        let cli_dir_str = cli_dir.to_string_lossy().into_owned();
        path_updated = add_cli_dir_to_windows_path(opts.scope, &cli_dir_str)?;
        path_entry_added = Some(cli_dir_str);
    }

    // Create Desktop & Start Menu shortcuts using the multi-res hornet `.ico`.
    let mut created_shortcuts = Vec::new();
    let mut start_menu_folder = None;
    if opts.create_desktop_shortcut
        && let Some(desk) = desktop_dir(opts.scope)
    {
        on_progress(89, "Creating Desktop shortcut...");
        let lnk = desk.join("PyHornet Studio.lnk");
        create_shortcut(
            &lnk,
            &studio_exe,
            "",
            &studio_dir,
            &icon_path,
            "PyHornet Studio — Python Inspection, Debugging & Workflow IDE",
        )?;
        created_shortcuts.push(lnk.to_string_lossy().into_owned());
    }

    if opts.create_start_menu_shortcuts
        && let Some(programs) = start_menu_programs_dir(opts.scope)
    {
        on_progress(92, "Creating Start Menu shortcuts...");
        let folder = programs.join("PyHornet");
        let studio_lnk = folder.join("PyHornet Studio.lnk");
        create_shortcut(
            &studio_lnk,
            &studio_exe,
            "",
            &studio_dir,
            &icon_path,
            "PyHornet Studio — Python Inspection, Debugging & Workflow IDE",
        )?;
        created_shortcuts.push(studio_lnk.to_string_lossy().into_owned());

        let uninstall_lnk = folder.join("Uninstall PyHornet.lnk");
        create_shortcut(
            &uninstall_lnk,
            &uninstaller_dest,
            "--uninstall",
            &opts.install_dir,
            &icon_path,
            "Uninstall PyHornet",
        )?;
        created_shortcuts.push(uninstall_lnk.to_string_lossy().into_owned());
        start_menu_folder = Some(folder.to_string_lossy().into_owned());
    }

    // Register Windows Uninstall / App metadata.
    if opts.register_in_windows {
        on_progress(96, "Registering PyHornet in Windows...");
        let size_kb = (total_bytes / 1024).max(1) as u32;
        register_uninstall_entry(opts.scope, &opts.install_dir, APP_VERSION, size_kb)?;
    }

    // Persist install manifest so uninstaller cleanly reverts every change.
    let manifest = InstallManifest {
        version: APP_VERSION.to_string(),
        installed_at: Utc::now().to_rfc3339(),
        install_dir: opts.install_dir.to_string_lossy().into_owned(),
        cli_dir: cli_dir.to_string_lossy().into_owned(),
        studio_dir: studio_dir.to_string_lossy().into_owned(),
        scope: opts.scope,
        path_entry_added,
        registered_in_windows: opts.register_in_windows,
        shortcuts: created_shortcuts.clone(),
        start_menu_folder,
        files: extracted_files,
    };
    fs::write(
        config_dir.join("install-manifest.json"),
        serde_json::to_string_pretty(&manifest)?,
    )?;

    on_progress(100, "Installation complete.");
    Ok(InstallSummary {
        install_dir: opts.install_dir.clone(),
        cli_exe,
        studio_exe,
        path_updated,
        shortcuts_created: created_shortcuts.len(),
    })
}

/// Cleanly uninstall PyHornet: removes ONLY PyHornet's PATH entry, shortcuts, registry metadata,
/// and installed files.
pub fn run_uninstall<F>(install_dir: &Path, mut on_progress: F) -> Result<()>
where
    F: FnMut(u8, &str),
{
    on_progress(10, "Reading installation manifest...");
    let manifest = read_manifest(install_dir)?;

    if let Some(ref cli_path) = manifest.path_entry_added {
        on_progress(30, "Removing PyHornet CLI from Windows PATH...");
        let _ = remove_cli_dir_from_windows_path(manifest.scope, cli_path);
    }

    on_progress(50, "Removing shortcuts...");
    for sc in &manifest.shortcuts {
        let _ = fs::remove_file(sc);
    }
    if let Some(ref folder) = manifest.start_menu_folder {
        let _ = fs::remove_dir(folder);
    }

    if manifest.registered_in_windows {
        on_progress(70, "Removing Windows application registration...");
        let _ = remove_uninstall_entry(manifest.scope);
    }

    on_progress(85, "Removing installed files...");
    let current_exe = std::env::current_exe().ok();
    for rel in &manifest.files {
        let p = install_dir.join(rel);
        if let Some(ref cur) = current_exe
            && same_path(&p, cur)
        {
            continue;
        }
        let _ = fs::remove_file(&p);
    }
    let _ = fs::remove_file(install_dir.join("config").join("install-manifest.json"));

    // Clean up subdirectories bottom-up.
    for sub in ["cli", "studio", "python-agent", "examples", "assets", "config"] {
        let _ = fs::remove_dir_all(install_dir.join(sub));
    }
    let _ = fs::remove_dir(install_dir);

    on_progress(100, "Uninstallation complete.");
    Ok(())
}

pub fn read_manifest(install_dir: &Path) -> Result<InstallManifest> {
    let path = install_dir.join("config").join("install-manifest.json");
    let raw = fs::read_to_string(&path).map_err(|_| PyHornetError::NotFound(path))?;
    Ok(serde_json::from_str(&raw)?)
}

fn same_path(a: &Path, b: &Path) -> bool {
    let ca = fs::canonicalize(a).unwrap_or_else(|_| a.to_path_buf());
    let cb = fs::canonicalize(b).unwrap_or_else(|_| b.to_path_buf());
    ca.to_string_lossy()
        .eq_ignore_ascii_case(&cb.to_string_lossy())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    fn make_test_payload() -> Vec<u8> {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut zw = zip::ZipWriter::new(&mut cursor);
            let opts = SimpleFileOptions::default();
            zw.start_file("cli/pyhornet.exe", opts).unwrap();
            zw.write_all(b"fake-cli").unwrap();
            zw.start_file("studio/pyhornet-studio.exe", opts).unwrap();
            zw.write_all(b"fake-studio").unwrap();
            zw.start_file("assets/pyhornet.ico", opts).unwrap();
            zw.write_all(b"fake-ico").unwrap();
            zw.finish().unwrap();
        }
        cursor.into_inner()
    }

    #[test]
    fn installs_upgrades_and_uninstalls_cleanly_in_path_with_spaces() {
        let dir = std::env::temp_dir().join(format!(
            "PyHornet Test Dir {}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        let payload = make_test_payload();

        let opts = InstallOptions {
            install_dir: dir.clone(),
            scope: InstallScope::User,
            add_to_path: false,
            create_desktop_shortcut: false,
            create_start_menu_shortcuts: false,
            register_in_windows: false,
            copy_uninstaller_from: None,
        };

        let mut milestones = Vec::new();
        let summary = run_install(&payload, &opts, |p, _| milestones.push(p)).unwrap();
        assert!(summary.cli_exe.is_file());
        assert!(summary.studio_exe.is_file());
        assert!(dir.join("config").join("pyhornet.json").is_file());
        assert!(milestones.last() == Some(&100));

        // Upgrade in-place should succeed without errors.
        let summary2 = run_install(&payload, &opts, |_, _| {}).unwrap();
        assert_eq!(summary2.install_dir, dir);

        // Uninstall should cleanly remove all files and the directory.
        run_uninstall(&dir, |_, _| {}).unwrap();
        assert!(!dir.exists());
    }
}
