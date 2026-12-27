use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=pyhornet.rc");
    println!("cargo:rerun-if-changed=../../assets/icons/pyhornet.ico");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR set by cargo"));
    let res_file = out_dir.join("pyhornet_cli.res");

    let status = Command::new("rc.exe")
        .args(["/nologo", "/fo"])
        .arg(&res_file)
        .arg("pyhornet.rc")
        .status()
        .expect("rc.exe must be available on PATH via MSVC/Windows SDK environment");

    assert!(status.success(), "rc.exe failed compiling pyhornet.rc");
    println!("cargo:rustc-link-arg-bin=pyhornet={}", res_file.display());
}
