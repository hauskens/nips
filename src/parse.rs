use std::collections::{BTreeMap, BTreeSet};

use ipnet::IpNet;

use crate::model::Ranges;

/// One parsed group: its prefixes, tags found in the data, and descriptive
/// names (which become the group's `comment`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Parsed {
    pub ranges: Ranges,
    pub tags: BTreeSet<String>,
    pub names: BTreeSet<String>,
}

impl Parsed {
    pub fn from_ranges(ranges: Ranges) -> Self {
        Parsed {
            ranges,
            ..Parsed::default()
        }
    }

    pub fn merge(&mut self, other: Parsed) {
        self.ranges.v4.extend(other.ranges.v4);
        self.ranges.v6.extend(other.ranges.v6);
        self.tags.extend(other.tags);
        self.names.extend(other.names);
    }
}

/// Parsed groups by name; `""` holds ranges that belong to no group.
pub type Grouped = BTreeMap<String, Parsed>;

/// Merge `more` into `all`, group by group.
pub fn merge_into(all: &mut Grouped, more: Grouped) {
    for (name, parsed) in more {
        all.entry(name).or_default().merge(parsed);
    }
}

/// The upstream body formats nips understands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// One CIDR per line, no groups (Cloudflare).
    Lines,
    /// `[group] optional comment` headers, then CIDRs (built-in data).
    Sections,
    /// IANA IPv4/IPv6 Special-Purpose Address Registry CSV.
    IanaSpecialCsv,
}

impl Format {
    pub fn parse(self, body: &str) -> Result<Grouped, ParseError> {
        match self {
            Format::Lines => Ok(Grouped::from([(
                String::new(),
                Parsed::from_ranges(lines(body)?),
            )])),
            Format::Sections => sections(body),
            Format::IanaSpecialCsv => crate::iana::parse(body),
        }
    }
}

#[derive(Debug, PartialEq, thiserror::Error)]
pub enum ParseError {
    #[error("line {line}: not a CIDR prefix: {text:?}")]
    BadPrefix { line: usize, text: String },
    #[error("line {line}: {net} has host bits set (did you mean {}?)", net.trunc())]
    NotCanonical { line: usize, net: IpNet },
    #[error("line {line}: group [{group}] appears twice")]
    DuplicateGroup { line: usize, group: String },
    #[error("group [{0}] has no prefixes")]
    EmptyGroup(String),
    #[error("line {line}: bad CSV: {message}")]
    Csv { line: usize, message: String },
    #[error("CSV has no {0:?} column")]
    MissingColumn(&'static str),
    #[error("no prefixes found")]
    Empty,
}

/// Lines of `body` with their 1-based number, trimmed, without blanks and `#` comments.
fn content_lines(body: &str) -> impl Iterator<Item = (usize, &str)> {
    body.lines()
        .enumerate()
        .map(|(i, raw)| (i + 1, raw.trim()))
        .filter(|(_, text)| !text.is_empty() && !text.starts_with('#'))
}

/// Parse one canonical CIDR into `ranges`.
pub(crate) fn push_prefix(ranges: &mut Ranges, line: usize, text: &str) -> Result<(), ParseError> {
    let net: IpNet = text.parse().map_err(|_| ParseError::BadPrefix {
        line,
        text: text.to_string(),
    })?;
    if net != net.trunc() {
        return Err(ParseError::NotCanonical { line, net });
    }
    match net {
        IpNet::V4(n) => ranges.v4.push(n),
        IpNet::V6(n) => ranges.v6.push(n),
    }
    Ok(())
}

pub(crate) fn is_empty(ranges: &Ranges) -> bool {
    ranges.v4.is_empty() && ranges.v6.is_empty()
}

/// One CIDR per line, v4 and v6 mixed freely; blank lines and `#` comments are ignored.
pub fn lines(body: &str) -> Result<Ranges, ParseError> {
    let mut ranges = Ranges::default();
    for (line, text) in content_lines(body) {
        push_prefix(&mut ranges, line, text)?;
    }
    if is_empty(&ranges) {
        return Err(ParseError::Empty);
    }
    Ok(ranges)
}

/// Like `lines`, but a `[name] optional comment` line starts a group; every
/// prefix must be in one, and every group must have at least one prefix.
pub fn sections(body: &str) -> Result<Grouped, ParseError> {
    let mut groups = Grouped::new();
    let mut current: Option<String> = None;
    for (line, text) in content_lines(body) {
        if let Some((name, comment)) = text.strip_prefix('[').and_then(|t| t.split_once(']')) {
            let name = name.trim().to_string();
            let mut parsed = Parsed::default();
            if !comment.trim().is_empty() {
                parsed.names.insert(comment.trim().to_string());
            }
            if groups.insert(name.clone(), parsed).is_some() {
                return Err(ParseError::DuplicateGroup { line, group: name });
            }
            current = Some(name);
            continue;
        }
        let Some(group) = current.as_ref().and_then(|g| groups.get_mut(g)) else {
            return Err(ParseError::BadPrefix {
                line,
                text: format!("{text} (outside any [group])"),
            });
        };
        push_prefix(&mut group.ranges, line, text)?;
    }
    if groups.is_empty() {
        return Err(ParseError::Empty);
    }
    if let Some((name, _)) = groups.iter().find(|(_, p)| is_empty(&p.ranges)) {
        return Err(ParseError::EmptyGroup(name.clone()));
    }
    Ok(groups)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_families_and_skips_comments() {
        let r = lines("# comment\n\n10.0.0.0/8\n2400:cb00::/32\n").unwrap();
        assert_eq!(r.v4.len(), 1);
        assert_eq!(r.v6.len(), 1);
    }

    #[test]
    fn rejects_host_bits() {
        assert!(matches!(
            lines("10.0.0.1/8"),
            Err(ParseError::NotCanonical { line: 1, .. })
        ));
    }

    #[test]
    fn rejects_html() {
        assert!(matches!(
            lines("<html>502 Bad Gateway</html>"),
            Err(ParseError::BadPrefix { line: 1, .. })
        ));
    }

    #[test]
    fn rejects_empty() {
        assert_eq!(lines("# only a comment\n"), Err(ParseError::Empty));
    }

    #[test]
    fn sections_groups_prefixes() {
        let g =
            sections("# c\n[a] First one\n10.0.0.0/8\n::1/128\n\n[b]\n192.168.0.0/16\n").unwrap();
        assert_eq!(g.keys().collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(g["a"].ranges.v4.len(), 1);
        assert_eq!(g["a"].ranges.v6.len(), 1);
        assert_eq!(g["a"].names, BTreeSet::from(["First one".to_string()]));
        assert!(g["b"].names.is_empty());
        assert_eq!(g["b"].ranges.v4.len(), 1);
    }

    #[test]
    fn sections_rejects_prefix_outside_group() {
        assert!(matches!(
            sections("10.0.0.0/8\n[a]\n"),
            Err(ParseError::BadPrefix { line: 1, .. })
        ));
    }

    #[test]
    fn sections_rejects_empty_and_duplicate_groups() {
        assert_eq!(
            sections("[a]\n10.0.0.0/8\n[b]\n"),
            Err(ParseError::EmptyGroup("b".into()))
        );
        assert!(matches!(
            sections("[a]\n10.0.0.0/8\n[a]\n10.0.0.0/8\n"),
            Err(ParseError::DuplicateGroup { line: 3, .. })
        ));
        assert_eq!(sections(""), Err(ParseError::Empty));
    }

    #[test]
    fn lines_format_is_one_ungrouped_group() {
        let g = Format::Lines.parse("10.0.0.0/8\n").unwrap();
        assert_eq!(g.keys().collect::<Vec<_>>(), [""]);
    }
}
