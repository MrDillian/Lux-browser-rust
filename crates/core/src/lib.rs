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
