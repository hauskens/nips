use std::collections::{BTreeMap, BTreeSet};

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
    /// Cloudflare's egress addresses (WARP and others), by country, from its
    /// RFC 8805 geofeed. Not the CDN edge: never trust these as proxies.
    CloudflareEgress,
    /// Special-purpose ranges (RFC 1918, loopback, …), built into the crate.
    Special,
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

/// A label for selecting lists (`cdn`, `private`, …): lowercase ASCII
/// letters, digits and `-`.
#[nutype(
    validate(predicate = |t: &str| !t.is_empty()
        && t.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')),
    derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, AsRef, Deref, Serialize, Deserialize)
)]
pub struct Tag(String);

/// One list of prefixes, split by address family.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ranges {
    pub v4: Vec<Ipv4Net>,
    pub v6: Vec<Ipv6Net>,
}

/// A named sub-list of a provider, with its own tags.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    #[serde(flatten)]
    pub ranges: Ranges,
    #[serde(default)]
    pub tags: BTreeSet<Tag>,
    /// What the group is, in the upstream's words (e.g. IANA's `Name`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Provider {
    pub kind: ProviderKind,
    pub source: Source,
    pub terms: Terms,
    pub updated: Timestamp,
    #[serde(default)]
    pub tags: BTreeSet<Tag>,
    /// Union of all groups (or the whole list, for providers without groups).
    #[serde(flatten)]
    pub ranges: Ranges,
    pub groups: BTreeMap<String, Group>,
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
    fn missing_tags_default_to_empty() {
        assert!(parse().tags.is_empty());
    }

    #[test]
    fn parses_group_tags() -> Result<(), Box<dyn std::error::Error>> {
        let g: Group =
            serde_json::from_str(r#"{"v4": ["10.0.0.0/8"], "v6": [], "tags": ["private"]}"#)?;
        assert_eq!(g.tags.len(), 1);
        assert_eq!(g.ranges.v4.len(), 1);
        Ok(())
    }

    #[test]
    fn tag_rules() {
        assert!(Tag::try_new("link-local".to_string()).is_ok());
        assert!(Tag::try_new(String::new()).is_err());
        assert!(Tag::try_new("Cdn".to_string()).is_err());
        assert!(Tag::try_new("a b".to_string()).is_err());
    }

    #[test]
    fn parses_updated() -> Result<(), Box<dyn std::error::Error>> {
        let sd = parse();
        let ts: Timestamp = "2026-12-14 10:12:33Z".parse()?;
        assert_eq!(sd.updated, ts);
        Ok(())
    }
}
