//! The public URL the guide is served from.

use std::fmt;
use std::str::FromStr;

/// An absolute `http` or `https` URL without a trailing slash, query or fragment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BaseUrl(String);

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("expected an absolute http or https URL without credentials, query or fragment")]
pub struct BaseUrlError;

impl BaseUrl {
    /// Absolute URL of a site path without a leading slash.
    pub(crate) fn join(&self, path: &str) -> String {
        format!("{}/{path}", self.0)
    }
}

impl FromStr for BaseUrl {
    type Err = BaseUrlError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let url = value.trim_end_matches('/');
        let rest = url
            .strip_prefix("https://")
            .or_else(|| url.strip_prefix("http://"))
            .ok_or(BaseUrlError)?;
        let allowed = |c: char| c.is_ascii_alphanumeric() || "-._~:/%[]".contains(c);
        if rest.starts_with(['/', ':']) || rest.is_empty() || !rest.chars().all(allowed) {
            return Err(BaseUrlError);
        }
        Ok(Self(url.to_owned()))
    }
}

impl fmt::Display for BaseUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_absolute_urls_and_drops_trailing_slashes() {
        for (input, expected) in [
            ("https://example.org/", "https://example.org/guide/"),
            ("http://localhost:8080", "http://localhost:8080/guide/"),
            ("https://example.org/app/", "https://example.org/app/guide/"),
        ] {
            assert_eq!(input.parse::<BaseUrl>().unwrap().join("guide/"), expected);
        }
        for input in [
            "",
            "example.org",
            "https://",
            "https:///guide",
            "ftp://example.org",
            "https://user@example.org",
            "https://example.org/?a=1",
            "https://example.org/#top",
            "https://example.org/\"><script>",
        ] {
            assert_eq!(input.parse::<BaseUrl>(), Err(BaseUrlError), "{input}");
        }
    }
}
