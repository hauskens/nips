//! What each provider must supply. Adding a `ProviderKind` variant does not
//! compile until `ProviderKind::upstream` has an arm for it, and that arm
//! needs a type implementing `Upstream`.

use crate::model::ProviderKind;
use crate::parse::{Format, Grouped, ParseError, merge_into};

/// One place a provider's data comes from. Every source is parsed with its
/// format and the results are merged group by group.
#[derive(Debug, Clone, Copy)]
pub enum Src {
    /// Fetched over HTTP.
    Url { url: &'static str, format: Format },
    /// Compiled into the crate; `url` documents where the data is defined.
    Builtin {
        url: &'static str,
        format: Format,
        body: &'static str,
    },
}

impl Src {
    pub fn url(&self) -> &'static str {
        match *self {
            Src::Url { url, .. } | Src::Builtin { url, .. } => url,
        }
    }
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
}

impl ProviderKind {
    pub fn upstream(self) -> &'static dyn Upstream {
        match self {
            ProviderKind::Cloudflare => &Cloudflare,
            ProviderKind::Special => &Special,
        }
    }
}

pub struct Cloudflare;

impl Upstream for Cloudflare {
    fn sources(&self) -> &'static [Src] {
        &[
            Src::Url {
                url: "https://www.cloudflare.com/ips-v4",
                format: Format::Lines,
            },
            Src::Url {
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

/// Special-purpose blocks: the IANA registries (see `crate::iana`) plus
/// multicast, which they do not list.
pub struct Special;

impl Upstream for Special {
    fn sources(&self) -> &'static [Src] {
        &[
            Src::Url {
                url: "https://www.iana.org/assignments/iana-ipv4-special-registry/iana-ipv4-special-registry-1.csv",
                format: Format::IanaSpecialCsv,
            },
            Src::Url {
                url: "https://www.iana.org/assignments/iana-ipv6-special-registry/iana-ipv6-special-registry-1.csv",
                format: Format::IanaSpecialCsv,
            },
            Src::Builtin {
                url: "https://www.iana.org/assignments/multicast-addresses/",
                format: Format::Sections,
                body: include_str!("special.txt"),
            },
        ]
    }
    fn terms(&self) -> &'static str {
        "IANA Special-Purpose Address Registries; IANA licensing terms: https://www.iana.org/help/licensing-terms"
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
    for src in upstream.sources() {
        let url = src.url();
        let (format, body) = match *src {
            Src::Builtin { format, body, .. } => (format, body.to_string()),
            Src::Url { format, .. } => {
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
                (format, body)
            }
        };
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
    fn builtin_sources_parse() {
        for &kind in <ProviderKind as clap::ValueEnum>::value_variants() {
            for src in kind.upstream().sources() {
                if let Src::Builtin { format, body, url } = *src {
                    format
                        .parse(body)
                        .unwrap_or_else(|e| panic!("{kind:?} {url}: {e}"));
                }
            }
        }
    }

    #[test]
    fn curated_groups_exist_in_the_iana_fixtures() {
        // Every group Special adds tags to must be produced by its sources,
        // or the tag silently goes nowhere.
        let mut g = Format::IanaSpecialCsv
            .parse(include_str!(
                "../tests/fixtures/iana-ipv4-special-registry-1.csv"
            ))
            .unwrap();
        merge_into(
            &mut g,
            Format::IanaSpecialCsv
                .parse(include_str!(
                    "../tests/fixtures/iana-ipv6-special-registry-1.csv"
                ))
                .unwrap(),
        );
        merge_into(
            &mut g,
            Format::Sections.parse(include_str!("special.txt")).unwrap(),
        );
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
