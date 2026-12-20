//! Markdown-to-speech text normalization (`web/speech.js` parity).
//!
//! Converts PiP's Markdown answers into clean spoken prose for Pippen voice:
//! - Fenced code blocks become `"a code block"` (`"(code)"` for [`plain_text`]).
//! - Inline code spans become readable words (paths, flags, commit hashes, identifiers, short
//!   commands) or `"some code"` for symbol-heavy/long code.
//! - Prose technical words (URLs, `host:port`, `file.ts:42-60`, commit hashes, `--flags`, paths,
//!   known file extensions, `snake_case` identifiers, `npm`/`npx`/`pnpm`) are expanded naturally.
//! - HTML tags (and `<script>`/`<style>` contents), Markdown formatting, table rules, and emoji /
//!   box-drawing glyphs are stripped; arrows become `"to"`/`"from"`.

/// Default maximum spoken characters (`web/assistant-state.js` `SPEECH_CHARS`).
pub const SPEECH_MAX_CHARS: usize = 2000;

const TAIL_CHARS: usize = 48;
const MAX_WORD_CHARS: usize = 300;
const TRAILING_PUNCT: &str = ".,;:!?)]\"'’”…";
const LEADING_PUNCT: &str = "(\"'‘“[";

const FILE_EXTENSIONS: &[&str] = &[
    "ts", "tsx", "mts", "cts", "js", "jsx", "mjs", "cjs", "json", "jsonl", "md", "mdx", "css",
    "scss", "html", "htm", "py", "sh", "bash", "zsh", "fish", "rs", "go", "c", "h", "cpp", "hpp",
    "java", "kt", "rb", "php", "swift", "lua", "yml", "yaml", "toml", "ini", "conf", "cfg", "env",
    "sql", "onnx", "wav", "mp3", "ogg", "flac", "txt", "log", "lock", "png", "jpg", "jpeg", "gif",
    "svg", "webp", "pdf", "zip", "gz", "tgz", "xml", "csv", "tsv", "wasm", "bin", "glb", "gltf",
    "blend", "qml", "pro", "service", "patch", "diff",
];

const DOTFILES: &[&str] = &[
    "env",
    "gitignore",
    "gitattributes",
    "gitmodules",
    "npmrc",
    "nvmrc",
    "prettierrc",
    "prettierignore",
    "eslintrc",
    "eslintignore",
    "editorconfig",
    "dockerignore",
    "bashrc",
    "zshrc",
    "profile",
];

const JS_NAMES: &[&str] = &[
    "Node", "Next", "Nuxt", "Vue", "React", "Three", "Chart", "Express", "Deno", "Ember",
    "Angular", "Svelte", "Solid", "Backbone", "D3", "P5",
];

const LETTERED_COMMANDS: &[&str] = &[
    "npm", "npx", "pnpm", "gh", "ci", "cd", "ls", "rm", "mv", "cp", "pwd", "ssh", "tsc", "jq",
    "rg", "nvm",
];

const LETTERED_IN_PROSE: &[&str] = &["npm", "npx", "pnpm"];

const GIT_REF_PREFIXES: &[&str] = &[
    "origin/",
    "upstream/",
    "feat/",
    "feature/",
    "fix/",
    "bugfix/",
    "hotfix/",
    "chore/",
    "docs/",
    "refactor/",
    "release/",
    "dependabot/",
];

const DOMAIN_TLDS: &[&str] = &[
    "com", "org", "net", "io", "dev", "ai", "app", "co", "gg", "me",
];

fn extension_word(ext_lower: &str) -> Option<&'static str> {
    match ext_lower {
        "json" => Some("JSON"),
        "jsonl" => Some("JSON L"),
        "yaml" | "yml" => Some("yaml"),
        "toml" => Some("toml"),
        "txt" => Some("text"),
        "log" => Some("log"),
        "lock" => Some("lock"),
        "wav" => Some("wave"),
        "conf" => Some("conf"),
        "bash" => Some("bash"),
        "fish" => Some("fish"),
        "java" => Some("java"),
        "lua" => Some("lua"),
        "zip" => Some("zip"),
        "gif" => Some("gif"),
        "jpeg" => Some("jpeg"),
        "webp" => Some("web P"),
        "wasm" => Some("wasm"),
        "blend" => Some("blend"),
        "diff" => Some("diff"),
        "env" => Some("env"),
        _ => None,
    }
}

fn acronym_word(lower: &str) -> Option<&'static str> {
    match lower {
        "api" => Some("API"),
        "url" => Some("URL"),
        "uri" => Some("URI"),
        "http" => Some("HTTP"),
        "https" => Some("HTTPS"),
        "json" => Some("JSON"),
        "html" => Some("HTML"),
        "css" => Some("CSS"),
        "sql" => Some("SQL"),
        "ssh" => Some("SSH"),
        "cli" => Some("CLI"),
        "tts" => Some("TTS"),
        "stt" => Some("STT"),
        "cpu" => Some("CPU"),
        "gpu" => Some("GPU"),
        "tls" => Some("TLS"),
        "pid" => Some("PID"),
        "uuid" => Some("UUID"),
        "xml" => Some("XML"),
        "id" => Some("I D"),
        "ui" => Some("U I"),
        "ip" => Some("I P"),
        "pr" => Some("P R"),
        "os" => Some("O S"),
        "db" => Some("D B"),
        "ai" => Some("A I"),
        "js" => Some("J S"),
        "ts" => Some("T S"),
        "npm" => Some("N P M"),
        "readme" => Some("read me"),
        "changelog" => Some("change log"),
        "todo" => Some("to do"),
        _ => None,
    }
}

fn named_entity(name: &str) -> Option<&'static str> {
    match name {
        "amp" => Some("&"),
        "lt" => Some("<"),
        "gt" => Some(">"),
        "quot" => Some("\""),
        "apos" => Some("'"),
        "nbsp" => Some(" "),
        "hellip" => Some("…"),
        "mdash" => Some("—"),
        "ndash" => Some("–"),
        "lsquo" => Some("‘"),
        "rsquo" => Some("’"),
        "ldquo" => Some("“"),
        "rdquo" => Some("”"),
        "copy" => Some("©"),
        "reg" => Some("®"),
        "trade" => Some("™"),
        "times" => Some("×"),
        "middot" => Some("·"),
        "bull" => Some("•"),
        "rarr" => Some("→"),
        "larr" => Some("←"),
        _ => None,
    }
}

fn decode_entities(text: &str) -> String {
    if !text.contains('&') {
        return text.to_string();
    }
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'&'
            && let Some(rel_semi) = text[i + 1..].find(';')
            && (1..=10).contains(&rel_semi)
        {
            let body = &text[i + 1..i + 1 + rel_semi];
            let decoded =
                if let Some(hex) = body.strip_prefix("#x").or_else(|| body.strip_prefix("#X")) {
                    u32::from_str_radix(hex, 16)
                        .ok()
                        .and_then(char::from_u32)
                        .map(|c| c.to_string())
                } else if let Some(dec) = body.strip_prefix('#') {
                    dec.parse::<u32>()
                        .ok()
                        .and_then(char::from_u32)
                        .map(|c| c.to_string())
                } else {
                    named_entity(body).map(str::to_string)
                };
            if let Some(rep) = decoded {
                out.push_str(&rep);
                i += rel_semi + 2;
                continue;
            }
        }
        let ch = text[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn strip_scripts_and_tags(html: &str) -> String {
    if !html.contains('<') {
        return html.to_string();
    }
    let lower = html.to_ascii_lowercase();
    let mut no_scripts = String::with_capacity(html.len());
    let mut at = 0;
    let mut from = 0;
    while let Some(rel) = lower[from..].find('<') {
        let open = from + rel;
        let tag_kind = ["script", "style"].into_iter().find(|name| {
            let rest = &lower[open + 1..];
            rest.starts_with(name)
                && rest[name.len()..]
                    .chars()
                    .next()
                    .is_none_or(|c| c.is_whitespace() || c == '/' || c == '>')
        });
        let Some(name) = tag_kind else {
            from = open + 1;
            continue;
        };
        no_scripts.push_str(&html[at..open]);
        let close_pat = format!("</{name}");
        let Some(rel_close) = lower[open..].find(&close_pat) else {
            at = html.len();
            break;
        };
        let close = open + rel_close;
        let Some(rel_end) = lower[close..].find('>') else {
            at = html.len();
            break;
        };
        at = close + rel_end + 1;
        from = at;
    }
    no_scripts.push_str(&html[at..]);

    let mut out = String::with_capacity(no_scripts.len());
    let mut pos = 0;
    while let Some(rel_open) = no_scripts[pos..].find('<') {
        let open = pos + rel_open;
        let Some(rel_close) = no_scripts[open + 1..].find('>') else {
            out.push_str(&no_scripts[pos..]);
            return out;
        };
        let close = open + 1 + rel_close;
        let tag = &no_scripts[open + 1..close];
        out.push_str(&no_scripts[pos..open]);
        if tag
            .as_bytes()
            .first()
            .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'/' || *b == b'!')
        {
            let trimmed = tag.trim_start_matches('/');
            let tag_name: String = trimmed
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric())
                .map(|c| c.to_ascii_lowercase())
                .collect();
            if matches!(
                tag_name.as_str(),
                "br" | "p"
                    | "div"
                    | "li"
                    | "tr"
                    | "h1"
                    | "h2"
                    | "h3"
                    | "h4"
                    | "h5"
                    | "h6"
                    | "blockquote"
                    | "pre"
                    | "table"
                    | "ul"
                    | "ol"
                    | "section"
                    | "article"
                    | "details"
                    | "summary"
            ) {
                out.push('\n');
            }
        } else {
            out.push_str(&no_scripts[open..=close]);
        }
        pos = close + 1;
    }
    out.push_str(&no_scripts[pos..]);
    out
}

fn spell(word: &str) -> String {
    let mut out = String::with_capacity(word.len() * 2);
    for (idx, ch) in word.chars().enumerate() {
        if idx > 0 {
            out.push(' ');
        }
        for up in ch.to_uppercase() {
            out.push(up);
        }
    }
    out
}

fn identifier_words(id: &str) -> String {
    let has_lower = id.chars().any(|c| c.is_ascii_lowercase());
    let has_sep = id.contains(['_', '.', '-']);
    let screaming = !has_lower && (has_sep || id.len() >= 5);

    // Insert spaces at camelCase / ACRONYMWord boundaries.
    let chars: Vec<char> = id.chars().collect();
    let mut spaced = String::with_capacity(id.len() + 8);
    for i in 0..chars.len() {
        let c = chars[i];
        if i > 0 {
            let prev = chars[i - 1];
            let next_is_lower = chars.get(i + 1).is_some_and(|n| n.is_ascii_lowercase());
            if ((prev.is_ascii_lowercase() || prev.is_ascii_digit()) && c.is_ascii_uppercase())
                || (prev.is_ascii_uppercase() && c.is_ascii_uppercase() && next_is_lower)
            {
                spaced.push(' ');
            }
        }
        spaced.push(c);
    }

    let mut words = Vec::new();
    for part in spaced.split(|c: char| c.is_whitespace() || matches!(c, '_' | '.' | '-')) {
        if part.is_empty() {
            continue;
        }
        let lower = part.to_ascii_lowercase();
        if let Some(acr) = acronym_word(&lower) {
            words.push(acr.to_string());
        } else {
            let title_case = part.as_bytes().first().is_some_and(u8::is_ascii_uppercase)
                && part.as_bytes().get(1).is_some_and(u8::is_ascii_lowercase);
            if screaming || title_case {
                words.push(lower);
            } else {
                words.push(part.to_string());
            }
        }
    }
    words.join(" ")
}

fn extension_words(ext: &str) -> String {
    let lower = ext.to_ascii_lowercase();
    if let Some(w) = extension_word(&lower) {
        w.to_string()
    } else if lower.len() <= 4 {
        spell(&lower)
    } else {
        lower
    }
}

fn file_words(name: &str, known: bool) -> Option<String> {
    if let Some(rest) = name.strip_prefix('.')
        && !rest.is_empty()
        && !rest.contains('.')
        && rest.as_bytes()[0].is_ascii_alphabetic()
        && rest
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return DOTFILES
            .contains(&rest.to_ascii_lowercase().as_str())
            .then(|| format!("dot {}", identifier_words(name)));
    }
    if let Some(env_suffix) = name.strip_prefix(".env.")
        && !env_suffix.is_empty()
        && env_suffix.as_bytes()[0].is_ascii_alphabetic()
        && env_suffix
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return Some(format!("dot env dot {}", identifier_words(env_suffix)));
    }

    let dot_idx = name.rfind('.')?;
    if dot_idx == 0 {
        return None;
    }
    let ext = &name[dot_idx + 1..];
    if ext.is_empty()
        || ext.len() > 8
        || !ext.as_bytes()[0].is_ascii_alphabetic()
        || !ext.bytes().all(|b| b.is_ascii_alphanumeric())
    {
        return None;
    }
    if known && !FILE_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()) {
        return None;
    }

    let before_ext = &name[..dot_idx];
    let (stem, declaration) = if let Some(s) = before_ext.strip_suffix(".d")
        && !s.is_empty()
    {
        (s, true)
    } else {
        (before_ext, false)
    };
    if stem.is_empty() {
        return None;
    }
    if known && ext == "js" && JS_NAMES.contains(&stem) {
        return Some(format!("{stem} J S"));
    }
    let lead = if stem.starts_with('.') { "dot " } else { "" };
    let d_part = if declaration { "D " } else { "" };
    Some(format!(
        "{lead}{} dot {d_part}{}",
        identifier_words(stem),
        extension_words(ext)
    ))
}

fn has_path_start(word: &str) -> bool {
    let b = word.as_bytes();
    word.starts_with("~/")
        || word.starts_with("~\\")
        || word.starts_with("./")
        || word.starts_with(".\\")
        || word.starts_with("../")
        || word.starts_with("..\\")
        || word.starts_with('/')
        || word.starts_with('\\')
        || (b.len() >= 3
            && b[0].is_ascii_alphabetic()
            && b[1] == b':'
            && (b[2] == b'/' || b[2] == b'\\'))
}

fn path_names(path: &str) -> Vec<&str> {
    path.split(['/', '\\'])
        .filter(|part| {
            !part.is_empty()
                && !matches!(*part, "~" | "." | "..")
                && !(part.len() == 2
                    && part.as_bytes()[0].is_ascii_alphabetic()
                    && part.as_bytes()[1] == b':')
        })
        .collect()
}

fn looks_like_version(part: &str) -> bool {
    let rest = part.strip_prefix('v').unwrap_or(part);
    let mut segs = rest.split('-');
    let Some(core) = segs.next() else {
        return false;
    };
    !core.is_empty()
        && core
            .split('.')
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

fn is_git_ref(word: &str) -> bool {
    let lower = word.to_ascii_lowercase();
    GIT_REF_PREFIXES.iter().any(|p| lower.starts_with(p))
}

fn is_path(word: &str, code: bool) -> bool {
    let body = if word.len() >= 2
        && word.as_bytes()[0].is_ascii_alphabetic()
        && word.as_bytes()[1] == b':'
    {
        &word[2..]
    } else {
        word
    };
    if !body.bytes().all(|b| {
        b.is_ascii_alphanumeric()
            || matches!(
                b,
                b'_' | b'.' | b'@' | b'~' | b'+' | b' ' | b'/' | b'\\' | b'-'
            )
    }) {
        return false;
    }
    let names = path_names(word);
    let Some(&last) = names.last() else {
        return false;
    };
    if word.ends_with('/') || word.ends_with('\\') || file_words(last, true).is_some() {
        return true;
    }
    if has_path_start(word) {
        return if word.starts_with('/') || word.starts_with('\\') {
            names.len() >= 2
        } else {
            true
        };
    }
    code && names.len() >= 3 && !looks_like_version(last) && !is_git_ref(word)
}

fn ends_with_determiner(before: &str) -> bool {
    let trimmed = before.trim_end();
    let last_word = trimmed
        .rsplit(|c: char| !c.is_ascii_alphabetic())
        .next()
        .unwrap_or("");
    matches!(
        last_word.to_ascii_lowercase().as_str(),
        "the" | "a" | "an" | "this" | "that" | "your" | "my" | "its" | "their" | "our"
    )
}

fn path_words(path: &str, before: &str) -> String {
    let names = path_names(path);
    let Some(&last) = names.last() else {
        return path.to_string();
    };
    let trailing = path.ends_with('/') || path.ends_with('\\');
    if !trailing && let Some(file) = file_words(last, false) {
        return file;
    }
    let slash_count = path.bytes().filter(|b| *b == b'/' || *b == b'\\').count();
    let sure = trailing || has_path_start(path) || slash_count >= 2;
    let name = if last.starts_with('.') {
        format!("dot {}", identifier_words(last))
    } else {
        identifier_words(last)
    };
    if !sure {
        return name;
    }
    if ends_with_determiner(before) {
        format!("{name} folder")
    } else {
        format!("the {name} folder")
    }
}

fn is_local_host(host: &str) -> bool {
    host == "localhost"
        || host == "0.0.0.0"
        || host == "::1"
        || host == "[::1]"
        || host == "::"
        || host.starts_with("127.")
}

fn is_domain(host: &str) -> bool {
    let Some((rest, tld)) = host.rsplit_once('.') else {
        return false;
    };
    !rest.is_empty()
        && DOMAIN_TLDS.contains(&tld.to_ascii_lowercase().as_str())
        && rest.split('.').all(|seg| {
            !seg.is_empty() && seg.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

fn url_words(url: &str, before: &str) -> String {
    let lower = url.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("file://") {
        let orig_rest = &url[7..];
        let path_part = if rest.starts_with("localhost/") {
            &orig_rest[9..]
        } else {
            orig_rest
        };
        if path_part.starts_with('/') {
            return path_words(path_part, before);
        }
    }

    let without_scheme = if let Some(idx) = url.find("://") {
        &url[idx + 3..]
    } else {
        url
    };
    let after_auth = match without_scheme.find('@') {
        Some(at) if !without_scheme[..at].contains('/') => &without_scheme[at + 1..],
        _ => without_scheme,
    };
    let (host_port, path_part) = match after_auth.find(['/', '?', '#']) {
        Some(idx) => (&after_auth[..idx], &after_auth[idx..]),
        None => (after_auth, ""),
    };
    let host_raw = if host_port.starts_with('[') {
        host_port.split(']').next().unwrap_or(host_port)
    } else {
        host_port.split(':').next().unwrap_or(host_port)
    };
    let host_lower = host_raw.to_ascii_lowercase();
    let host = host_lower.strip_prefix("www.").unwrap_or(&host_lower);

    if host.is_empty() {
        return "a link".to_string();
    }
    if is_local_host(host) {
        return "a local link".to_string();
    }
    if host == "github.com" {
        let path_clean = path_part.split(['?', '#']).next().unwrap_or("");
        let segs: Vec<&str> = path_clean.split('/').filter(|s| !s.is_empty()).collect();
        if segs.len() >= 4
            && matches!(segs[2], "pull" | "issues")
            && segs[3].bytes().all(|b| b.is_ascii_digit())
            && !segs[3].is_empty()
        {
            let kind = if segs[2] == "pull" {
                "pull request"
            } else {
                "issue"
            };
            return format!("a link to {kind} {} on github dot com", segs[3]);
        }
    }
    format!(
        "a link to {}",
        host.split('.').collect::<Vec<_>>().join(" dot ")
    )
}

fn is_url_start(word: &str) -> bool {
    let lower = word.to_ascii_lowercase();
    (lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("www."))
        && word.len() > 4
}

fn is_scheme_url(word: &str) -> bool {
    let Some(idx) = word.find("://") else {
        return false;
    };
    idx > 0
        && word.len() > idx + 3
        && word.as_bytes()[0].is_ascii_alphabetic()
        && word[..idx]
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'.' | b'-'))
}

fn is_commit_hash(word: &str) -> bool {
    (7..=40).contains(&word.len())
        && word.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        && word.bytes().any(|b| matches!(b, b'a'..=b'f'))
        && word.bytes().any(|b| b.is_ascii_digit())
}

fn hash_words(hash: &str, before: &str) -> String {
    let short = spell(&hash[..4]);
    let last_word = before
        .trim_end_matches(|c: char| !c.is_ascii_alphanumeric())
        .rsplit(|c: char| !c.is_ascii_alphanumeric())
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if matches!(
        last_word.as_str(),
        "commit" | "commits" | "hash" | "sha" | "revision"
    ) {
        short
    } else {
        format!("commit {short}")
    }
}

fn host_port_words(word: &str) -> Option<String> {
    let (host, port) = word.rsplit_once(':')?;
    if host.is_empty()
        || !(2..=5).contains(&port.len())
        || !port.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let lower = host.to_ascii_lowercase();
    if is_local_host(&lower) {
        return Some(format!("localhost port {port}"));
    }
    if is_domain(&lower) {
        return Some(format!(
            "{} port {port}",
            lower.split('.').collect::<Vec<_>>().join(" dot ")
        ));
    }
    None
}

fn flag_words(flag: &str) -> String {
    let stripped = flag.trim_start_matches('-');
    if let Some((name, val)) = stripped.split_once('=') {
        let said_val = if is_simple_ident(val) {
            identifier_words(val)
        } else {
            val.to_string()
        };
        format!("{} equals {said_val}", identifier_words(name))
    } else {
        format!("{} flag", identifier_words(stripped))
    }
}

fn is_simple_ident(word: &str) -> bool {
    !word.is_empty()
        && word
            .as_bytes()
            .first()
            .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_')
        && word
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn with_line<F>(word: &str, before: &str, say: F) -> Option<String>
where
    F: Fn(&str, &str) -> Option<String>,
{
    let colon = word.find(':')?;
    let file_part = &word[..colon];
    if !file_part.contains('.') {
        return None;
    }
    let rest = &word[colon + 1..];
    let (line_a, line_b) =
        if let Some((a, b)) = rest.split_once('-').or_else(|| rest.split_once('–')) {
            if a.is_empty()
                || b.is_empty()
                || !a.bytes().all(|c| c.is_ascii_digit())
                || !b.bytes().all(|c| c.is_ascii_digit())
            {
                return None;
            }
            (a, Some(b))
        } else if let Some((a, col)) = rest.split_once(':') {
            if a.is_empty()
                || col.is_empty()
                || !a.bytes().all(|c| c.is_ascii_digit())
                || !col.bytes().all(|c| c.is_ascii_digit())
            {
                return None;
            }
            (a, None)
        } else if !rest.is_empty() && rest.bytes().all(|c| c.is_ascii_digit()) {
            (rest, None)
        } else {
            return None;
        };

    let said_file = say(file_part, before)?;
    if said_file == file_part {
        return None;
    }
    Some(match line_b {
        Some(b) => format!("{said_file} lines {line_a} to {b}"),
        None => format!("{said_file} line {line_a}"),
    })
}

fn prose_word(word: &str, before: &str) -> String {
    if is_url_start(word) || word.to_ascii_lowercase().starts_with("file://") {
        return url_words(word, before);
    }
    if let Some(said) = host_port_words(word) {
        return said;
    }
    if let Some(said) = with_line(word, before, |f, b| Some(prose_word(f, b))) {
        return said;
    }
    if is_commit_hash(word) {
        return hash_words(word, before);
    }
    if let Some(rest) = word.strip_prefix("--")
        && rest.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
    {
        return flag_words(word);
    }
    if word.contains(['/', '\\']) {
        return if is_path(word, false) {
            path_words(word, before)
        } else {
            word.to_string()
        };
    }
    if word.contains('.') {
        if let Some(file) = file_words(word, true) {
            return file;
        }
        if is_domain(word) {
            return word
                .to_ascii_lowercase()
                .split('.')
                .collect::<Vec<_>>()
                .join(" dot ");
        }
    }
    if LETTERED_IN_PROSE.contains(&word) {
        return spell(word);
    }
    if word.contains('_')
        && word.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
        && word.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return identifier_words(word);
    }
    word.to_string()
}

fn code_word(word: &str, before: &str) -> Option<String> {
    if is_url_start(word) || is_scheme_url(word) {
        return Some(url_words(word, before));
    }
    if let Some(said) = host_port_words(word) {
        return Some(said);
    }
    if let Some(said) = with_line(word, before, code_word) {
        return Some(said);
    }
    if is_commit_hash(word) {
        return Some(hash_words(word, before));
    }
    if word == "--" {
        return Some(String::new());
    }
    if let Some(rest) = word.strip_prefix('-')
        && (1..=3).contains(&rest.len())
        && rest.bytes().all(|b| b.is_ascii_alphabetic())
    {
        return Some(format!("dash {}", spell(rest)));
    }
    if (word.starts_with("--") || word.starts_with('-'))
        && word
            .trim_start_matches('-')
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphabetic)
    {
        return Some(flag_words(word));
    }
    if let Some(rest) = word.strip_prefix('@')
        && let Some((scope, pkg)) = rest.split_once('/')
        && !scope.is_empty()
        && !pkg.is_empty()
        && !pkg.contains('/')
    {
        return Some(identifier_words(pkg));
    }
    if word.contains(['/', '\\']) {
        if is_path(word, true) {
            return Some(path_words(word, before));
        }
        if word.eq_ignore_ascii_case("and/or") {
            return Some("and or".to_string());
        }
        return Some(
            word.split(['/', '\\'])
                .map(|part| {
                    if is_simple_ident(part) {
                        identifier_words(part)
                    } else {
                        part.to_string()
                    }
                })
                .collect::<Vec<_>>()
                .join(" slash "),
        );
    }
    if let Some(ext) = word.strip_prefix("*.")
        && !ext.is_empty()
        && ext.len() <= 8
        && ext.as_bytes()[0].is_ascii_alphabetic()
    {
        return Some(format!("{} files", extension_words(ext)));
    }
    let name = word
        .strip_suffix("()")
        .unwrap_or(word)
        .trim_start_matches('$');
    if LETTERED_COMMANDS.contains(&name) {
        return Some(spell(name));
    }
    if name.contains('.') {
        if let Some(file) = file_words(name, true) {
            return Some(file);
        }
        return Some(
            name.split('.')
                .filter(|p| !p.is_empty())
                .map(identifier_words)
                .collect::<Vec<_>>()
                .join(" dot "),
        );
    }
    if is_simple_ident(name) {
        return Some(identifier_words(name));
    }
    None
}

fn has_code_symbols(text: &str) -> bool {
    text.contains("&&")
        || text.chars().any(|c| {
            matches!(
                c,
                '=' | '(' | ')' | '{' | '}' | ';' | '|' | '[' | ']' | '<' | '>' | '`'
            )
        })
}

fn code_text(raw: &str, before: &str) -> String {
    let text = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        return String::new();
    }
    if text.len() <= MAX_WORD_CHARS
        && !text.contains(' ')
        && let Some(said) = code_word(&text, before)
    {
        return said;
    }
    let without_flag_eq = text
        .split(' ')
        .map(|w| {
            if w.starts_with('-') && w.contains('=') {
                w.replace('=', " ")
            } else {
                w.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    if text.len() > 40 || has_code_symbols(&without_flag_eq) {
        return "some code".to_string();
    }
    let mut ctx = tail(before).to_string();
    let mut out = Vec::new();
    for (idx, word) in text.split(' ').enumerate() {
        let said = if idx == 0
            && !word.ends_with(['/', '\\'])
            && word.contains(['/', '\\'])
            && is_path(word, true)
        {
            let last = path_names(word).last().copied().unwrap_or(word);
            if file_words(last, false).is_none() {
                identifier_words(last)
            } else {
                code_word(word, &ctx).unwrap_or_else(|| word.to_string())
            }
        } else {
            code_word(word, &ctx).unwrap_or_else(|| word.to_string())
        };
        if !said.is_empty() {
            ctx = tail(&format!("{ctx} {said}")).to_string();
            out.push(said);
        }
    }
    out.join(" ")
}

fn tail(text: &str) -> &str {
    let mut count = 0;
    for (idx, _) in text.char_indices().rev() {
        count += 1;
        if count >= TAIL_CHARS {
            return &text[idx..];
        }
    }
    text
}

fn prose_text(text: &str, prior: &str) -> String {
    let mut recent = tail(prior).to_string();
    let mut out = String::with_capacity(text.len());
    let mut pos = 0;
    while pos < text.len() {
        let ws_len = text[pos..]
            .chars()
            .take_while(|c| c.is_whitespace())
            .map(char::len_utf8)
            .sum::<usize>();
        if ws_len > 0 {
            let chunk = &text[pos..pos + ws_len];
            out.push_str(chunk);
            recent = tail(&format!("{recent}{chunk}")).to_string();
            pos += ws_len;
            continue;
        }
        let tok_len = text[pos..]
            .chars()
            .take_while(|c| !c.is_whitespace())
            .map(char::len_utf8)
            .sum::<usize>();
        let token = &text[pos..pos + tok_len];
        pos += tok_len;

        if token.len() > MAX_WORD_CHARS {
            out.push_str(token);
            recent = tail(&format!("{recent}{token}")).to_string();
            continue;
        }

        let lead_len = token
            .chars()
            .take_while(|c| LEADING_PUNCT.contains(*c))
            .map(char::len_utf8)
            .sum::<usize>();
        let rest = &token[lead_len..];
        let trail_len = rest
            .chars()
            .rev()
            .take_while(|c| TRAILING_PUNCT.contains(*c))
            .map(char::len_utf8)
            .sum::<usize>();
        let core_end = rest.len().saturating_sub(trail_len);
        let core = &rest[..core_end];
        let said = if core.is_empty() {
            String::new()
        } else {
            prose_word(core, &recent)
        };
        let piece = format!("{}{said}{}", &token[..lead_len], &rest[core_end..]);
        out.push_str(&piece);
        recent = tail(&format!("{recent}{piece}")).to_string();
    }
    out
}

fn process_inline(raw: &str, phonetic: bool) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prose_buf = String::new();
    let mut i = 0;
    let bytes = raw.as_bytes();

    let flush_prose = |buf: &mut String, out: &mut String| {
        if !buf.is_empty() {
            let decoded = decode_entities(&strip_scripts_and_tags(buf));
            buf.clear();
            if phonetic {
                let ctx = tail(out).to_string();
                out.push_str(&prose_text(&decoded, &ctx));
            } else {
                out.push_str(&decoded);
            }
        }
    };

    while i < bytes.len() {
        // Inline code span: `...` (handles multi-backtick spans).
        if bytes[i] == b'`' {
            let ticks = raw[i..].bytes().take_while(|&b| b == b'`').count();
            let marker = &raw[i..i + ticks];
            if let Some(rel_end) = raw[i + ticks..].find(marker) {
                flush_prose(&mut prose_buf, &mut out);
                let code = decode_entities(raw[i + ticks..i + ticks + rel_end].trim());
                if phonetic {
                    let ctx = tail(&out).to_string();
                    out.push_str(&code_text(&code, &ctx));
                } else {
                    out.push_str(&code.replace('\n', " "));
                }
                i += ticks + rel_end + ticks;
                continue;
            }
        }

        // Markdown image `![alt](href)` or link `[label](href)`.
        let is_image = bytes[i] == b'!' && bytes.get(i + 1) == Some(&b'[');
        let bracket_start = if is_image { i + 1 } else { i };
        if (is_image || bytes[i] == b'[')
            && let Some(rel_close) = raw[bracket_start + 1..].find(']')
        {
            let close_bracket = bracket_start + 1 + rel_close;
            if bytes.get(close_bracket + 1) == Some(&b'(')
                && let Some(rel_paren) = raw[close_bracket + 2..].find(')')
            {
                let label = &raw[bracket_start + 1..close_bracket];
                let href = raw[close_bracket + 2..close_bracket + 2 + rel_paren].trim();
                flush_prose(&mut prose_buf, &mut out);
                if is_image {
                    let alt = decode_entities(label);
                    out.push_str(&alt);
                } else {
                    let bare = label == href
                        || (is_url_start(label) && !label.trim().contains(char::is_whitespace));
                    if phonetic && !href.to_ascii_lowercase().starts_with("mailto:") && bare {
                        let ctx = tail(&out).to_string();
                        out.push_str(&url_words(href, &ctx));
                    } else {
                        out.push_str(&process_inline(label, phonetic));
                    }
                }
                i = close_bracket + 2 + rel_paren + 1;
                continue;
            }
        }

        // Emphasis / strikethrough markers (`**`, `__`, `~~`, `*`).
        if matches!(bytes[i], b'*' | b'~') {
            if bytes.get(i + 1) == Some(&bytes[i]) {
                i += 2;
                continue;
            }
            if bytes[i] == b'*' {
                i += 1;
                continue;
            }
        }

        // Markdown backslash escape (`\_`, `\*`, `\.`).
        if bytes[i] == b'\\'
            && let Some(&next) = bytes.get(i + 1)
            && next.is_ascii_punctuation()
        {
            prose_buf.push(next as char);
            i += 2;
            continue;
        }

        let ch = raw[i..].chars().next().unwrap();
        prose_buf.push(ch);
        i += ch.len_utf8();
    }

    flush_prose(&mut prose_buf, &mut out);
    out
}

fn is_rule_line(line: &str) -> bool {
    line.len() >= 3
        && line.chars().all(|c| {
            c.is_whitespace() || matches!(c, '|' | ':' | '+' | '=' | '-' | '_' | '*' | '~')
        })
}

fn unadorned(text: &str) -> String {
    let text = text
        .replace("->", " to ")
        .replace("=>", " to ")
        .replace("<-", " from ");
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '→' | '⇒' | '⟶' | '➜' | '➡' => out.push_str(" to "),
            '←' | '⇐' | '⟵' | '⬅' => out.push_str(" from "),
            '©' | '®' | '™' => out.push(ch),
            '\u{200d}' | '\u{fe0e}' | '\u{fe0f}' | '\u{20e3}' | '\u{1F3FB}'..='\u{1F3FF}' => {}
            '\u{2500}'..='\u{259F}'
            | '\u{25A0}'..='\u{25FF}'
            | '\u{1F1E6}'..='\u{1F1FF}'
            | '\u{1F300}'..='\u{1FAFF}'
            | '\u{2600}'..='\u{27BF}'
            | '•'
            | '‣'
            | '⁃'
            | '∙'
            | '·' => out.push(' '),
            _ => out.push(ch),
        }
    }
    out
}

fn dedup_words(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut out = Vec::with_capacity(words.len());
    for i in 0..words.len() {
        let cur = words[i].to_ascii_lowercase();
        let next = words.get(i + 1).map(|w| w.to_ascii_lowercase());
        if cur == "flag"
            && next.as_deref().is_some_and(|n| {
                matches!(
                    n,
                    "flag" | "flags" | "option" | "options" | "switch" | "switches"
                )
            })
        {
            continue;
        }
        if cur == "folder"
            && next
                .as_deref()
                .is_some_and(|n| matches!(n, "folder" | "folders" | "directory" | "directories"))
        {
            continue;
        }
        out.push(words[i]);
    }
    out.join(" ")
}

fn text_of(markdown: &str, max_chars: usize, phonetic: bool) -> String {
    let source = markdown
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace("<session-output>", "\n")
        .replace("</session-output>", "\n");
    if source.trim().is_empty() {
        return String::new();
    }

    let mut paragraphs: Vec<String> = Vec::new();
    let mut in_fence: Option<char> = None;
    let mut cur_para: Vec<String> = Vec::new();

    let flush_para = |cur: &mut Vec<String>, paras: &mut Vec<String>| {
        if !cur.is_empty() {
            let joined = cur.join(" ");
            cur.clear();
            let processed = process_inline(&joined, phonetic);
            if !processed.trim().is_empty() {
                paras.push(processed);
            }
        }
    };

    for raw_line in source.lines() {
        let trimmed = raw_line.trim();
        if let Some(fence_ch) = in_fence {
            if trimmed.starts_with(fence_ch)
                && trimmed.chars().take_while(|&c| c == fence_ch).count() >= 3
            {
                in_fence = None;
            }
            continue;
        }

        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            flush_para(&mut cur_para, &mut paragraphs);
            in_fence = trimmed.chars().next();
            paragraphs.push(if phonetic {
                "a code block".to_string()
            } else {
                "(code)".to_string()
            });
            continue;
        }

        if trimmed.is_empty() {
            flush_para(&mut cur_para, &mut paragraphs);
            continue;
        }

        // Horizontal rule / table alignment row.
        if is_rule_line(trimmed) {
            flush_para(&mut cur_para, &mut paragraphs);
            continue;
        }

        // Heading: `# Title`
        let line = trimmed.trim_start_matches('>').trim_start();
        if line.starts_with('#') {
            let hashes = line.bytes().take_while(|&b| b == b'#').count();
            if hashes <= 6 && line.as_bytes().get(hashes) == Some(&b' ') {
                flush_para(&mut cur_para, &mut paragraphs);
                let heading = process_inline(line[hashes + 1..].trim(), phonetic);
                if !heading.trim().is_empty() {
                    paragraphs.push(heading);
                }
                continue;
            }
        }

        // Markdown table row: `| a | b |`
        if line.starts_with('|') && line.ends_with('|') && line.len() > 2 {
            flush_para(&mut cur_para, &mut paragraphs);
            let cells: Vec<String> = line[1..line.len() - 1]
                .split('|')
                .map(|cell| process_inline(cell.trim(), phonetic).trim().to_string())
                .filter(|c| !c.is_empty())
                .collect();
            if !cells.is_empty() {
                paragraphs.push(cells.join(", "));
            }
            continue;
        }

        // Bullet or numbered list item.
        let list_body = line
            .strip_prefix("- ")
            .or_else(|| line.strip_prefix("* "))
            .or_else(|| line.strip_prefix("+ "))
            .or_else(|| {
                let digits = line.bytes().take_while(u8::is_ascii_digit).count();
                if digits > 0 && line[digits..].starts_with(". ") {
                    Some(&line[digits + 2..])
                } else {
                    None
                }
            });
        if let Some(body) = list_body {
            flush_para(&mut cur_para, &mut paragraphs);
            let body = body
                .strip_prefix("[ ] ")
                .or_else(|| body.strip_prefix("[x] "))
                .or_else(|| body.strip_prefix("[X] "))
                .unwrap_or(body);
            let processed = process_inline(body.trim(), phonetic);
            if !processed.trim().is_empty() {
                paragraphs.push(processed);
            }
            continue;
        }

        cur_para.push(line.to_string());
    }
    flush_para(&mut cur_para, &mut paragraphs);

    let cleaned: Vec<String> = paragraphs
        .into_iter()
        .filter_map(|p| {
            let p = if phonetic { unadorned(&p) } else { p };
            let lines: Vec<String> = p
                .lines()
                .map(|l| {
                    let collapsed = l.split_whitespace().collect::<Vec<_>>().join(" ");
                    if phonetic {
                        dedup_words(&collapsed)
                    } else {
                        collapsed
                    }
                })
                .filter(|l| !l.is_empty() && !(phonetic && is_rule_line(l)))
                .collect();
            if lines.is_empty() {
                None
            } else {
                Some(lines.join("\n"))
            }
        })
        .collect();

    let mut plain = cleaned.join("\n\n");
    if plain.chars().count() > max_chars {
        let limit = max_chars.saturating_sub(1).max(1);
        let cut_byte = plain
            .char_indices()
            .nth(limit)
            .map_or(plain.len(), |(idx, _)| idx);
        let slice = &plain[..cut_byte];
        let trimmed = match slice.rfind(' ') {
            Some(sp) if sp * 10 > cut_byte * 7 => slice[..sp].trim_end(),
            _ => slice.trim_end(),
        };
        plain = format!("{trimmed}…");
    }
    plain
}

/// Converts PiP's Markdown reply into clean spoken prose for Pippen voice (`web/speech.js` `speechText`).
pub fn speech_text(markdown: &str, max_chars: usize) -> String {
    text_of(markdown, max_chars, true)
}

/// Converts PiP's Markdown reply into plain text for screen readers (`web/speech.js` `plainText`).
#[cfg(test)]
pub fn plain_text(markdown: &str, max_chars: usize) -> String {
    text_of(markdown, max_chars, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_blocks_and_inline_code_normalize_for_speech() {
        assert_eq!(
            speech_text("Look:\n```ts\nconst x = 1;\n```\nDone.", 2000),
            "Look:\n\na code block\n\nDone."
        );
        assert_eq!(
            plain_text("Look:\n```ts\nconst x = 1;\n```\nDone.", 2000),
            "Look:\n\n(code)\n\nDone."
        );
        assert_eq!(
            speech_text("Run `npm test` with `--no-audit`.", 2000),
            "Run N P M test with no audit flag."
        );
        assert_eq!(
            speech_text("Check `if (a && b) { return c(); }`.", 2000),
            "Check some code."
        );
    }

    #[test]
    fn technical_words_paths_urls_hashes_and_links_speak_naturally() {
        assert_eq!(
            speech_text("Edited src/server/app.ts:42-60 in commit a1b2c3d.", 2000),
            "Edited app dot T S lines 42 to 60 in commit A 1 B 2."
        );
        assert_eq!(
            speech_text("See https://github.com/org/repo/pull/42 for details.", 2000),
            "See a link to pull request 42 on github dot com for details."
        );
        assert_eq!(
            speech_text("Open [Build fix](/s/12) -> done!", 2000),
            "Open Build fix to done!"
        );
        assert_eq!(
            speech_text("Saved in ~/projects/demo/.", 2000),
            "Saved in the demo folder."
        );
    }

    #[test]
    fn html_scripts_entities_and_max_chars_cap_work() {
        assert_eq!(
            speech_text("Hi<script>alert(1)</script> &amp; welcome!", 2000),
            "Hi & welcome!"
        );
        let capped = speech_text("one two three four five six seven", 15);
        assert!(capped.ends_with('…'), "{capped}");
        assert!(capped.chars().count() <= 15, "{capped}");
    }
}
