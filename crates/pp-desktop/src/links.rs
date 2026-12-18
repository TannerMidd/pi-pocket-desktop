//! Shared URL validation and host formatting for external links opened in the system browser
//! (SEC-14, X-63).

/// The longest link the system browser gets (matches Rune's limit for `Tx::open_url`).
pub(crate) const URL_LIMIT: usize = 8192;

/// Parses `raw` as a safe `http` or `https` [`url::Url`] with a valid host, no user info,
/// no control characters or whitespace, and no invalid `%` escapes.
///
/// Callers that require `https` only (such as surface cards) check `url.scheme() == "https"`.
pub(crate) fn safe_web_url(raw: &str) -> Option<url::Url> {
    parse_http_url(raw, false, false)
}

/// Parses `raw` for Markdown web links: `http`, `https`, or `mailto`, using `url::Url`.
///
/// Rejects characters that Rune's `Tx::open_url` refuses (`\`, `"`, `<`, `>`, `` ` ``, `^`,
/// `{`, `|`, `}`) and invalid `%` escapes so accepted links always open cleanly.
pub(crate) fn parse_markdown_web_url(raw: &str) -> Option<url::Url> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > URL_LIMIT
        || trimmed
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || is_disallowed_raw_char(c))
        || bad_percent(trimmed)
    {
        return None;
    }
    let (scheme, _) = trimmed.split_once(':')?;
    if scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https") {
        return parse_http_url(trimmed, true, true);
    }
    if scheme.eq_ignore_ascii_case("mailto") {
        let parsed = url::Url::parse(trimmed).ok()?;
        if parsed.scheme() != "mailto" || !parsed.cannot_be_a_base() {
            return None;
        }
        let to = parsed.path();
        if to.is_empty() || !to.contains('@') {
            return None;
        }
        return Some(parsed);
    }
    None
}

/// Formats `url`'s host (and non-default port, if any) in ASCII punycode for display,
/// matching the web app's `new URL(raw).host` (`web/surfaces-model.js`).
pub(crate) fn host_label(url: &url::Url) -> String {
    match (url.host_str(), url.port()) {
        (Some(host), Some(port)) => format!("{host}:{port}"),
        (Some(host), None) => host.to_owned(),
        (None, _) => String::new(),
    }
}

fn parse_http_url(
    raw: &str,
    allow_userinfo: bool,
    reject_raw_disallowed: bool,
) -> Option<url::Url> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > URL_LIMIT
        || trimmed.chars().any(|c| {
            c.is_whitespace()
                || c.is_control()
                || (reject_raw_disallowed && is_disallowed_raw_char(c))
        })
        || bad_percent(trimmed)
    {
        return None;
    }
    let (scheme, rest) = trimmed.split_once(':')?;
    if !(scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")) {
        return None;
    }
    let after_slashes = rest.strip_prefix("//")?;
    if after_slashes.starts_with('/') {
        return None;
    }
    let auth_end = after_slashes
        .find(['/', '?', '#', '\\'])
        .unwrap_or(after_slashes.len());
    let raw_authority = &after_slashes[..auth_end];
    if allow_userinfo {
        if let Some((user, _)) = raw_authority.rsplit_once('@')
            && (user.is_empty() || user.contains(['[', ']', '@']))
        {
            return None;
        }
    } else if raw_authority.contains('@') {
        return None;
    }

    let parsed = url::Url::parse(trimmed).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    if !allow_userinfo && (!parsed.username().is_empty() || parsed.password().is_some()) {
        return None;
    }
    let host = parsed.host_str()?;
    if host.is_empty() || host.starts_with('.') || host.ends_with('.') || host.contains("..") {
        return None;
    }
    let canonical = parsed.as_str();
    if canonical.len() > URL_LIMIT
        || canonical
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || is_disallowed_raw_char(c))
        || bad_percent(canonical)
    {
        return None;
    }
    Some(parsed)
}

fn is_disallowed_raw_char(c: char) -> bool {
    matches!(c, '\\' | '"' | '<' | '>' | '`' | '^' | '{' | '|' | '}')
}

/// A `%` not followed by two ASCII hex digits, or `%00`.
fn bad_percent(url: &str) -> bool {
    url.match_indices('%').any(|(i, _)| {
        url.get(i + 1..i + 3)
            .is_none_or(|h| h == "00" || !h.bytes().all(|b| b.is_ascii_hexdigit()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t29_safe_web_url_and_host_label_core_cases() {
        let u = safe_web_url("HTTPS://Example.COM:443/path?q=1").expect("uppercase https");
        assert_eq!(u.scheme(), "https");
        assert_eq!(u.as_str(), "https://example.com/path?q=1");
        assert_eq!(host_label(&u), "example.com");

        let with_port = safe_web_url("http://127.0.0.1:8787/cb").expect("http with port");
        assert_eq!(with_port.scheme(), "http");
        assert_eq!(host_label(&with_port), "127.0.0.1:8787");

        let homograph = safe_web_url("https://\u{0430}pple.com/login").expect("idna host");
        assert_eq!(host_label(&homograph), "xn--pple-43d.com");

        let backslash = safe_web_url("https://good.com\\.evil.com/").expect("whatwg slash");
        assert_eq!(host_label(&backslash), "good.com");
        assert_eq!(backslash.as_str(), "https://good.com/.evil.com/");

        for bad in [
            "",
            "javascript:alert(1)",
            "file:///etc/passwd",
            "mailto:a@b.c",
            "http:example.com",
            "https:///foo",
            "https://user:pass@example.com/",
            "https://user@example.com/",
            "https://:pass@example.com/",
            "https://@example.com/",
            "https://example.com/a\x00b",
            "https://example.com/a\tb",
            "https://example.com/a b",
            "https://example.com/%zz",
            "https://example.com/%00",
            "https://example.com:99999/",
            "https://.example.com/",
            "https://example.com./",
            "https://a..b.example/",
        ] {
            assert_eq!(safe_web_url(bad), None, "must refuse {bad:?}");
        }
    }
}
