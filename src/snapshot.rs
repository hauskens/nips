//! Building a `Provider` snapshot from fetched ranges, comparing it with the
//! one stored on disk, and writing it.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use clap::ValueEnum;
use ipnet::{Ipv4Net, Ipv6Net};
use jiff::Timestamp;
use url::Url;

use crate::model::{
    Group, Provider, ProviderKind, Ranges, Source, SourceError, Tag, TagError, Terms, TermsError,
};
use crate::parse::Grouped;

#[derive(Debug, thiserror::Error)]
pub enum SnapshotError {
    #[error("bad upstream url {url:?}: {source}")]
    Url {
        url: &'static str,
        source: url::ParseError,
    },
    #[error("bad source list: {0}")]
    Source(#[from] SourceError),
    #[error("bad terms: {0}")]
    Terms(#[from] TermsError),
    #[error("bad tag {tag:?}: {source}")]
    Tag { tag: String, source: TagError },
    #[error("{path}: {source}")]
    Io { path: PathBuf, source: io::Error },
    #[error("{path}: stored snapshot is not valid ({source}); fix or delete it")]
    BadStored {
        path: PathBuf,
        source: serde_json::Error,
    },
}

/// How a freshly built snapshot relates to the stored one.
#[derive(Debug, PartialEq, Eq)]
pub enum Status {
    /// Nothing stored yet.
    New,
    /// Same data; only the fetch time would differ. Nothing to write.
    Unchanged,
    /// Prefixes added/removed (both may be empty if only `source`/`terms` changed).
    Changed { added: Ranges, removed: Ranges },
}

/// Sort and dedupe, so the output is the same whatever order upstream used.
pub fn normalize(ranges: Ranges) -> Ranges {
    let v4: BTreeSet<_> = ranges.v4.into_iter().collect();
    let v6: BTreeSet<_> = ranges.v6.into_iter().collect();
    Ranges {
        v4: v4.into_iter().collect(),
        v6: v6.into_iter().collect(),
    }
}

/// Merge adjacent and overlapping prefixes into the fewest covering the
/// same addresses; sorted.
pub fn aggregate(ranges: Ranges) -> Ranges {
    normalize(Ranges {
        v4: Ipv4Net::aggregate(&ranges.v4),
        v6: Ipv6Net::aggregate(&ranges.v6),
    })
}

fn tags<'a>(names: impl IntoIterator<Item = &'a str>) -> Result<BTreeSet<Tag>, SnapshotError> {
    names
        .into_iter()
        .map(|tag| {
            Tag::try_new(tag.to_string()).map_err(|source| SnapshotError::Tag {
                tag: tag.to_string(),
                source,
            })
        })
        .collect()
}

/// Build a snapshot for `kind` from freshly fetched ranges. The top-level
/// ranges are the union of everything; named groups are kept as groups, with
/// the tags found in the data plus the provider's own, and the data's names
/// as `comment`.
pub fn build(
    kind: ProviderKind,
    fetched: Grouped,
    now: Timestamp,
) -> Result<Provider, SnapshotError> {
    let upstream = kind.upstream();
    let tidy = if upstream.aggregate() {
        aggregate
    } else {
        normalize
    };
    let urls = upstream
        .sources()
        .iter()
        .map(|src| {
            let url = src.url;
            Url::parse(url).map_err(|source| SnapshotError::Url { url, source })
        })
        .collect::<Result<Vec<_>, _>>()?;

    let mut union = Ranges::default();
    let mut groups = BTreeMap::new();
    for (name, parsed) in fetched {
        union.v4.extend(&parsed.ranges.v4);
        union.v6.extend(&parsed.ranges.v6);
        if !name.is_empty() {
            let tags = tags(
                parsed
                    .tags
                    .iter()
                    .map(String::as_str)
                    .chain(upstream.group_tags(&name).iter().copied()),
            )?;
            let comment = (!parsed.names.is_empty())
                .then(|| parsed.names.into_iter().collect::<Vec<_>>().join("; "));
            groups.insert(
                name,
                Group {
                    ranges: tidy(parsed.ranges),
                    tags,
                    comment,
                },
            );
        }
    }

    Ok(Provider {
        kind,
        source: Source::try_new(urls)?,
        terms: Terms::try_new(upstream.terms().to_string())?,
        updated: now,
        tags: tags(upstream.tags().iter().copied())?,
        ranges: tidy(union),
        groups,
    })
}

/// `<dir>/<kind>.json`, using the same name as the CLI argument.
pub fn path_for(dir: &Path, kind: ProviderKind) -> PathBuf {
    let name = kind
        .to_possible_value()
        .expect("no ProviderKind variant is skipped");
    dir.join(format!("{}.json", name.get_name()))
}

/// The stored snapshot for `kind`, or `None` if there is none yet.
pub fn load(dir: &Path, kind: ProviderKind) -> Result<Option<Provider>, SnapshotError> {
    let path = path_for(dir, kind);
    match fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str(&text)
            .map(Some)
            .map_err(|source| SnapshotError::BadStored { path, source }),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(SnapshotError::Io { path, source }),
    }
}

/// Compare everything except `updated`.
pub fn compare(stored: Option<&Provider>, new: &Provider) -> Status {
    let Some(old) = stored else {
        return Status::New;
    };
    let new_with_old_time = Provider {
        updated: old.updated,
        ..new.clone()
    };
    if &new_with_old_time == old {
        return Status::Unchanged;
    }
    Status::Changed {
        added: difference(&new.ranges, &old.ranges),
        removed: difference(&old.ranges, &new.ranges),
    }
}

/// Groups in the stored snapshot that the new one no longer has. Consumers
/// reference groups by name (`"special.rfc1918"`), so losing one breaks
/// their evaluation; the CLI refuses unless told otherwise.
pub fn removed_groups(stored: Option<&Provider>, new: &Provider) -> Vec<String> {
    stored.map_or_else(Vec::new, |old| {
        old.groups
            .keys()
            .filter(|g| !new.groups.contains_key(*g))
            .cloned()
            .collect()
    })
}

/// An update may at most halve a provider's prefix count…
pub const MAX_SHRINK: usize = 2;
/// …or grow it fivefold; beyond either, upstream was likely truncated or
/// broken, and the CLI refuses unless told otherwise.
pub const MAX_GROWTH: usize = 5;

/// The stored and new prefix counts (v4 + v6, of the union) when they differ
/// by more than `MAX_SHRINK` / `MAX_GROWTH`.
pub fn size_jump(stored: Option<&Provider>, new: &Provider) -> Option<(usize, usize)> {
    let count = |p: &Provider| p.ranges.v4.len() + p.ranges.v6.len();
    let old = count(stored?);
    let new = count(new);
    (old > 0 && (new * MAX_SHRINK < old || new > old * MAX_GROWTH)).then_some((old, new))
}

/// Prefixes in `a` that are not in `b`.
fn difference(a: &Ranges, b: &Ranges) -> Ranges {
    // Sets, not Vec::contains: snapshots can hold tens of thousands of prefixes.
    let b4: BTreeSet<_> = b.v4.iter().collect();
    let b6: BTreeSet<_> = b.v6.iter().collect();
    Ranges {
        v4: a.v4.iter().filter(|n| !b4.contains(n)).copied().collect(),
        v6: a.v6.iter().filter(|n| !b6.contains(n)).copied().collect(),
    }
}

/// Pretty JSON, one prefix per line, trailing newline.
pub fn to_json(provider: &Provider) -> String {
    let mut json = serde_json::to_string_pretty(provider).expect("Provider always serializes");
    json.push('\n');
    json
}

/// Write the snapshot atomically: a crash leaves the old file or the new
/// one, never half of one.
pub fn write(dir: &Path, provider: &Provider) -> Result<PathBuf, SnapshotError> {
    let io_err = |path: &Path| {
        let path = path.to_path_buf();
        move |source| SnapshotError::Io { path, source }
    };
    let path = path_for(dir, provider.kind);
    let tmp = path.with_extension("json.tmp");
    fs::create_dir_all(dir).map_err(io_err(dir))?;
    fs::write(&tmp, to_json(provider)).map_err(io_err(&tmp))?;
    fs::rename(&tmp, &path).map_err(io_err(&path))?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::Parsed;

    fn ranges(v4: &[&str], v6: &[&str]) -> Ranges {
        Ranges {
            v4: v4.iter().map(|s| s.parse().unwrap()).collect(),
            v6: v6.iter().map(|s| s.parse().unwrap()).collect(),
        }
    }

    fn cloudflare(r: Ranges, now: &str) -> Provider {
        build(
            ProviderKind::Cloudflare,
            Grouped::from([(String::new(), Parsed::from_ranges(r))]),
            now.parse().unwrap(),
        )
        .unwrap()
    }

    fn tag_names(t: &BTreeSet<Tag>) -> Vec<&str> {
        t.iter().map(|t| t.as_ref()).collect()
    }

    #[test]
    fn build_unions_groups_and_merges_tags_and_comment() {
        let rfc1918 = Parsed {
            ranges: ranges(&["10.0.0.0/8"], &[]),
            tags: BTreeSet::from(["rfc1918".to_string()]),
            names: BTreeSet::from(["Private-Use".to_string(), "Also".to_string()]),
        };
        let fetched = Grouped::from([
            ("rfc1918".to_string(), rfc1918),
            (
                "ula".to_string(),
                Parsed::from_ranges(ranges(&[], &["fc00::/7"])),
            ),
        ]);
        let p = build(ProviderKind::Special, fetched, DAY1.parse().unwrap()).unwrap();
        assert_eq!(p.ranges, ranges(&["10.0.0.0/8"], &["fc00::/7"]));
        assert_eq!(p.groups.len(), 2);
        // Tags from the data plus Special's curated ones.
        assert_eq!(tag_names(&p.groups["rfc1918"].tags), ["private", "rfc1918"]);
        assert_eq!(
            p.groups["rfc1918"].comment.as_deref(),
            Some("Also; Private-Use")
        );
        assert_eq!(p.groups["ula"].comment, None);
    }

    #[test]
    fn aggregating_provider_merges_prefixes_in_groups_and_union() {
        let country = |v4: &[&str]| Parsed::from_ranges(ranges(v4, &[]));
        let fetched = Grouped::from([
            ("se".to_string(), country(&["10.0.0.0/25", "10.0.0.128/25"])),
            ("no".to_string(), country(&["10.0.1.0/24"])),
        ]);
        let p = build(
            ProviderKind::CloudflareEgress,
            fetched,
            DAY1.parse().unwrap(),
        )
        .unwrap();
        assert_eq!(p.groups["se"].ranges, ranges(&["10.0.0.0/24"], &[]));
        assert_eq!(p.ranges, ranges(&["10.0.0.0/23"], &[]));
    }

    #[test]
    fn non_aggregating_provider_keeps_upstream_prefixes() {
        let p = cloudflare(ranges(&["10.0.0.0/25", "10.0.0.128/25"], &[]), DAY1);
        assert_eq!(p.ranges.v4.len(), 2);
    }

    #[test]
    fn size_jump_flags_large_shrink_and_growth_only() {
        let n = |count: u32| {
            let v4: Vec<String> = (0..count).map(|i| format!("10.0.{i}.0/24")).collect();
            cloudflare(
                ranges(&v4.iter().map(String::as_str).collect::<Vec<_>>(), &[]),
                DAY1,
            )
        };
        assert_eq!(size_jump(None, &n(10)), None);
        assert_eq!(
            size_jump(Some(&n(10)), &n(5)),
            None,
            "exactly halved is allowed"
        );
        assert_eq!(size_jump(Some(&n(10)), &n(4)), Some((10, 4)));
        assert_eq!(
            size_jump(Some(&n(10)), &n(50)),
            None,
            "exactly 5x is allowed"
        );
        assert_eq!(size_jump(Some(&n(10)), &n(51)), Some((10, 51)));
        assert_eq!(size_jump(Some(&n(10)), &n(12)), None);
    }

    #[test]
    fn removed_groups_are_reported() {
        let one = |g: &str| {
            build(
                ProviderKind::Special,
                Grouped::from([(
                    g.to_string(),
                    Parsed::from_ranges(ranges(&["10.0.0.0/8"], &[])),
                )]),
                DAY1.parse().unwrap(),
            )
            .unwrap()
        };
        assert_eq!(removed_groups(None, &one("a")), Vec::<String>::new());
        assert_eq!(
            removed_groups(Some(&one("a")), &one("a")),
            Vec::<String>::new()
        );
        assert_eq!(removed_groups(Some(&one("a")), &one("b")), ["a"]);
    }

    #[test]
    fn comment_is_omitted_from_json_when_absent() {
        let p = cloudflare(ranges(&["10.0.0.0/8"], &[]), DAY1);
        let mut with_group = p.clone();
        with_group.groups.insert("g".into(), Group::default());
        assert!(!to_json(&with_group).contains("comment"));
    }

    #[test]
    fn provider_tags_are_set() {
        let p = cloudflare(ranges(&["10.0.0.0/8"], &[]), DAY1);
        assert_eq!(
            p.tags.iter().map(|t| t.as_ref()).collect::<Vec<&str>>(),
            ["cdn", "proxy"]
        );
    }

    #[test]
    fn tag_change_is_a_change() {
        let old = cloudflare(ranges(&["10.0.0.0/8"], &[]), DAY1);
        let new = Provider {
            tags: BTreeSet::new(),
            ..old.clone()
        };
        assert_eq!(
            compare(Some(&old), &new),
            Status::Changed {
                added: Ranges::default(),
                removed: Ranges::default()
            }
        );
    }

    const DAY1: &str = "2026-12-14T00:00:00Z";
    const DAY2: &str = "2026-12-15T00:00:00Z";

    #[test]
    fn build_sorts_and_dedupes() {
        let p = cloudflare(
            ranges(&["10.0.0.0/8", "1.0.0.0/8", "10.0.0.0/8"], &[]),
            DAY1,
        );
        assert_eq!(p.ranges, ranges(&["1.0.0.0/8", "10.0.0.0/8"], &[]));
    }

    #[test]
    fn nothing_stored_is_new() {
        let p = cloudflare(ranges(&["10.0.0.0/8"], &[]), DAY1);
        assert_eq!(compare(None, &p), Status::New);
    }

    #[test]
    fn same_data_later_is_unchanged() {
        let old = cloudflare(ranges(&["10.0.0.0/8", "1.0.0.0/8"], &[]), DAY1);
        // Same prefixes, different upstream order, fetched a day later.
        let new = cloudflare(ranges(&["1.0.0.0/8", "10.0.0.0/8"], &[]), DAY2);
        assert_eq!(compare(Some(&old), &new), Status::Unchanged);
    }

    #[test]
    fn reports_added_and_removed() {
        let old = cloudflare(ranges(&["1.0.0.0/8", "10.0.0.0/8"], &[]), DAY1);
        let new = cloudflare(ranges(&["10.0.0.0/8"], &["2400:cb00::/32"]), DAY2);
        assert_eq!(
            compare(Some(&old), &new),
            Status::Changed {
                added: ranges(&[], &["2400:cb00::/32"]),
                removed: ranges(&["1.0.0.0/8"], &[]),
            }
        );
    }

    #[test]
    fn json_round_trips_byte_for_byte() {
        let p = cloudflare(ranges(&["10.0.0.0/8"], &["2400:cb00::/32"]), DAY1);
        let json = to_json(&p);
        let back: Provider = serde_json::from_str(&json).unwrap();
        assert_eq!(to_json(&back), json);
    }

    #[test]
    fn write_then_load_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let p = cloudflare(ranges(&["10.0.0.0/8"], &[]), DAY1);

        assert_eq!(load(dir.path(), ProviderKind::Cloudflare).unwrap(), None);
        let path = write(dir.path(), &p).unwrap();
        assert_eq!(path, dir.path().join("cloudflare.json"));
        assert_eq!(load(dir.path(), ProviderKind::Cloudflare).unwrap(), Some(p));
        assert!(!dir.path().join("cloudflare.json.tmp").exists());
    }

    #[test]
    fn corrupt_stored_file_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("cloudflare.json"), "<html>oops</html>").unwrap();
        assert!(matches!(
            load(dir.path(), ProviderKind::Cloudflare),
            Err(SnapshotError::BadStored { .. })
        ));
    }
}
