#[cfg(windows)]
fn main() {
    use std::{env, path::PathBuf, process::Command};

    let target = env::var("TARGET").unwrap();
    if !target.ends_with("windows-msvc") {
        return;
    }
    println!("cargo:rerun-if-changed=assets/app.rc");
    println!("cargo:rerun-if-changed=assets/lumenshot.ico");

    let arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap();
    let compiler = find_msvc_tools::find_windows_sdk(&arch)
        .and_then(|sdk| {
            sdk.path()
                .map(|dir| dir.join("rc.exe"))
                .find(|rc| rc.is_file())
        })
        .unwrap_or_else(|| PathBuf::from("rc.exe"));
    let resource = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("app.res");
    let status = Command::new(compiler)
        .current_dir("assets")
        .args(["/nologo", "/fo"])
        .arg(&resource)
        .arg("app.rc")
        .status()
        .expect("Windows SDK resource compiler");
    assert!(status.success(), "Failed to compile LumenShot app icon");
    println!("cargo:rustc-link-arg-bin=lumenshot={}", resource.display());
}

#[cfg(not(windows))]
fn main() {}
