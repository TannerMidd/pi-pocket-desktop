//! Windows (MSVC): links the app's icon and version information into `pi-pocket-desktop.exe`
//! (WIN-ICON). Explorer, the Start menu, Installed apps and Task Manager read them from the `.exe`,
//! and `main` hands icon 1 to Rune for the window and the taskbar (`rune::set_app_icon_resource`).
//! It compiles a generated `.rc` with the Windows SDK's `rc.exe` and passes the `.res` to the
//! linker. No crate: the SDK is already there, as every MSVC build links its libraries. It does
//! nothing for other targets.

use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let icon = Path::new(&env("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("scripts")
        .join("windows")
        .join("pi-pocket-desktop.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    println!("cargo:rerun-if-env-changed=RC");
    if env("CARGO_CFG_TARGET_OS") != "windows" || env("CARGO_CFG_TARGET_ENV") != "msvc" {
        return;
    }

    let out = PathBuf::from(env("OUT_DIR"));
    let rc_file = out.join("pi-pocket-desktop.rc");
    let res_file = out.join("pi-pocket-desktop.res");
    std::fs::write(&rc_file, resource_script(&icon)).expect("write the .rc file");

    let rc = find_rc().unwrap_or_else(|| {
        panic!(
            "rc.exe (Windows SDK) not found: install the Windows 10/11 SDK, or set RC to its path"
        )
    });
    let status = Command::new(&rc)
        .arg("/nologo")
        .arg("/fo")
        .arg(&res_file)
        .arg(&rc_file)
        .status()
        .unwrap_or_else(|e| panic!("{} did not start: {e}", rc.display()));
    assert!(status.success(), "{} failed: {status}", rc.display());
    println!("cargo:rustc-link-arg-bins={}", res_file.display());
}

fn env(key: &str) -> String {
    std::env::var(key).unwrap_or_default()
}

/// Icon 1 (the one Explorer shows) and the version resource, from the package version.
fn resource_script(icon: &Path) -> String {
    let version = env("CARGO_PKG_VERSION");
    let numeric = format!(
        "{},{},{},0",
        env("CARGO_PKG_VERSION_MAJOR"),
        env("CARGO_PKG_VERSION_MINOR"),
        env("CARGO_PKG_VERSION_PATCH")
    );
    let icon = icon.display().to_string().replace('\\', "\\\\");
    format!(
        r#"#pragma code_page(65001)
1 ICON "{icon}"

1 VERSIONINFO
FILEVERSION {numeric}
PRODUCTVERSION {numeric}
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "CompanyName", "Tanner Middleton"
      VALUE "FileDescription", "Pi Pocket Desktop"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "pi-pocket-desktop"
      VALUE "LegalCopyright", "Copyright (c) 2026 Tanner Middleton. MIT License."
      VALUE "OriginalFilename", "pi-pocket-desktop.exe"
      VALUE "ProductName", "Pi Pocket Desktop"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    )
}

/// `RC` when set, else `rc.exe` on `PATH` (a Developer Command Prompt), else the newest Windows
/// 10/11 SDK under `Windows Kits\10\bin` (where the runner and a normal Visual Studio install
/// put it).
fn find_rc() -> Option<PathBuf> {
    if let Some(rc) = std::env::var_os("RC")
        .map(PathBuf::from)
        .filter(|p| p.is_file())
    {
        return Some(rc);
    }
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            let rc = dir.join("rc.exe");
            if rc.is_file() {
                return Some(rc);
            }
        }
    }
    let host = match env("HOST").split('-').next() {
        Some("aarch64") => "arm64",
        Some("i686") => "x86",
        _ => "x64",
    };
    let roots = ["ProgramFiles(x86)", "ProgramFiles"]
        .into_iter()
        .filter_map(std::env::var_os)
        .map(|p| PathBuf::from(p).join("Windows Kits").join("10").join("bin"));
    let mut found: Vec<(Vec<u32>, PathBuf)> = Vec::new();
    for bin in roots {
        let Ok(entries) = std::fs::read_dir(&bin) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok(parts) = name
                .split('.')
                .map(str::parse::<u32>)
                .collect::<Result<Vec<_>, _>>()
            else {
                continue;
            };
            let rc = entry.path().join(host).join("rc.exe");
            if rc.is_file() {
                found.push((parts, rc));
            }
        }
    }
    found.sort();
    found.pop().map(|(_, rc)| rc)
}
