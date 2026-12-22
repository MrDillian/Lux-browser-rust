//! Shared navigation boundary for the address bar and engine callbacks.
use url::Url;

pub trait Policy {
    fn allows(&self, url: &Url) -> bool;
}

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum NavigationError {
    #[error("Enter a web address or search term")]
    Empty,
    #[error("Use an HTTP or HTTPS address without embedded credentials")]
    Invalid,
}

/// Validate a fully qualified web address.
///
/// ```
/// assert!(lux_core::web_url("https://example.org").is_ok());
/// assert!(lux_core::web_url("file:///C:/").is_err());
/// ```
pub fn web_url(input: &str) -> Result<Url, NavigationError> {
    let url = Url::parse(input).map_err(|_| NavigationError::Invalid)?;
    if matches!(url.scheme(), "http" | "https")
        && url.has_host()
        && url.username().is_empty()
        && url.password().is_none()
    {
        Ok(url)
    } else {
        Err(NavigationError::Invalid)
    }
}

/// Resolve a typed address. Only explicit searches reach the search provider
/// when the input resembles a URL with an unsupported scheme.
pub fn resolve(input: &str) -> Result<Url, NavigationError> {
    let s = input.trim();
    if s.is_empty() {
        return Err(NavigationError::Empty);
    }
    if s.chars().any(char::is_control) {
        return Err(NavigationError::Invalid);
    }
    let host = s.split(['/', '?', '#']).next().unwrap_or_default();
    if s.contains("://") && !host.contains(' ') {
        return web_url(s);
    }
    if !host.contains(char::is_whitespace)
        && (host.contains('.')
            || host.starts_with('[')
            || host.split(':').next() == Some("localhost"))
    {
        let candidate = web_url(&format!("https://{s}"))?;
        if matches!(
            candidate.host_str(),
            Some("localhost" | "127.0.0.1" | "[::1]")
        ) {
            return web_url(&format!("http://{s}"));
        }
        return Ok(candidate);
    }
    if host.contains(':') && !host.contains(' ') {
        return Err(NavigationError::Invalid);
    }
    let mut url = web_url("https://duckduckgo.com/")?;
    url.query_pairs_mut().append_pair("q", s);
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn addresses() {
        for (raw, expected) in [
            (" EXAMPLE.org/a b ", "https://example.org/a%20b"),
            ("localhost:8080", "http://localhost:8080/"),
            ("[::1]:3000", "http://[::1]:3000/"),
            ("https://例子.测试", "https://xn--fsqu00a.xn--0zwm56d/"),
            ("HTTP://Example.org:80/../x", "http://example.org/x"),
        ] {
            assert_eq!(resolve(raw).unwrap().as_str(), expected);
        }
    }
    #[test]
    fn searches() {
        let q = "rust & C++ #1";
        assert_eq!(resolve(q).unwrap().query(), Some("q=rust+%26+C%2B%2B+%231"));
    }
    #[test]
    fn refused() {
        for s in [
            " ",
            "file:///C:/",
            "data:text/html,test",
            "javascript:alert(1)",
            "https://x:y@example.org",
            "a\nb",
            "https://",
        ] {
            assert!(resolve(s).is_err(), "{s}");
        }
    }
}
