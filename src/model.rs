use std::collections::BTreeMap;

use ipnet::{Ipv4Net, Ipv6Net};
use jiff::Timestamp;
use nutype::nutype;
use serde::{Deserialize, Serialize};
use url::Url;

/// Which provider a snapshot belongs to. Also the CLI argument.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    clap::ValueEnum,
    Serialize,
    Deserialize,
)]
#[serde(rename_all = "kebab-case")]
pub enum ProviderKind {
    Cloudflare,
}

/// The upstream URLs a snapshot was built from. Never empty; sorted and
/// deduplicated so the serialized order is stable.
#[nutype(
    sanitize(with = |mut urls| { urls.sort(); urls.dedup(); urls }),
    validate(predicate = |urls| !urls.is_empty()),
    derive(Debug, Clone, PartialEq, Eq, AsRef, Deref, Serialize, Deserialize),
)]
pub struct Source(Vec<Url>);

/// The provider's terms for using the list.
#[nutype(
    sanitize(trim),
    validate(not_empty, len_char_max = 2000),
    derive(Debug, Clone, PartialEq, Eq, AsRef, Deref, Serialize, Deserialize)
)]
pub struct Terms(String);

/// One list of prefixes, split by address family.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ranges {
    pub v4: Vec<Ipv4Net>,
    pub v6: Vec<Ipv6Net>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Provider {
    pub kind: ProviderKind,
    pub source: Source,
    pub terms: Terms,
    pub updated: Timestamp,
    /// Union of all groups (or the whole list, for providers without groups).
    #[serde(flatten)]
    pub ranges: Ranges,
    pub groups: BTreeMap<String, Ranges>,
}

#[cfg(test)]
mod tests {
    use jiff::Timestamp;

    use super::*;
    const RESULT_JSON: &str = r#"{
      "kind": "cloudflare",
      "source": ["https://www.cloudflare.com/ips-v4", "https://www.cloudflare.com/ips-v6"],
      "terms": "Published by Cloudflare for allowlisting: https://www.cloudflare.com/ips/",
      "updated": "2026-12-14 10:12:33Z",
      "v4": ["103.21.244.0/22", "103.22.244.0/22"],
      "v6": ["2400:cb00::/32"],
      "groups": {}
    }"#;

    fn parse() -> Provider {
        serde_json::from_str(RESULT_JSON).expect("Should be able to parse RESULT_JSON")
    }

    #[test]
    fn parses() -> Result<(), Box<dyn std::error::Error>> {
        let _sd = parse();
        Ok(())
    }

    #[test]
    fn parses_kind() -> Result<(), Box<dyn std::error::Error>> {
        let sd = parse();
        assert_eq!(sd.kind, ProviderKind::Cloudflare);
        Ok(())
    }
    #[test]
    fn parses_updated() -> Result<(), Box<dyn std::error::Error>> {
        let sd = parse();
        let ts: Timestamp = "2026-12-14 10:12:33Z".parse()?;
        assert_eq!(sd.updated, ts);
        Ok(())
    }
}
