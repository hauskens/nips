//! What each provider must supply. Adding a `ProviderKind` variant does not
//! compile until `ProviderKind::upstream` has an arm for it, and that arm
//! needs a type implementing `Upstream`.

use crate::model::{ProviderKind, Ranges};
use crate::parse::{self, ParseError};

pub trait Upstream {
    /// URLs to fetch; each body is parsed separately and the results merged.
    fn urls(&self) -> &'static [&'static str];
    fn terms(&self) -> &'static str;
    /// Turn one response body into ranges. Pure: no I/O, so tests can feed fixtures.
    fn parse(&self, body: &str) -> Result<Ranges, ParseError>;
}

impl ProviderKind {
    pub fn upstream(self) -> &'static dyn Upstream {
        match self {
            ProviderKind::Cloudflare => &Cloudflare,
        }
    }
}

pub struct Cloudflare;

impl Upstream for Cloudflare {
    fn urls(&self) -> &'static [&'static str] {
        &[
            "https://www.cloudflare.com/ips-v4",
            "https://www.cloudflare.com/ips-v6",
        ]
    }
    fn terms(&self) -> &'static str {
        "Published by Cloudflare for allowlisting: https://www.cloudflare.com/ips/"
    }
    fn parse(&self, body: &str) -> Result<Ranges, ParseError> {
        parse::lines(body)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum FetchError {
    #[error("{url}: {source}")]
    Http {
        url: &'static str,
        source: reqwest::Error,
    },
    #[error("{url}: {source}")]
    Parse {
        url: &'static str,
        source: ParseError,
    },
}

/// The one function that touches the network, shared by every provider.
pub async fn fetch_ranges(
    upstream: &dyn Upstream,
    client: &reqwest::Client,
) -> Result<Ranges, FetchError> {
    let mut all = Ranges::default();
    for &url in upstream.urls() {
        let http = |source| FetchError::Http { url, source };
        let body = client
            .get(url)
            .send()
            .await
            .and_then(|r| r.error_for_status())
            .map_err(http)?
            .text()
            .await
            .map_err(http)?;
        let ranges = upstream
            .parse(&body)
            .map_err(|source| FetchError::Parse { url, source })?;
        all.v4.extend(ranges.v4);
        all.v6.extend(ranges.v6);
    }
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cloudflare_parses_its_format() {
        let r = ProviderKind::Cloudflare
            .upstream()
            .parse("173.245.48.0/20\n2400:cb00::/32\n")
            .unwrap();
        assert_eq!(r.v4, vec!["173.245.48.0/20".parse().unwrap()]);
        assert_eq!(r.v6, vec!["2400:cb00::/32".parse().unwrap()]);
    }
}
