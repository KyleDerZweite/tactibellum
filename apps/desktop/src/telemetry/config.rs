//! Cloud endpoint configuration. Environment wins over the stored app key.

/// Environment override for the Tactibellum cloud base URL.
pub(crate) const CLOUD_BASE_URL_ENV: &str = "TACTIBELLUM_CLOUD_BASE_URL";

/// Persistent key-value key for an explicit cloud base URL.
pub(crate) const CLOUD_BASE_URL_KEY: &str = "cloud_base_url";

/// Release default. Kept unset until the public cloud endpoint is configured;
/// development and tests set the environment variable or app key explicitly.
pub(crate) const DEFAULT_CLOUD_BASE_URL: Option<&str> = None;

/// Trim a base URL and reject values that are not HTTP(S) URLs.
pub(crate) fn normalize_base_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_end_matches('/');
    let lower = trimmed.to_ascii_lowercase();
    if trimmed.is_empty() || !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return None;
    }
    Some(trimmed.to_owned())
}

/// Resolve the active base URL from environment, stored config, or default.
pub(crate) fn resolve_base_url(env: Option<&str>, stored: Option<&str>) -> Option<String> {
    env.and_then(normalize_base_url)
        .or_else(|| stored.and_then(normalize_base_url))
        .or_else(|| DEFAULT_CLOUD_BASE_URL.and_then(normalize_base_url))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_base_urls_and_rejects_other_schemes() {
        assert_eq!(
            normalize_base_url(" http://127.0.0.1:8080/ ").as_deref(),
            Some("http://127.0.0.1:8080")
        );
        assert_eq!(
            normalize_base_url("https://cloud.example.test///").as_deref(),
            Some("https://cloud.example.test")
        );
        assert_eq!(normalize_base_url("ftp://example.test"), None);
        assert_eq!(normalize_base_url("   "), None);
    }

    #[test]
    fn environment_overrides_stored_config() {
        assert_eq!(
            resolve_base_url(Some("http://127.0.0.1:1234"), Some("https://stored.test")).as_deref(),
            Some("http://127.0.0.1:1234")
        );
        assert_eq!(
            resolve_base_url(Some("not a url"), Some("https://stored.test")).as_deref(),
            Some("https://stored.test")
        );
        assert_eq!(resolve_base_url(None, None), None);
    }
}
