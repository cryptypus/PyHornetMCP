use std::env;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use walkdir::WalkDir;
use zip::write::SimpleFileOptions;
use zip::CompressionMethod;

fn main() {
    println!("cargo:rerun-if-changed=pyhornet_setup.rc");
    println!("cargo:rerun-if-changed=../../assets/icons/pyhornet.ico");
    println!("cargo:rerun-if-env-changed=PYHORNET_PAYLOAD_ZIP");
    println!("cargo:rerun-if-env-changed=PYHORNET_CLI_BIN");
    println!("cargo:rerun-if-env-changed=PYHORNET_STUDIO_BIN");

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR set by cargo"));
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let repo_root = manifest_dir
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf();

    // 1. Compile Windows icon + VERSIONINFO resource via rc.exe.
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let res_file = out_dir.join("pyhornet_setup.res");
        let status = Command::new("rc.exe")
            .args(["/nologo", "/fo"])
            .arg(&res_file)
            .arg("pyhornet_setup.rc")
            .status()
            .expect("rc.exe must be available via MSVC/Windows SDK environment");
        assert!(status.success(), "rc.exe failed compiling pyhornet_setup.rc");
        println!(
            "cargo:rustc-link-arg-bin=PyHornet-Setup={}",
            res_file.display()
        );
    }

    // 2. Package compressed payload ZIP embedded into PyHornet-Setup.exe.
    let payload_out = out_dir.join("pyhornet_payload.zip");
    if let Ok(prebuilt) = env::var("PYHORNET_PAYLOAD_ZIP") {
        fs::copy(&prebuilt, &payload_out).expect("failed copying PYHORNET_PAYLOAD_ZIP");
        return;
    }

    let profile = env::var("PROFILE").unwrap_or_else(|_| "debug".to_string());
    let cli_bin = env::var("PYHORNET_CLI_BIN")
        .map(PathBuf::from)
        .ok()
        .filter(|p| p.is_file())
        .or_else(|| {
            let p = repo_root.join("target").join(&profile).join("pyhornet.exe");
            p.is_file().then_some(p)
        })
        .or_else(|| {
            let p = repo_root.join("target").join("release").join("pyhornet.exe");
            p.is_file().then_some(p)
        })
        .or_else(|| {
            let p = repo_root.join("target").join("debug").join("pyhornet.exe");
            p.is_file().then_some(p)
        });

    let studio_bin = env::var("PYHORNET_STUDIO_BIN")
        .map(PathBuf::from)
        .ok()
        .filter(|p| p.is_file())
        .or_else(|| {
            let p = repo_root
                .join("studio")
                .join("src-tauri")
                .join("target")
                .join(&profile)
                .join("pyhornet-studio.exe");
            p.is_file().then_some(p)
        })
        .or_else(|| {
            let p = repo_root
                .join("studio")
                .join("src-tauri")
                .join("target")
                .join("release")
                .join("pyhornet-studio.exe");
            p.is_file().then_some(p)
        })
        .or_else(|| {
            let p = repo_root
                .join("studio")
                .join("src-tauri")
                .join("target")
                .join("debug")
                .join("pyhornet-studio.exe");
            p.is_file().then_some(p)
        });

    let file = File::create(&payload_out).expect("failed to create payload zip");
    let mut zw = zip::ZipWriter::new(file);
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    if let Some(cli) = cli_bin {
        println!("cargo:rerun-if-changed={}", cli.display());
        add_file_to_zip(&mut zw, &cli, "cli/pyhornet.exe", opts);
    }
    if let Some(studio) = studio_bin {
        println!("cargo:rerun-if-changed={}", studio.display());
        add_file_to_zip(&mut zw, &studio, "studio/pyhornet-studio.exe", opts);
    }

    let executor_candidates = [
        repo_root
            .join("studio")
            .join("src-tauri")
            .join("target")
            .join(&profile)
            .join("executor.dll"),
        repo_root.join("target").join(&profile).join("executor.dll"),
        repo_root
            .parent()
            .map(|p| p.join("target").join(&profile).join("executor.dll"))
            .unwrap_or_default(),
        repo_root
            .parent()
            .map(|p| p.join("target").join("release").join("executor.dll"))
            .unwrap_or_default(),
    ];
    if let Some(exec_dll) = executor_candidates.iter().find(|p| p.is_file()) {
        println!("cargo:rerun-if-changed={}", exec_dll.display());
        add_file_to_zip(&mut zw, exec_dll, "cli/executor.dll", opts);
        add_file_to_zip(&mut zw, exec_dll, "studio/executor.dll", opts);
    }

    let ico = repo_root.join("assets").join("icons").join("pyhornet.ico");
    if ico.is_file() {
        add_file_to_zip(&mut zw, &ico, "assets/pyhornet.ico", opts);
    }
    for doc in ["README.md", "LICENSE"] {
        let p = repo_root.join(doc);
        if p.is_file() {
            add_file_to_zip(&mut zw, &p, doc, opts);
        }
    }

    add_dir_to_zip(&mut zw, &repo_root.join("docs"), "docs", opts);
    add_dir_to_zip(&mut zw, &repo_root.join("python-agent"), "python-agent", opts);
    add_dir_to_zip(&mut zw, &repo_root.join("examples"), "examples", opts);

    zw.finish().expect("failed finalizing payload zip");
}

fn add_file_to_zip(
    zw: &mut zip::ZipWriter<File>,
    src: &Path,
    dest: &str,
    opts: SimpleFileOptions,
) {
    zw.start_file(dest, opts).expect("start_file failed");
    let mut f = File::open(src).expect("open source file failed");
    io::copy(&mut f, zw).expect("copy to zip failed");
}

fn add_dir_to_zip(
    zw: &mut zip::ZipWriter<File>,
    root: &Path,
    prefix: &str,
    opts: SimpleFileOptions,
) {
    if !root.is_dir() {
        return;
    }
    for entry in WalkDir::new(root)
        .into_iter()
        .filter_entry(|e| {
            let name = e.file_name().to_string_lossy();
            name != "__pycache__" && name != ".pytest_cache" && !name.ends_with(".pyc")
        })
        .flatten()
    {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let Ok(rel) = p.strip_prefix(root) else {
            continue;
        };
        let zip_name = format!(
            "{prefix}/{}",
            rel.to_string_lossy().replace('\\', "/")
        );
        add_file_to_zip(zw, p, &zip_name, opts);
    }
}
