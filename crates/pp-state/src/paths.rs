//! The folder picker's path rules, apart from its UI: which paths are whole, how names join, what a folder is
//! called, the steps above it, and its parent. A path may be POSIX (`/home/x`) or Windows (`R:\x`, `R:/x`,
//! `\\host\share`, `//host/share`), with either separator.
//!
//! Port of the web app's `web/sheets/paths.js` (and `shortPath` of `web/ui.js`, `recentLabels` of
//! `web/sheets/folder.js`). The cases of `test/folder-paths.test.ts` are ported in the tests below.

use std::borrow::Cow;

/// One step of a folder's path that the picker can click back up to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Crumb {
    pub name: String,
    pub path: String,
}

/// Whether `path` starts with a drive: a letter and `:`, then the end or a separator (`R:`, `R:\x`, `R:/x`).
fn starts_with_drive(path: &str) -> bool {
    let bytes = path.as_bytes();

    bytes.len() >= 2
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes.get(2), None | Some(b'\\' | b'/'))
}

/// Whether `path` uses Windows path syntax (a drive root, UNC share, or `~\`).
pub fn is_windows_path(path: &str) -> bool {
    starts_with_drive(path) || path.starts_with("\\\\") || path.starts_with("~\\")
}

/// Windows backslashes turned into `/`, without breaking literal `\` characters in POSIX folder names.
fn normalized(path: &str) -> Cow<'_, str> {
    if is_windows_path(path) {
        Cow::Owned(path.replace('\\', "/"))
    } else {
        Cow::Borrowed(path)
    }
}

/// A folder's path with a name added: `/a` and `b` make `/a/b`, `R:\` and `b` make `R:\b`.
pub fn joined(folder: &str, name: &str) -> String {
    let win = is_windows_path(folder);
    let sep = if win && folder.contains('\\') && !folder.contains('/') {
        '\\'
    } else {
        '/'
    };
    let is_sep = |c: char| c == '/' || (win && c == '\\');
    let base = folder.trim_end_matches(is_sep);
    let name = name.trim_start_matches(is_sep);

    format!("{base}{sep}{name}")
}

/// Whether a path is whole rather than a name in the current folder: a root (`/`, `~`), a Windows drive (`R:`,
/// `R:\x`, `R:/x`), or a UNC share (`//host/share`, `\\host\share`). A drive letter followed directly by a name
/// (`c:notes`) stays relative to that drive's current folder.
pub fn whole(path: &str) -> bool {
    let path = path.trim();

    path.starts_with(['~', '/']) || path.starts_with("\\\\") || starts_with_drive(path)
}

/// A typed path resolved for `/api/fs`: a bare drive (`D:`) opens its root (`D:\`), and relative names join
/// `folder`.
pub fn typed_path(text: &str, folder: Option<&str>) -> String {
    let trimmed = text.trim();

    if !whole(trimmed) {
        return joined(folder.unwrap_or(""), trimmed);
    }

    if trimmed.len() == 2 && starts_with_drive(trimmed) {
        format!("{trimmed}\\")
    } else {
        trimmed.to_string()
    }
}

/// `path` with a leading `~` as the server's `home`, when that is known.
pub fn from_home(path: &str, home: Option<&str>) -> String {
    let rest = path
        .strip_prefix('~')
        .filter(|rest| rest.is_empty() || rest.starts_with(['/', '\\']));

    match (rest, home.filter(|home| !home.is_empty())) {
        (Some(rest), Some(home)) if rest.len() < 2 => home.to_string(),
        (Some(rest), Some(home)) => format!("{}{rest}", home.trim_end_matches(['/', '\\'])),
        _ => path.to_string(),
    }
}

/// Whether a failure says a folder is not there yet, and so could be made: only a whole path, as the server makes
/// no other.
pub fn not_there(status: u16, message: &str, target: &str) -> bool {
    status == 404 && message.contains("isn't there") && whole(target)
}

/// A folder's name: the last part of its path, or `~` for home and `/` for the root.
pub fn name_of(path: &str, home: Option<&str>) -> String {
    let at = normalized(path);
    let home = normalized(home.unwrap_or(""));
    let from = home.trim_end_matches('/');
    let at = at.trim_end_matches('/');

    if !from.is_empty() && at == from {
        return "~".to_string();
    }

    match at.rsplit('/').next() {
        Some(last) if !last.is_empty() => last.to_string(),
        _ => "/".to_string(),
    }
}

/// The start of a UNC share in a normalized path: `//host/share`, or `None`.
fn share_of(at: &str) -> Option<&str> {
    let rest = at.strip_prefix("//")?;
    let mut parts = rest.splitn(3, '/');
    let host = parts.next().filter(|part| !part.is_empty())?;
    let share = parts.next().filter(|part| !part.is_empty())?;

    Some(&at[..2 + host.len() + 1 + share.len()])
}

/// The path as steps to click back up to: home, a UNC share, a Windows drive, or `/`, then each folder under it.
/// Paths of the crumbs use `/` as the separator.
pub fn crumbs_of(path: &str, home: Option<&str>) -> Vec<Crumb> {
    let at = normalized(path);
    let home = normalized(home.unwrap_or(""));
    let from = home.trim_end_matches('/');
    let under_home = !from.is_empty()
        && (at == from
            || at
                .strip_prefix(from)
                .is_some_and(|rest| rest.starts_with('/')));
    let share = if under_home { None } else { share_of(&at) };
    let drive = if under_home || share.is_some() {
        None
    } else if starts_with_drive(&at) {
        Some(&at[..2])
    } else {
        None
    };
    let base = if under_home {
        from
    } else {
        share.or(drive).unwrap_or("")
    };
    let (root_name, root_path) = if under_home {
        ("~".to_string(), from.to_string())
    } else if base.is_empty() {
        ("/".to_string(), "/".to_string())
    } else {
        let name = base
            .rsplit('/')
            .next()
            .filter(|name| !name.is_empty())
            .unwrap_or("/");

        (name.to_string(), format!("{base}/"))
    };
    let mut crumbs = vec![Crumb {
        name: root_name,
        path: root_path,
    }];
    let mut here = base.to_string();

    for part in at[base.len()..].split('/').filter(|part| !part.is_empty()) {
        here.push('/');
        here.push_str(part);
        crumbs.push(Crumb {
            name: part.to_string(),
            path: here.clone(),
        });
    }

    crumbs
}

/// A path as people read it: home shown as `~`, a Gondolin sandbox as `sandbox:<name>[/<sub>]`.
pub fn short_path(path: &str, home: Option<&str>) -> String {
    if path.is_empty() {
        return String::new();
    }

    if let Some(rest) = path.strip_prefix("gondolin://") {
        let (name, sub) = match rest.split_once('/') {
            Some((name, sub)) => (name, sub),
            None => (rest, ""),
        };

        if !name.is_empty() && !sub.contains('\n') {
            let sub = if sub.is_empty() || sub == "workspace" {
                String::new()
            } else {
                format!("/{sub}")
            };

            return format!("sandbox:{name}{sub}");
        }
    }

    if let Some(home) = home.filter(|home| !home.is_empty())
        && let Some(rest) = path.strip_prefix(home)
        && (rest.is_empty() || rest.starts_with(['/', '\\']))
    {
        return format!("~{rest}");
    }

    path.to_string()
}

/// The length of the root at the start of `path` (`/`, `R:`, `R:\`, `\\host\share\`, `//host/share/`), in bytes.
fn root_len(path: &str, win: bool) -> usize {
    let is_sep = |b: u8| b == b'/' || (win && b == b'\\');
    let bytes = path.as_bytes();

    if win && starts_with_drive(path) {
        return if bytes.len() > 2 { 3 } else { 2 };
    }

    if bytes.len() >= 2 && is_sep(bytes[0]) && is_sep(bytes[1]) {
        let rest = &bytes[2..];
        let host = rest.iter().position(|&b| is_sep(b));

        if let Some(host) = host.filter(|&host| host > 0) {
            let share_start = 2 + host + 1;
            let share = bytes[share_start..]
                .iter()
                .position(|&b| is_sep(b))
                .unwrap_or(bytes.len() - share_start);

            if share > 0 {
                let end = share_start + share;

                return if end < bytes.len() { end + 1 } else { end };
            }
        }
    }

    usize::from(bytes.first().is_some_and(|&b| is_sep(b)))
}

/// The folder above `path`, as the server's `/api/fs` gives it (`dirname`), or `None` at a root or for a single
/// relative name. A UNC share (`\\host\share`, `//host/share`) and a drive (`R:\`) are roots. The separator of the
/// path is kept.
pub fn parent_of(path: &str) -> Option<String> {
    let win = is_windows_path(path);
    let is_sep = |c: char| c == '/' || (win && c == '\\');
    let root_len = root_len(path, win);
    let (root, rest) = path.split_at(root_len);
    let rest = rest.trim_end_matches(is_sep);

    if rest.is_empty() {
        return None;
    }

    match rest.rfind(is_sep) {
        Some(index) => {
            let up = rest[..index].trim_end_matches(is_sep);

            Some(format!("{root}{up}"))
        }
        None if root.is_empty() => None,
        None => Some(root.to_string()),
    }
}

/// Recent folders' labels: each one's name, with its parent's where two have the same name.
pub fn recent_labels<S: AsRef<str>>(paths: &[S], home: Option<&str>) -> Vec<String> {
    let names: Vec<String> = paths
        .iter()
        .map(|path| name_of(path.as_ref(), home))
        .collect();

    paths
        .iter()
        .zip(&names)
        .map(|(path, name)| {
            if names.iter().filter(|other| *other == name).count() == 1 {
                return name.clone();
            }

            let short = short_path(path.as_ref(), home).replace('\\', "/");
            let parts: Vec<&str> = short.split('/').collect();

            parts[parts.len().saturating_sub(2)..].join("/")
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn crumb(name: &str, path: &str) -> Crumb {
        Crumb {
            name: name.to_string(),
            path: path.to_string(),
        }
    }

    fn crumb_paths(path: &str, home: &str) -> Vec<String> {
        crumbs_of(path, Some(home))
            .into_iter()
            .map(|crumb| crumb.path)
            .collect()
    }

    #[test]
    fn a_path_is_whole_when_it_starts_at_a_root_home_a_drive_or_a_unc_share() {
        for path in [
            "/",
            "/home/x",
            "~",
            "~/x",
            "~\\x",
            "R:",
            "R:/x",
            "R:\\x",
            "//host/share/x",
            "\\\\host\\share\\x",
        ] {
            assert!(whole(path), "{path}");
        }

        for path in ["notes", "./x", "../x", "C", "c:notes", "\\single", ""] {
            assert!(!whole(path), "{path}");
        }

        assert!(whole("  R:  "));
    }

    #[test]
    fn windows_syntax_is_a_drive_a_unc_share_or_home_with_a_backslash() {
        for path in ["C:", "C:\\", "c:/x", "\\\\host\\share", "~\\x"] {
            assert!(is_windows_path(path), "{path}");
        }

        for path in ["/home/x", "~/x", "c:notes", "//host/share", "\\single", ""] {
            assert!(!is_windows_path(path), "{path}");
        }
    }

    #[test]
    fn joining_keeps_the_folders_separator_and_strips_duplicate_slashes() {
        assert_eq!(joined("/a", "b"), "/a/b");
        assert_eq!(joined("/", "b"), "/b");
        assert_eq!(joined("/a/", "/b"), "/a/b");
        assert_eq!(joined("R:\\", "work"), "R:\\work");
        assert_eq!(joined("R:\\work\\", "\\a"), "R:\\work\\a");
        assert_eq!(joined("R:/", "work"), "R:/work");
        assert_eq!(joined("\\\\host\\share", "a"), "\\\\host\\share\\a");
        assert_eq!(joined("~", "a"), "~/a");
    }

    #[test]
    fn typed_paths_open_bare_windows_drives_at_their_root_and_join_relative_names() {
        assert_eq!(typed_path("D:", Some("C:\\Users\\me")), "D:\\");
        assert_eq!(typed_path("  d:  ", Some("C:\\Users\\me")), "d:\\");
        assert_eq!(typed_path("D:/work", Some("C:\\Users\\me")), "D:/work");
        assert_eq!(
            typed_path("\\\\host\\share", Some("C:\\Users\\me")),
            "\\\\host\\share"
        );
        assert_eq!(
            typed_path("sub", Some("C:\\Users\\me")),
            "C:\\Users\\me\\sub"
        );
        assert_eq!(typed_path("sub", Some("/home/me")), "/home/me/sub");
        assert_eq!(typed_path("~/code", Some("/home/me")), "~/code");
        assert_eq!(
            typed_path("c:notes", Some("C:\\Users\\me")),
            "C:\\Users\\me\\c:notes"
        );
        assert_eq!(typed_path("sub", None), "/sub");
    }

    #[test]
    fn a_folders_name_is_its_last_part_whichever_separator() {
        assert_eq!(name_of("/home/me", Some("/home/me")), "~");
        assert_eq!(name_of("C:\\Users\\me", Some("C:\\Users\\me")), "~");
        assert_eq!(name_of("C:/Users/me", Some("C:\\Users\\me")), "~");
        assert_eq!(name_of("/home/me/docs", Some("/home/me")), "docs");
        assert_eq!(name_of("/home/me/docs/", Some("/home/me")), "docs");
        assert_eq!(
            name_of("C:\\Users\\me\\docs", Some("C:\\Users\\me")),
            "docs"
        );
        assert_eq!(name_of("R:\\", Some("C:\\Users\\me")), "R:");
        assert_eq!(name_of("/", Some("/home/me")), "/");
        assert_eq!(name_of("/home/me", None), "me");
        assert_eq!(name_of("\\\\host\\share", None), "share");
    }

    #[test]
    fn the_steps_above_a_folder_start_where_the_path_does() {
        assert_eq!(
            crumbs_of("/home/me/docs/a", Some("/home/me")),
            vec![
                crumb("~", "/home/me"),
                crumb("docs", "/home/me/docs"),
                crumb("a", "/home/me/docs/a")
            ],
        );

        // Outside home, from the computer's own root.
        assert_eq!(crumb_paths("/srv/a", "/home/me"), ["/", "/srv", "/srv/a"]);

        // A sibling whose name starts with home's name is not under home.
        assert_eq!(
            crumb_paths("/home/me2/a", "/home/me"),
            ["/", "/home", "/home/me2", "/home/me2/a"]
        );

        // Literal backslashes in POSIX folder names are preserved rather than split as separators.
        assert_eq!(name_of("/srv/a\\b", Some("/home/me")), "a\\b");
        assert_eq!(
            crumbs_of("/srv/a\\b", Some("/home/me")),
            vec![
                crumb("/", "/"),
                crumb("srv", "/srv"),
                crumb("a\\b", "/srv/a\\b")
            ],
        );
        assert_eq!(joined("/srv/a\\b", "c"), "/srv/a\\b/c");

        // A Windows path under home starts at ~.
        assert_eq!(
            crumbs_of("C:\\Users\\me\\docs", Some("C:\\Users\\me")),
            vec![crumb("~", "C:/Users/me"), crumb("docs", "C:/Users/me/docs")],
        );

        // A Windows path on another drive, with either separator, starts at its drive root.
        for path in ["R:\\work\\a", "R:/work/a"] {
            let crumbs = crumbs_of(path, Some("C:\\Users\\me"));
            let paths: Vec<&str> = crumbs.iter().map(|crumb| crumb.path.as_str()).collect();

            assert_eq!(paths, ["R:/", "R:/work", "R:/work/a"], "{path}");
            assert_eq!(crumbs[0].name, "R:", "{path}");
        }

        // A bare drive is one step, its root.
        assert_eq!(
            crumbs_of("R:", Some("C:\\Users\\me")),
            vec![crumb("R:", "R:/")]
        );

        // A UNC share starts at its own root, with either separator.
        for path in ["//host/share/a/b", "\\\\host\\share\\a\\b"] {
            let share = crumbs_of(path, Some("/home/me"));
            let paths: Vec<&str> = share.iter().map(|crumb| crumb.path.as_str()).collect();

            assert_eq!(
                paths,
                ["//host/share/", "//host/share/a", "//host/share/a/b"],
                "{path}"
            );
            assert_eq!(share[0].name, "share", "{path}");
        }

        // Home itself is one step, called ~.
        assert_eq!(
            crumbs_of("/home/me", Some("/home/me")),
            vec![crumb("~", "/home/me")]
        );
        assert_eq!(
            crumbs_of("/home/me/", Some("/home/me/")),
            vec![crumb("~", "/home/me")]
        );

        // Without a home, every path starts at its own root.
        assert_eq!(crumbs_of("/", None), vec![crumb("/", "/")]);
        assert_eq!(
            crumbs_of("/home/me", None),
            vec![
                crumb("/", "/"),
                crumb("home", "/home"),
                crumb("me", "/home/me")
            ]
        );
    }

    #[test]
    fn only_a_whole_path_can_be_made_and_only_when_the_server_says_it_is_not_there() {
        let nowhere = "That folder isn't there.";

        assert!(not_there(404, nowhere, "/home/me/new"));
        assert!(not_there(404, nowhere, "R:/new"));
        assert!(not_there(404, nowhere, "R:\\new"));
        assert!(not_there(404, nowhere, "\\\\host\\share\\new"));
        assert!(!not_there(404, nowhere, "new"));
        assert!(!not_there(404, "Not found", "/home/me/new"));
        assert!(!not_there(500, nowhere, "/home/me/new"));
    }

    #[test]
    fn short_paths_show_home_as_tilde_and_sandboxes_by_name() {
        assert_eq!(short_path("/home/me", Some("/home/me")), "~");
        assert_eq!(
            short_path("/home/me/code/app", Some("/home/me")),
            "~/code/app"
        );
        assert_eq!(
            short_path("C:\\Users\\me\\code", Some("C:\\Users\\me")),
            "~\\code"
        );
        assert_eq!(
            short_path("/home/me2/code", Some("/home/me")),
            "/home/me2/code"
        );
        assert_eq!(short_path("/srv/app", Some("/home/me")), "/srv/app");
        assert_eq!(short_path("/home/me/code", None), "/home/me/code");
        assert_eq!(short_path("/home/me/code", Some("")), "/home/me/code");
        assert_eq!(short_path("", Some("/home/me")), "");
        assert_eq!(
            short_path("gondolin://box", Some("/home/me")),
            "sandbox:box"
        );
        assert_eq!(
            short_path("gondolin://box/workspace", Some("/home/me")),
            "sandbox:box"
        );
        assert_eq!(
            short_path("gondolin://box/workspace/src", Some("/home/me")),
            "sandbox:box/workspace/src"
        );
        assert_eq!(
            short_path("gondolin://box/", Some("/home/me")),
            "sandbox:box"
        );
        assert_eq!(short_path("gondolin://", Some("/home/me")), "gondolin://");
    }

    #[test]
    fn the_parent_is_the_folder_above_and_roots_have_none() {
        // POSIX.
        assert_eq!(parent_of("/home/me/docs").as_deref(), Some("/home/me"));
        assert_eq!(parent_of("/home/me/docs/").as_deref(), Some("/home/me"));
        assert_eq!(parent_of("/home").as_deref(), Some("/"));
        assert_eq!(parent_of("/"), None);
        assert_eq!(parent_of("/srv/a\\b").as_deref(), Some("/srv"));
        assert_eq!(parent_of("/srv//a").as_deref(), Some("/srv"));

        // Windows drives, either separator.
        assert_eq!(parent_of("C:\\Users\\me").as_deref(), Some("C:\\Users"));
        assert_eq!(parent_of("C:\\Users").as_deref(), Some("C:\\"));
        assert_eq!(parent_of("C:/Users/me").as_deref(), Some("C:/Users"));
        assert_eq!(parent_of("C:/Users").as_deref(), Some("C:/"));
        assert_eq!(parent_of("C:\\"), None);
        assert_eq!(parent_of("C:"), None);

        // UNC shares are roots, either separator.
        assert_eq!(
            parent_of("\\\\host\\share\\a\\b").as_deref(),
            Some("\\\\host\\share\\a")
        );
        assert_eq!(
            parent_of("\\\\host\\share\\a").as_deref(),
            Some("\\\\host\\share\\")
        );
        assert_eq!(parent_of("\\\\host\\share\\"), None);
        assert_eq!(parent_of("\\\\host\\share"), None);
        assert_eq!(
            parent_of("//host/share/a").as_deref(),
            Some("//host/share/")
        );
        assert_eq!(parent_of("//host/share"), None);

        // Home and relative names.
        assert_eq!(parent_of("~/code").as_deref(), Some("~"));
        assert_eq!(parent_of("~\\code").as_deref(), Some("~"));
        assert_eq!(parent_of("~"), None);
        assert_eq!(parent_of("a/b").as_deref(), Some("a"));
        assert_eq!(parent_of("a"), None);
        assert_eq!(parent_of(""), None);
    }

    #[test]
    fn a_tilde_is_the_home_of_the_server() {
        let home = Some("/home/me");

        assert_eq!(from_home("~/project", home), "/home/me/project");
        assert_eq!(from_home("~\\project", Some("C:\\Users\\me")), "C:\\Users\\me\\project");
        assert_eq!(from_home("~", home), "/home/me");
        assert_eq!(from_home("~/", home), "/home/me");
        assert_eq!(from_home("~other/a", home), "~other/a");
        assert_eq!(from_home("/srv/~", home), "/srv/~");
        assert_eq!(from_home("~/project", None), "~/project");
    }

    #[test]
    fn the_parent_matches_the_crumb_above() {
        for (path, home) in [
            ("/home/me/docs/a", "/home/me"),
            ("/srv/a", "/home/me"),
            ("R:/work/a", "C:\\Users\\me"),
            ("//host/share/a/b", "/home/me"),
        ] {
            let crumbs = crumbs_of(path, Some(home));
            let above = &crumbs[crumbs.len() - 2].path;

            assert_eq!(parent_of(path).as_deref(), Some(above.as_str()), "{path}");
        }
    }

    #[test]
    fn recent_labels_add_the_parent_only_where_two_names_match() {
        let home = Some("/home/me");

        assert_eq!(
            recent_labels(
                &["/home/me/a/app", "/srv/b/app", "/home/me/docs", "/home/me"],
                home
            ),
            ["a/app", "b/app", "docs", "~"],
        );
        assert_eq!(
            recent_labels(&["C:\\Users\\me\\x\\app", "R:\\app"], Some("C:\\Users\\me")),
            ["x/app", "R:/app"],
        );
        assert_eq!(
            recent_labels(&["/app", "/srv/app"], home),
            ["/app", "srv/app"]
        );
        assert!(recent_labels::<&str>(&[], home).is_empty());
    }
}
