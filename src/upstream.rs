//! What each provider must supply. Adding a `ProviderKind` variant does not
//! compile until `ProviderKind::upstream` has an arm for it, and that arm
//! needs a type implementing `Upstream`.

use crate::model::ProviderKind;
use crate::parse::{Format, Grouped, ParseError, merge_into};

/// One place a provider's data comes from, fetched over HTTP. Every source is
/// parsed with its format and the results are merged group by group. There
/// are no built-in sources: every range comes from a published upstream.
#[derive(Debug, Clone, Copy)]
pub struct Src {
    pub url: &'static str,
    pub format: Format,
}

pub trait Upstream {
    fn sources(&self) -> &'static [Src];
    fn terms(&self) -> &'static str;
    /// Tags for the provider as a whole.
    fn tags(&self) -> &'static [&'static str] {
        &[]
    }
    /// Our own tags for one group, added to any tags found in the data.
    fn group_tags(&self, _group: &str) -> &'static [&'static str] {
        &[]
    }
    /// Groups come and go with the data (e.g. countries in a geofeed), so
    /// losing one is reported but not refused. Consumers should select these
    /// by tag, which resolves to empty instead of failing.
    fn volatile_groups(&self) -> bool {
        false
    }
    /// Merge adjacent and overlapping prefixes within each group and in the
    /// union. For large feeds of small prefixes; off by default so curated
    /// lists keep the prefixes upstream wrote.
    fn aggregate(&self) -> bool {
        false
    }
}

impl ProviderKind {
    pub fn upstream(self) -> &'static dyn Upstream {
        match self {
            ProviderKind::Cloudflare => &Cloudflare,
            ProviderKind::CloudflareEgress => &CloudflareEgress,
            ProviderKind::Special => &Special,
        }
    }
}

/// Where Cloudflare's egress traffic (WARP and others) leaves from, by
/// country. Almost none of it is inside `Cloudflare`'s ranges.
pub struct CloudflareEgress;

impl Upstream for CloudflareEgress {
    fn sources(&self) -> &'static [Src] {
        &[Src {
            url: "https://api.cloudflare.com/local-ip-ranges.csv",
            format: Format::Geofeed,
        }]
    }
    fn terms(&self) -> &'static str {
        "Cloudflare egress geofeed (RFC 8805), published for geolocation; no explicit license: https://api.cloudflare.com/local-ip-ranges.csv"
    }
    fn tags(&self) -> &'static [&'static str] {
        &["egress"]
    }
    fn volatile_groups(&self) -> bool {
        true
    }
    fn aggregate(&self) -> bool {
        true
    }
}

pub struct Cloudflare;

impl Upstream for Cloudflare {
    fn sources(&self) -> &'static [Src] {
        &[
            Src {
                url: "https://www.cloudflare.com/ips-v4",
                format: Format::Lines,
            },
            Src {
                url: "https://www.cloudflare.com/ips-v6",
                format: Format::Lines,
            },
        ]
    }
    fn terms(&self) -> &'static str {
        "Published by Cloudflare for allowlisting: https://www.cloudflare.com/ips/"
    }
    fn tags(&self) -> &'static [&'static str] {
        &["cdn", "proxy"]
    }
}

/// Special-purpose blocks: the IANA Special-Purpose registries, plus
/// multicast from the Address Space registries, as the former do not list it
/// (see `crate::iana`).
pub struct Special;

impl Upstream for Special {
    fn sources(&self) -> &'static [Src] {
        &[
            Src {
                url: "https://www.iana.org/assignments/iana-ipv4-special-registry/iana-ipv4-special-registry-1.csv",
                format: Format::IanaSpecialCsv,
            },
            Src {
                url: "https://www.iana.org/assignments/iana-ipv6-special-registry/iana-ipv6-special-registry-1.csv",
                format: Format::IanaSpecialCsv,
            },
            Src {
                url: "https://www.iana.org/assignments/ipv4-address-space/ipv4-address-space.csv",
                format: Format::IanaAddressSpaceCsv,
            },
            Src {
                url: "https://www.iana.org/assignments/ipv6-address-space/ipv6-address-space-1.csv",
                format: Format::IanaAddressSpaceCsv,
            },
        ]
    }
    fn terms(&self) -> &'static str {
        "IANA Special-Purpose Address Registries and IPv4/IPv6 Address Space Registries; IANA licensing terms: https://www.iana.org/help/licensing-terms"
    }
    fn group_tags(&self, group: &str) -> &'static [&'static str] {
        match group {
            "rfc1918" | "ula" => &["private"],
            "cgnat" => &["cgnat"],
            "loopback" => &["loopback"],
            "link-local" => &["link-local"],
            "documentation" => &["documentation"],
            "multicast" => &["multicast", "rfc5771", "rfc4291"],
            _ => &[],
        }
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

/// Read every source (fetching the URLs), parse and merge. The one function
/// that touches the network, shared by every provider.
pub async fn fetch_ranges(
    upstream: &dyn Upstream,
    client: &reqwest::Client,
) -> Result<Grouped, FetchError> {
    let mut all = Grouped::new();
    for &Src { url, format } in upstream.sources() {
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
        let groups = format
            .parse(&body)
            .map_err(|source| FetchError::Parse { url, source })?;
        merge_into(&mut all, groups);
    }
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Tag;

    #[test]
    fn curated_groups_exist_in_the_iana_fixtures() {
        // Every group Special adds tags to must be produced by its sources,
        // or the tag silently goes nowhere.
        let mut g = Grouped::new();
        for (format, body) in [
            (
                Format::IanaSpecialCsv,
                include_str!("../tests/fixtures/iana-ipv4-special-registry-1.csv"),
            ),
            (
                Format::IanaSpecialCsv,
                include_str!("../tests/fixtures/iana-ipv6-special-registry-1.csv"),
            ),
            (
                Format::IanaAddressSpaceCsv,
                include_str!("../tests/fixtures/iana-ipv4-address-space.csv"),
            ),
            (
                Format::IanaAddressSpaceCsv,
                include_str!("../tests/fixtures/iana-ipv6-address-space-1.csv"),
            ),
        ] {
            merge_into(&mut g, format.parse(body).unwrap());
        }
        for name in [
            "rfc1918",
            "ula",
            "cgnat",
            "loopback",
            "link-local",
            "documentation",
            "multicast",
        ] {
            assert!(g.contains_key(name), "no group {name}");
            assert!(!Special.group_tags(name).is_empty());
        }
    }

    #[test]
    fn all_declared_tags_are_valid() {
        let groups = [
            "rfc1918",
            "ula",
            "cgnat",
            "loopback",
            "link-local",
            "documentation",
            "multicast",
        ];
        for &kind in <ProviderKind as clap::ValueEnum>::value_variants() {
            let up = kind.upstream();
            let tags = up
                .tags()
                .iter()
                .chain(groups.iter().flat_map(|g| up.group_tags(g)));
            for t in tags {
                assert!(
                    Tag::try_new(t.to_string()).is_ok(),
                    "{kind:?}: bad tag {t:?}"
                );
            }
        }
    }
}
