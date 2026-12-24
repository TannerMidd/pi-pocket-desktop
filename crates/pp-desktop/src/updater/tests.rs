//! UPD tests: version order, release choice, asset choice, hosts, the verified download against a
//! stand-in HTTP server, and the AppImage swap in a temporary folder.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::json;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

use super::*;

// ── Version order ─────────────────────────────────────────────────────────

#[test]
fn upd_version_order_includes_pre_releases() {
    let order = [
        "0.1.0-alpha.1",
        "0.1.0-alpha.2",
        "0.1.0-alpha.10",
        "0.1.0-beta.1",
        "0.1.0",
        "0.1.1",
        "0.2.0",
        "1.0.0",
    ];
    for (i, a) in order.iter().enumerate() {
        for (j, b) in order.iter().enumerate() {
            assert_eq!(compare_versions(a, b), i.cmp(&j), "{a} vs {b}");
        }
    }
    assert_eq!(compare_versions("v1.0.0", "1.0.0"), Ordering::Less, "a tag is no version");
    assert_eq!(compare_versions("1.0.0+build.7", "1.0.0"), Ordering::Equal);
    assert_eq!(compare_versions("garbage", "0.0.1"), Ordering::Less);
}

fn release_json(tag: &str, pre: bool, draft: bool) -> serde_json::Value {
    json!({
        "tag_name": tag,
        "prerelease": pre,
        "draft": draft,
        "html_url": format!("https://github.com/TannerMidd/pi-pocket-desktop/releases/tag/{tag}"),
        "assets": [],
    })
}

#[test]
fn upd_newest_release_skips_drafts_and_pre_releases_for_a_full_build() {
    let list = json!([
        release_json("v0.1.0-alpha.10", true, false),
        release_json("v0.1.0-alpha.2", true, false),
        release_json("v0.9.0", false, true),
        release_json("v0.1.0", false, false),
        release_json("not-a-version", false, false),
    ]);
    let releases = parse_releases(&list).expect("list");
    assert_eq!(releases.len(), 3, "the draft and the bad tag are out");

    let newest = newest_release(releases.clone(), "0.1.0-alpha.1").expect("newer");
    assert_eq!(newest.version, "0.1.0", "a full release is newer than every alpha");

    let alphas: Vec<Release> = releases.iter().filter(|r| r.prerelease).cloned().collect();
    assert_eq!(
        newest_release(alphas, "0.1.0-alpha.1").map(|r| r.version),
        Some("0.1.0-alpha.10".to_string())
    );

    let mut later_pre = releases.clone();
    later_pre.push(Release {
        version: "0.2.0-beta.1".into(),
        tag: "v0.2.0-beta.1".into(),
        notes_url: String::new(),
        prerelease: true,
        assets: Vec::new(),
    });
    assert_eq!(
        newest_release(later_pre, "0.1.0"),
        None,
        "a full release build ignores pre-releases"
    );
    assert_eq!(newest_release(releases, "0.1.0"), None, "none is newer");
}

// ── Asset choice ──────────────────────────────────────────────────────────

fn full_release() -> Release {
    let names = [
        "pi-pocket-desktop-x86_64.AppImage",
        "pi-pocket-desktop_0.2.0_amd64.deb",
        "pi-pocket-desktop-linux-x86_64.tar.gz",
        "pi-pocket-desktop-macos-arm64.dmg",
        "pi-pocket-desktop-macos-x64.dmg",
        "pi-pocket-desktop-macos-arm64.tar.gz",
        "pi-pocket-desktop-macos-x64.tar.gz",
        "pi-pocket-desktop-windows-x64-setup.exe",
        "pi-pocket-desktop-windows-x64.zip",
        "SHA256SUMS",
    ];
    Release {
        tag: "v0.2.0".into(),
        version: "0.2.0".into(),
        notes_url: "https://github.com/TannerMidd/pi-pocket-desktop/releases/tag/v0.2.0".into(),
        prerelease: false,
        assets: names
            .iter()
            .map(|n| Asset {
                name: (*n).to_string(),
                url: format!("https://github.com/x/{n}"),
                size: 1,
            })
            .collect(),
    }
}

#[test]
fn upd_a_release_without_a_file_for_this_computer_is_not_offered() {
    let mut alpha3 = full_release();
    alpha3.assets.retain(|a| !a.name.contains("macos-x64"));
    let mac = InstallKind::MacApp {
        bundle: PathBuf::from("/Applications/Pi Pocket Desktop.app"),
    };
    assert!(!has_file_for(&mac, "macos", Arch::X86_64, &alpha3), "no Intel .dmg");
    assert!(has_file_for(&mac, "macos", Arch::Aarch64, &alpha3));
    assert!(has_file_for(&mac, "macos", Arch::X86_64, &full_release()));
    assert!(!has_file_for(&InstallKind::Other, "macos", Arch::X86_64, &alpha3), "no Intel archive");
    assert!(has_file_for(&InstallKind::Other, "macos", Arch::Aarch64, &alpha3));
    assert!(has_file_for(&InstallKind::Other, "linux", Arch::X86_64, &alpha3));
    assert!(has_file_for(&InstallKind::Other, "windows", Arch::X86_64, &alpha3));
    let bsd = has_file_for(&InstallKind::Other, "freebsd", Arch::X86_64, &alpha3);
    assert!(bsd, "no archive is known there: keep the release");
    assert!(has_file_for(&InstallKind::Deb, "linux", Arch::X86_64, &alpha3));

    let releases = vec![alpha3];
    let keep = |r: &Release| has_file_for(&mac, "macos", Arch::X86_64, r);
    let offered: Vec<Release> = releases.into_iter().filter(keep).collect();
    assert_eq!(newest_release(offered, "0.1.0-alpha.2"), None, "an Intel Mac sees no update");
}

#[test]
fn upd_asset_for_each_install_kind_and_arch() {
    let r = full_release();
    let pick = |kind: InstallKind, arch: Arch| asset_for(&kind, arch, &r).map(|a| a.name.clone());
    let p = PathBuf::from("/x");
    assert_eq!(
        pick(InstallKind::AppImage { path: p.clone() }, Arch::X86_64).as_deref(),
        Some("pi-pocket-desktop-x86_64.AppImage")
    );
    assert_eq!(
        pick(InstallKind::Deb, Arch::X86_64).as_deref(),
        Some("pi-pocket-desktop_0.2.0_amd64.deb")
    );
    assert_eq!(
        pick(InstallKind::LinuxArchive { dir: p.clone() }, Arch::X86_64).as_deref(),
        Some("pi-pocket-desktop-linux-x86_64.tar.gz")
    );
    assert_eq!(
        pick(InstallKind::MacApp { bundle: p.clone() }, Arch::Aarch64).as_deref(),
        Some("pi-pocket-desktop-macos-arm64.dmg")
    );
    assert_eq!(
        pick(InstallKind::MacApp { bundle: p.clone() }, Arch::X86_64).as_deref(),
        Some("pi-pocket-desktop-macos-x64.dmg")
    );
    assert_eq!(
        pick(InstallKind::WindowsInstaller { dir: p.clone() }, Arch::X86_64).as_deref(),
        Some("pi-pocket-desktop-windows-x64-setup.exe")
    );
    assert_eq!(pick(InstallKind::Other, Arch::X86_64), None);
    assert_eq!(pick(InstallKind::AppImage { path: p.clone() }, Arch::Aarch64), None);
    assert_eq!(pick(InstallKind::Deb, Arch::Other), None);
    assert_eq!(pick(InstallKind::WindowsInstaller { dir: p }, Arch::Aarch64), None);
}

// ── Hosts and the dev-only override ───────────────────────────────────────

#[test]
fn upd_hosts_allow_only_https_github() {
    for ok in [
        "https://api.github.com/repos/x/releases",
        "https://github.com/x/releases/download/v1/a",
        "https://objects.githubusercontent.com/abc",
        "https://release-assets.githubusercontent.com/abc",
    ] {
        assert_eq!(Hosts::GitHub.check(ok), Ok(()), "{ok}");
    }
    for bad in [
        "http://github.com/x",
        "https://evil.example/x",
        "https://github.com.evil.example/x",
        "https://evil.githubusercontent.com/x",
        "https://127.0.0.1/x",
        "file:///etc/passwd",
        "not a url",
    ] {
        assert!(
            matches!(Hosts::GitHub.check(bad), Err(UpdateError::ForeignHost(_))),
            "{bad}"
        );
    }
    assert_eq!(Hosts::Loopback.check("http://127.0.0.1:9/x"), Ok(()));
    assert!(Hosts::Loopback.check("http://example.com/x").is_err());
}

/// A release build never reads `PI_POCKET_DESKTOP_UPDATE_URL`; a `dev-tooling` build does.
#[test]
fn upd_update_url_override_only_with_dev_tooling() {
    let source = Source::from_override(Some("http://127.0.0.1:1/releases".into()));
    if cfg!(feature = "dev-tooling") {
        assert_eq!(source.api_url, "http://127.0.0.1:1/releases");
        assert_eq!(source.hosts, Hosts::Loopback);
    } else {
        assert_eq!(source.api_url, RELEASES_API_URL);
        assert_eq!(source.hosts, Hosts::GitHub);
    }
    let none = Source::from_override(None);
    assert_eq!(none.api_url, RELEASES_API_URL);
    assert_eq!(none.hosts, Hosts::GitHub);
}

// ── Stand-in HTTP server ──────────────────────────────────────────────────

/// One answer of the stand-in server.
#[derive(Clone)]
struct Reply {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Reply {
    fn ok(body: impl Into<Vec<u8>>) -> Self {
        Self {
            status: 200,
            headers: Vec::new(),
            body: body.into(),
        }
    }
}

/// A server on `127.0.0.1` that answers each path from `routes` (404 for others), forever.
async fn stand_in(routes: HashMap<String, Reply>) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    let routes = Arc::new(routes);
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                return;
            };
            let routes = routes.clone();
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut chunk = [0u8; 1024];
                while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    match sock.read(&mut chunk).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => buf.extend_from_slice(&chunk[..n]),
                    }
                }
                let head = String::from_utf8_lossy(&buf);
                let path = head
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/")
                    .to_string();
                let reply = routes.get(&path).cloned().unwrap_or(Reply {
                    status: 404,
                    headers: Vec::new(),
                    body: b"not found".to_vec(),
                });
                let mut out = format!(
                    "HTTP/1.1 {} X\r\ncontent-length: {}\r\nconnection: close\r\n",
                    reply.status,
                    reply.body.len()
                );
                for (k, v) in &reply.headers {
                    out.push_str(&format!("{k}: {v}\r\n"));
                }
                out.push_str("\r\n");
                let _ = sock.write_all(out.as_bytes()).await;
                let _ = sock.write_all(&reply.body).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    format!("http://{addr}")
}

fn loopback(api_url: String) -> Source {
    Source {
        api_url,
        hosts: Hosts::Loopback,
    }
}

#[tokio::test]
async fn upd_check_finds_a_newer_release_and_skips_drafts() {
    let list = json!([
        release_json("v0.3.0", false, true),
        release_json("v0.2.0", false, false),
        release_json("v0.1.0-alpha.1", true, false),
    ]);
    let base = stand_in(HashMap::from([(
        "/releases".to_string(),
        Reply::ok(list.to_string()),
    )]))
    .await;
    let source = loopback(format!("{base}/releases"));
    let found = check_latest_from(&source, "0.1.0-alpha.1", |_: &Release| true)
        .await
        .expect("check");
    assert_eq!(found.map(|r| r.version), Some("0.2.0".into()), "the draft 0.3.0 is out");
    let none = check_latest_from(&source, "0.2.0", |_: &Release| true).await.expect("check");
    assert_eq!(none, None, "none is newer");
    let skipped = check_latest_from(&source, "0.1.0-alpha.1", |r: &Release| r.version != "0.2.0")
        .await
        .expect("check");
    assert_eq!(skipped, None, "a release that `keep` refuses is not offered");
}

#[tokio::test]
async fn upd_check_rate_limit_is_a_quiet_could_not_check() {
    let base = stand_in(HashMap::from([(
        "/releases".to_string(),
        Reply {
            status: 403,
            headers: vec![("x-ratelimit-remaining".into(), "0".into())],
            body: b"{\"message\":\"API rate limit exceeded\"}".to_vec(),
        },
    )]))
    .await;
    let err = check_latest_from(&loopback(format!("{base}/releases")), "0.1.0", |_: &Release| true)
        .await
        .expect_err("403");
    assert_eq!(err, UpdateError::RateLimited);
    assert!(err.to_string().starts_with("Could not check for updates"), "{err}");
}

#[tokio::test]
async fn upd_check_refuses_a_source_on_a_foreign_host() {
    let source = Source {
        api_url: "http://example.com/releases".into(),
        hosts: Hosts::GitHub,
    };
    let err = check_latest_from(&source, "0.1.0", |_: &Release| true)
        .await
        .expect_err("foreign");
    assert!(matches!(err, UpdateError::ForeignHost(_)), "{err:?}");
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex(ring::digest::digest(&ring::digest::SHA256, bytes).as_ref())
}

const FILE: &str = "pi-pocket-desktop-x86_64.AppImage";

/// A release on `base` whose file is `/file` (of `size`) and whose sums are `/sums`.
fn served_release(base: &str, size: u64) -> (Release, Asset) {
    let asset = Asset {
        name: FILE.into(),
        url: format!("{base}/file"),
        size,
    };
    let release = Release {
        tag: "v0.2.0".into(),
        version: "0.2.0".into(),
        notes_url: String::new(),
        prerelease: false,
        assets: vec![
            asset.clone(),
            Asset {
                name: "SHA256SUMS".into(),
                url: format!("{base}/sums"),
                size: 0,
            },
        ],
    };
    (release, asset)
}

/// A fresh folder for one test (tests only: the app itself uses [`cache_dir`]).
fn test_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ppd-upd-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("test dir");
    dir
}

fn files_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(Result::ok)
                .map(|e| e.file_name().to_string_lossy().to_string())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

async fn download(
    routes: HashMap<String, Reply>,
    size: Option<u64>,
    dir: &Path,
) -> Result<PathBuf, UpdateError> {
    let body_len = routes.get("/file").map_or(0, |r| r.body.len() as u64);
    let base = stand_in(routes).await;
    let (release, asset) = served_release(&base, size.unwrap_or(body_len));
    download_verified_with(Hosts::Loopback, &asset, &release, dir, &|_, _| {}).await
}

#[tokio::test]
async fn upd_download_with_the_right_sum_keeps_a_private_file() {
    let body = b"new appimage bytes".to_vec();
    let sums = format!("{}  {FILE}\n{}  other\n", sha256_hex(&body), sha256_hex(b"x"));
    let dir = test_dir("good");
    let got = download(
        HashMap::from([
            ("/file".to_string(), Reply::ok(body.clone())),
            ("/sums".to_string(), Reply::ok(sums)),
        ]),
        None,
        &dir.join("cache"),
    )
    .await
    .expect("download");
    assert_eq!(std::fs::read(&got).expect("read"), body);
    assert_eq!(files_in(&dir.join("cache")), vec![FILE.to_string()]);
    assert_eq!(sha256_file(&got).expect("sum"), sha256_hex(&body));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = |p: &Path| std::fs::metadata(p).expect("meta").permissions().mode() & 0o777;
        assert_eq!(mode(&dir.join("cache")), 0o700, "the folder is private");
        assert_eq!(mode(&got), 0o600, "the file is private");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn upd_download_with_a_bad_sum_is_refused_and_deleted() {
    let dir = test_dir("badsum");
    let err = download(
        HashMap::from([
            ("/file".to_string(), Reply::ok(b"tampered".to_vec())),
            (
                "/sums".to_string(),
                Reply::ok(format!("{}  {FILE}\n", sha256_hex(b"original"))),
            ),
        ]),
        None,
        &dir,
    )
    .await
    .expect_err("bad sum");
    assert!(matches!(err, UpdateError::Checksum(_)), "{err:?}");
    assert!(files_in(&dir).is_empty(), "nothing stays: {:?}", files_in(&dir));
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn upd_download_without_a_sum_line_is_refused() {
    let dir = test_dir("noline");
    let err = download(
        HashMap::from([
            ("/file".to_string(), Reply::ok(b"bytes".to_vec())),
            ("/sums".to_string(), Reply::ok(format!("{}  other-file\n", sha256_hex(b"bytes")))),
        ]),
        None,
        &dir,
    )
    .await
    .expect_err("no line");
    assert!(matches!(err, UpdateError::Checksum(_)), "{err:?}");
    assert!(files_in(&dir).is_empty(), "{:?}", files_in(&dir));
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn upd_download_redirect_to_a_foreign_host_is_refused() {
    let body = b"bytes".to_vec();
    let dir = test_dir("redirect");
    let err = download(
        HashMap::from([
            (
                "/file".to_string(),
                Reply {
                    status: 302,
                    headers: vec![("location".into(), "http://example.invalid/evil".into())],
                    body: Vec::new(),
                },
            ),
            ("/sums".to_string(), Reply::ok(format!("{}  {FILE}\n", sha256_hex(&body)))),
        ]),
        Some(body.len() as u64),
        &dir,
    )
    .await
    .expect_err("foreign redirect");
    assert_eq!(err, UpdateError::ForeignHost("example.invalid".into()));
    assert!(files_in(&dir).is_empty(), "{:?}", files_in(&dir));
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn upd_download_larger_than_the_release_says_is_refused() {
    let body = vec![7u8; 4096];
    let dir = test_dir("oversize");
    let err = download(
        HashMap::from([
            ("/file".to_string(), Reply::ok(body.clone())),
            ("/sums".to_string(), Reply::ok(format!("{}  {FILE}\n", sha256_hex(&body)))),
        ]),
        Some(100),
        &dir,
    )
    .await
    .expect_err("oversize");
    assert_eq!(err, UpdateError::TooLarge);
    assert!(files_in(&dir).is_empty(), "{:?}", files_in(&dir));

    let base = stand_in(HashMap::new()).await;
    let (release, mut asset) = served_release(&base, MAX_DOWNLOAD_BYTES + 1);
    asset.size = MAX_DOWNLOAD_BYTES + 1;
    let err = download_verified_with(Hosts::Loopback, &asset, &release, &dir, &|_, _| {})
        .await
        .expect_err("over the limit");
    assert_eq!(err, UpdateError::TooLarge, "the 500 MB limit");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn upd_sum_lines_parse_both_forms() {
    let sum = "a".repeat(64);
    assert_eq!(sum_for(&format!("{sum}  name.deb\n"), "name.deb"), Some(sum.clone()));
    assert_eq!(sum_for(&format!("{sum} *name.deb\n"), "name.deb"), Some(sum.clone()));
    assert_eq!(sum_for(&format!("{sum}  name.deb.sig\n"), "name.deb"), None);
    assert_eq!(sum_for("short  name.deb\n", "name.deb"), None);
}

// ── Linux apply ───────────────────────────────────────────────────────────

#[cfg(unix)]
fn script(path: &Path, version: &str) {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::write(path, format!("#!/bin/sh\necho \"pi-pocket-desktop {version}\"\n"))
        .expect("write");
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
}

#[cfg(unix)]
fn appimage_release(version: &str) -> Release {
    Release {
        tag: format!("v{version}"),
        version: version.into(),
        notes_url: String::new(),
        prerelease: false,
        assets: Vec::new(),
    }
}

/// The new AppImage takes the old one's name only after it reports the new version; the old
/// file stays as `.old` until the next start.
#[cfg(unix)]
#[test]
fn upd_appimage_swap_keeps_the_old_file_until_the_new_one_is_verified() {
    let dir = test_dir("appimage-ok");
    let app = dir.join("Pi_Pocket.AppImage");
    let download = dir.join("download");
    script(&app, "0.1.0");
    script(&download, "0.2.0");
    let old_bytes = std::fs::read(&app).expect("old");
    let new_bytes = std::fs::read(&download).expect("new");

    let outcome = apply(
        &InstallKind::AppImage { path: app.clone() },
        &download,
        &appimage_release("0.2.0"),
    )
    .expect("apply");
    let ApplyOutcome::RestartInto(cmd) = outcome else {
        panic!("an AppImage restarts into the new file: {outcome:?}");
    };
    assert_eq!(cmd.args.get(4).map(String::as_str), app.to_str());
    assert_eq!(std::fs::read(&app).expect("app"), new_bytes, "the new file is in place");
    assert_eq!(
        std::fs::read(dir.join("Pi_Pocket.AppImage.old")).expect("old kept"),
        old_bytes
    );
    assert!(!dir.join(".Pi_Pocket.AppImage.new").exists());

    apply_linux::finish_pending(&app);
    assert!(!dir.join("Pi_Pocket.AppImage.old").exists(), "the next start removes .old");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A new file that does not report the new version leaves the installed AppImage as it was.
#[cfg(unix)]
#[test]
fn upd_appimage_that_fails_its_version_check_changes_nothing() {
    let dir = test_dir("appimage-bad");
    let app = dir.join("Pi_Pocket.AppImage");
    let download = dir.join("download");
    script(&app, "0.1.0");
    script(&download, "0.1.5");
    let old_bytes = std::fs::read(&app).expect("old");

    let err = apply(
        &InstallKind::AppImage { path: app.clone() },
        &download,
        &appimage_release("0.2.0"),
    )
    .expect_err("wrong version");
    assert!(matches!(err, UpdateError::Io(_)), "{err:?}");
    assert_eq!(std::fs::read(&app).expect("app"), old_bytes, "the old app is untouched");
    assert!(!dir.join(".Pi_Pocket.AppImage.new").exists(), "no half file stays");
    assert!(!dir.join("Pi_Pocket.AppImage.old").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A folder that the user cannot write gives the manual steps, and changes nothing.
#[cfg(unix)]
#[test]
fn upd_appimage_in_a_read_only_folder_is_manual() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = test_dir("appimage-ro");
    let app_dir = dir.join("ro");
    std::fs::create_dir_all(&app_dir).expect("dir");
    let app = app_dir.join("Pi_Pocket.AppImage");
    let download = dir.join("download");
    script(&app, "0.1.0");
    script(&download, "0.2.0");
    std::fs::set_permissions(&app_dir, std::fs::Permissions::from_mode(0o555)).expect("ro");
    if std::fs::write(app_dir.join("probe"), b"x").is_ok() {
        // Root can write anyway: nothing to prove here.
        let _ = std::fs::remove_file(app_dir.join("probe"));
    } else {
        let outcome = apply(
            &InstallKind::AppImage { path: app.clone() },
            &download,
            &appimage_release("0.2.0"),
        )
        .expect("manual");
        assert!(matches!(outcome, ApplyOutcome::Manual { .. }), "{outcome:?}");
        assert_eq!(files_in(&app_dir), vec!["Pi_Pocket.AppImage".to_string()]);
    }
    std::fs::set_permissions(&app_dir, std::fs::Permissions::from_mode(0o755)).expect("rw");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn upd_deb_and_archive_give_the_command_to_run() {
    let dir = test_dir("manual");
    let downloads = dir.join("Downloads");
    let deb = dir.join("pi-pocket-desktop_0.2.0_amd64.deb");
    std::fs::write(&deb, b"deb").expect("deb");
    let ApplyOutcome::Manual { command, url, .. } =
        apply_linux::apply_deb_into(&deb, &full_release(), &downloads).expect("deb")
    else {
        panic!("a .deb is manual");
    };
    let saved = downloads.join("pi-pocket-desktop_0.2.0_amd64.deb");
    assert!(saved.is_file(), "the package is in Downloads");
    assert_eq!(
        command,
        Some(format!(
            "sudo apt install {}",
            apply_linux::shell_quote(&saved.display().to_string())
        ))
    );
    assert!(url.starts_with("https://github.com/TannerMidd/pi-pocket-desktop/releases"));

    let tar = dir.join("pi-pocket-desktop-linux-x86_64.tar.gz");
    std::fs::write(&tar, b"tar").expect("tar");
    let ApplyOutcome::Manual { command, .. } =
        apply_linux::apply_archive_into(&tar, &full_release(), &downloads).expect("tar")
    else {
        panic!("the archive is manual");
    };
    assert_eq!(
        command,
        Some(format!(
            "cd {} && tar -xzf pi-pocket-desktop-linux-x86_64.tar.gz && ./pi-pocket-desktop-linux-x86_64/install.sh",
            apply_linux::shell_quote(&downloads.display().to_string())
        ))
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn upd_linux_install_kind_from_the_layout() {
    let dir = test_dir("kind");
    let appimage = dir.join("a.AppImage");
    std::fs::write(&appimage, b"x").expect("a");
    let exe = dir.join("exe");
    std::fs::write(&exe, b"x").expect("exe");
    assert_eq!(
        linux_install_kind(&exe, Some(appimage.clone()), None, None),
        InstallKind::AppImage { path: appimage }
    );
    assert_eq!(
        linux_install_kind(Path::new("/opt/pi-pocket-desktop/pi-pocket-desktop"), None, None, None),
        InstallKind::Deb
    );
    let home = dir.join("home");
    let data = home.join(".local/share");
    std::fs::create_dir_all(data.join("pi-pocket-desktop")).expect("data");
    std::fs::create_dir_all(home.join(".local/bin")).expect("bin");
    let bin = home.join(".local/bin/pi-pocket-desktop");
    std::fs::write(&bin, b"x").expect("bin");
    assert_eq!(
        linux_install_kind(&bin, None, Some(home.clone()), Some(data.clone())),
        InstallKind::LinuxArchive {
            dir: data.join("pi-pocket-desktop")
        }
    );
    assert_eq!(
        linux_install_kind(&exe, None, Some(home), Some(data)),
        InstallKind::Other,
        "a dev build"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// ── Seams between the core and the platform files (UPD integration) ──────

/// What `finish` did: the events, the quits, and the commands it started.
#[derive(Default)]
struct Seen {
    events: std::sync::Mutex<Vec<String>>,
    quits: std::sync::atomic::AtomicUsize,
    started: std::sync::Mutex<Vec<RestartCommand>>,
}

fn run_finish(outcome: Result<ApplyOutcome, UpdateError>, start_ok: bool) -> Arc<Seen> {
    let seen = Arc::new(Seen::default());
    let (a, b, c) = (seen.clone(), seen.clone(), seen.clone());
    let emit = move |ev: crate::worker::BackendEvent| {
        a.events.lock().expect("lock").push(format!("{ev:?}"));
    };
    let quit = move || {
        b.quits.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    };
    let start = move |cmd: &RestartCommand| {
        c.started.lock().expect("lock").push(cmd.clone());
        if start_ok {
            Ok(())
        } else {
            Err("Could not start the new version: denied".to_string())
        }
    };
    wiring::finish(outcome, &emit, &quit, &start);
    seen
}

fn quits(seen: &Seen) -> usize {
    seen.quits.load(std::sync::atomic::Ordering::SeqCst)
}

fn events(seen: &Seen) -> Vec<String> {
    seen.events.lock().expect("lock").clone()
}

/// (a) `RestartInto` starts the command, then quits; a command that does not start keeps the
/// app open with the error.
#[test]
fn upd_seam_restart_into_starts_then_quits() {
    let cmd = RestartCommand {
        program: PathBuf::from("/bin/sh"),
        args: vec!["-c".into(), "true".into()],
    };
    let seen = run_finish(Ok(ApplyOutcome::RestartInto(cmd.clone())), true);
    assert_eq!(*seen.started.lock().expect("lock"), vec![cmd.clone()]);
    assert_eq!(quits(&seen), 1);
    assert!(events(&seen).iter().any(|e| e == "AppUpdateRestarting"));

    let seen = run_finish(Ok(ApplyOutcome::RestartInto(cmd)), false);
    assert_eq!(quits(&seen), 0, "the app stays open");
    assert!(
        events(&seen)
            .iter()
            .any(|e| e.contains("AppUpdateFailed") && e.contains("denied")),
        "{:?}",
        events(&seen)
    );
}

/// (b) `QuitForHelper` only quits through the normal path; it starts nothing.
#[test]
fn upd_seam_quit_for_helper_quits_and_starts_nothing() {
    let seen = run_finish(Ok(ApplyOutcome::QuitForHelper), true);
    assert_eq!(quits(&seen), 1);
    assert!(seen.started.lock().expect("lock").is_empty(), "the helper runs already");
    assert!(events(&seen).iter().any(|e| e == "AppUpdateRestarting"));
}

/// (c) An `Err` from `apply` (and `Manual`) keeps the app open and shows why.
#[test]
fn upd_seam_error_and_manual_keep_the_app_open() {
    let seen = run_finish(
        Err(UpdateError::Io("the update helper did not start: denied".into())),
        true,
    );
    assert_eq!(quits(&seen), 0);
    assert!(seen.started.lock().expect("lock").is_empty());
    assert!(
        events(&seen)
            .iter()
            .any(|e| e.contains("AppUpdateFailed") && e.contains("helper did not start")),
        "{:?}",
        events(&seen)
    );

    let seen = run_finish(
        Ok(ApplyOutcome::Manual {
            reason: "r".into(),
            command: Some("c".into()),
            url: "u".into(),
        }),
        true,
    );
    assert_eq!(quits(&seen), 0);
    assert!(events(&seen).iter().any(|e| e.contains("AppUpdateManual")));
}

/// (a) The detached command has its own process group and null stdin, stdout and stderr, so it
/// outlives the app. The child writes what it sees, then the test reads it. The shell reads its 3
/// links before any redirection of its own (the same in bash and dash).
#[cfg(target_os = "linux")]
#[test]
fn upd_seam_detached_command_has_its_own_group_and_null_streams() {
    let dir = test_dir("detached");
    let out = dir.join("out");
    let script = format!(
        "g=$(ps -o pgid= -p $$ | tr -d ' '); i=$(readlink /proc/$$/fd/0); o=$(readlink /proc/$$/fd/1); e=$(readlink /proc/$$/fd/2); printf '%s %s\\n%s\\n%s\\n%s\\n' \"$$\" \"$g\" \"$i\" \"$o\" \"$e\" > '{0}.tmp' && mv '{0}.tmp' '{0}'",
        out.display()
    );
    let cmd = RestartCommand {
        program: PathBuf::from("/bin/sh"),
        args: vec!["-c".into(), script],
    };
    let mut child = wiring::detached_command(&cmd).spawn().expect("start");
    let status = child.wait().expect("wait");
    assert!(status.success());
    let text = std::fs::read_to_string(&out).expect("the child wrote its view");
    let mut lines = text.lines();
    let ids: Vec<&str> = lines.next().unwrap_or_default().split_whitespace().collect();
    assert_eq!(ids.len(), 2, "{text:?}");
    assert_eq!(ids[0], ids[1], "the command leads its own process group: {text:?}");
    let own_group = std::fs::read_to_string("/proc/self/stat")
        .ok()
        .and_then(|s| s.rsplit(')').next().map(str::to_string))
        .and_then(|s| s.split_whitespace().nth(2).map(str::to_string))
        .unwrap_or_default();
    assert_ne!(ids[1], own_group, "not the app's group");
    let streams: Vec<&str> = lines.collect();
    assert_eq!(streams, vec!["/dev/null"; 3], "{text:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// (d) The start hook reaches each platform hook with the right path.
#[test]
fn upd_seam_after_start_calls_each_platform_hook() {
    let dir = test_dir("after-start");

    let app = dir.join("Pi_Pocket.AppImage");
    std::fs::write(&app, b"new").expect("app");
    std::fs::write(dir.join("Pi_Pocket.AppImage.old"), b"old").expect("old");
    assert_eq!(
        after_start_on(&InstallKind::AppImage { path: app.clone() }, &dir, false),
        None
    );
    assert!(app.is_file(), "the running AppImage stays");
    assert!(!dir.join("Pi_Pocket.AppImage.old").exists(), "AppImage: .old removed");

    let bundle = dir.join("Pi Pocket Desktop.app");
    std::fs::create_dir_all(&bundle).expect("bundle");
    std::fs::create_dir_all(dir.join(".Pi Pocket Desktop.app.old")).expect("old bundle");
    std::fs::create_dir_all(dir.join(".Pi Pocket Desktop.app.update")).expect("staging");
    assert_eq!(
        after_start_on(&InstallKind::MacApp { bundle: bundle.clone() }, &dir, false),
        None
    );
    assert!(bundle.is_dir(), "the running bundle stays");
    assert!(!dir.join(".Pi Pocket Desktop.app.old").exists(), "macOS: .old removed");
    assert!(!dir.join(".Pi Pocket Desktop.app.update").exists(), "macOS: staging removed");

    let cache = dir.join("cache");
    std::fs::create_dir_all(&cache).expect("cache");
    let log = cache.join("update-setup.log");
    std::fs::write(
        cache.join("update-result.txt"),
        format!("exit=5\nversion=0.2.0\nlog={}\n", log.display()),
    )
    .expect("result");
    let result = after_start_on(&InstallKind::Other, &cache, true).expect("a Windows result");
    assert!(!result.ok);
    assert_eq!(result.log.as_deref(), Some(log.as_path()));
    assert!(result.message.contains("Setup exit code 5"), "{}", result.message);
    assert_eq!(after_start_on(&InstallKind::Other, &cache, true), None, "it shows once");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A refused download is deleted from the cache; a `Manual` outcome keeps the file for its steps.
#[cfg(unix)]
#[test]
fn upd_fix1_refused_download_is_deleted_manual_keeps_it() {
    let dir = test_dir("discard");
    let app = dir.join("Pi_Pocket.AppImage");
    let download = dir.join("download");
    script(&app, "0.1.0");
    script(&download, "0.1.5");
    let err = wiring::apply_or_discard(
        &InstallKind::AppImage { path: app.clone() },
        &download,
        &appimage_release("0.2.0"),
    )
    .expect_err("wrong version");
    assert!(matches!(err, UpdateError::Io(_)), "{err:?}");
    assert!(!download.exists(), "the refused file is deleted");
    assert!(app.is_file(), "the app stays");

    // A read-only folder gives `Manual`, whose steps use the file: it stays.
    {
        use std::os::unix::fs::PermissionsExt as _;
        let app_dir = dir.join("ro");
        std::fs::create_dir_all(&app_dir).expect("dir");
        let app = app_dir.join("Pi_Pocket.AppImage");
        script(&app, "0.1.0");
        script(&download, "0.2.0");
        std::fs::set_permissions(&app_dir, std::fs::Permissions::from_mode(0o555)).expect("ro");
        if std::fs::write(app_dir.join("probe"), b"x").is_err() {
            let outcome = wiring::apply_or_discard(
                &InstallKind::AppImage { path: app },
                &download,
                &appimage_release("0.2.0"),
            )
            .expect("manual");
            assert!(matches!(outcome, ApplyOutcome::Manual { .. }), "{outcome:?}");
            assert!(download.is_file(), "Manual keeps the file");
        }
        std::fs::set_permissions(&app_dir, std::fs::Permissions::from_mode(0o755)).expect("rw");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// PR2-ROWS (i): the AppImage restart gives the app its own arguments again, each as 1 argument,
/// so an app started with `--url` comes back to the same server.
#[cfg(unix)]
#[test]
fn upd_pr2_appimage_restart_keeps_the_launch_arguments() {
    let dir = test_dir("restart-args");
    let out = dir.join("args");
    let app = dir.join("app.sh");
    std::fs::write(
        &app,
        format!("#!/bin/sh\nfor a; do printf '%s\\n' \"$a\"; done > '{}'\n", out.display()),
    )
    .expect("app");
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&app, std::fs::Permissions::from_mode(0o755)).expect("mode");
    }
    let launch = vec![
        "--url".to_string(),
        "http://h:1/a b".to_string(),
        "$(touch x)".to_string(),
    ];
    let mut cmd = apply_linux::restart_command(&app, &launch);
    // A PID that is not alive, so the line does not wait.
    cmd.args[3] = "999999999".into();
    let status = std::process::Command::new(&cmd.program)
        .args(&cmd.args)
        .status()
        .expect("run");
    assert!(status.success());
    let got = std::fs::read_to_string(&out).expect("the app ran");
    assert_eq!(got.lines().collect::<Vec<_>>(), launch);
    assert!(!dir.join("x").exists() && !std::path::Path::new("x").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

/// The app asks before an install. A no, or an app that cannot ask, installs nothing.
#[tokio::test]
async fn upd_an_install_waits_for_the_answer_about_the_quit() {
    use super::wiring::{Quit, Quitter, may_quit};
    for answer in [Some(true), Some(false), None] {
        let quit: Quitter = Arc::new(move |step| {
            if let (Quit::Ask(tell), Some(yes)) = (step, answer) {
                tell(yes);
            }
        });
        assert_eq!(may_quit(&quit).await, answer == Some(true));
    }
}
