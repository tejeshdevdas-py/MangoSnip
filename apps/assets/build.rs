#[cfg(windows)]
fn main() {
    use std::{env, path::PathBuf, process::Command};

    let target = env::var("TARGET").unwrap();
    if !target.ends_with("windows-msvc") {
        return;
    }
    println!("cargo:rerun-if-changed=../assets/app.rc");
    println!("cargo:rerun-if-changed=../assets/mangosnip.ico");

    let arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap();
    let compiler = find_msvc_tools::find_windows_sdk(&arch)
        .and_then(|sdk| {
            sdk.path()
                .map(|dir| dir.join("rc.exe"))
                .find(|rc| rc.is_file())
        })
        .unwrap_or_else(|| PathBuf::from("rc.exe"));
    let resource = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("app.res");
    let mut rc = Command::new(compiler);
    if env!("CARGO_PKG_NAME") == "server" {
        rc.args(["/d", "SERVER"]);
    }
    let version = env!("CARGO_PKG_VERSION");
    let status = rc
        .current_dir("../assets")
        .arg("/d")
        .arg(format!("VERSION_NUMBERS={},0", version.replace('.', ",")))
        .arg("/d")
        .arg(format!("VERSION_TEXT=\"{version}\""))
        .args(["/nologo", "/fo"])
        .arg(&resource)
        .arg("app.rc")
        .status()
        .expect("Windows SDK resource compiler");
    assert!(status.success(), "Failed to compile MangoSnip app icon");
    println!("cargo:rustc-link-arg-bins={}", resource.display());
}

#[cfg(not(windows))]
fn main() {}
