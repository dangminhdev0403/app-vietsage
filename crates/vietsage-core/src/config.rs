//! Shared API configuration and URL normalization.

use crate::error::{CoreError, CoreResult};

/// Default VietSage production API origin.
pub const DEFAULT_BASE_URL: &str = "https://vietsage.com";

/// Normalizes an optional API base URL, enforcing HTTPS and stripping trailing slashes.
///
/// # Errors
///
/// Returns [`CoreError::InsecureApiUrl`] when `value` starts with `http://`.
pub fn normalize_base_url(value: Option<&str>) -> CoreResult<String> {
    let trimmed = value.map(str::trim).unwrap_or_default();
    if trimmed.is_empty() {
        return Ok(DEFAULT_BASE_URL.to_owned());
    }

    let without_trailing_slash = trimmed.trim_end_matches('/');
    if without_trailing_slash.starts_with("http://") {
        return Err(CoreError::InsecureApiUrl {
            url: without_trailing_slash.to_owned(),
        });
    }

    if without_trailing_slash.starts_with("https://") {
        Ok(without_trailing_slash.to_owned())
    } else {
        Ok(format!("https://{without_trailing_slash}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_or_none_returns_default_base_url() {
        assert_eq!(
            normalize_base_url(None).ok().as_deref(),
            Some(DEFAULT_BASE_URL)
        );
        assert_eq!(
            normalize_base_url(Some("   ")).ok().as_deref(),
            Some(DEFAULT_BASE_URL)
        );
    }

    #[test]
    fn strips_trailing_slashes_and_prepends_https() {
        assert_eq!(
            normalize_base_url(Some("vietsage.com///")).ok().as_deref(),
            Some("https://vietsage.com")
        );
        assert_eq!(
            normalize_base_url(Some("https://api.vietsage.com/"))
                .ok()
                .as_deref(),
            Some("https://api.vietsage.com")
        );
    }

    #[test]
    fn rejects_insecure_http_urls() {
        let result = normalize_base_url(Some("http://vietsage.com/"));
        assert!(matches!(
            result,
            Err(CoreError::InsecureApiUrl { ref url }) if url == "http://vietsage.com"
        ));
    }
}
