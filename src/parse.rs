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
    /// IANA IPv4/IPv6 Special-Purpose Address Registry CSV.
    IanaSpecialCsv,
    /// IANA IPv4/IPv6 Address Space Registry CSV; multicast only.
    IanaAddressSpaceCsv,
    /// RFC 8805 geofeed CSV, grouped by country (see `crate::geofeed`).
    Geofeed,
}

impl Format {
    pub fn parse(self, body: &str) -> Result<Grouped, ParseError> {
        match self {
            Format::Lines => Ok(Grouped::from([(
                String::new(),
                Parsed::from_ranges(lines(body)?),
            )])),
            Format::IanaSpecialCsv => crate::iana::parse(body),
            Format::IanaAddressSpaceCsv => crate::iana::parse_address_space(body),
            Format::Geofeed => crate::geofeed::parse(body),
        }
    }
}

#[derive(Debug, PartialEq, thiserror::Error)]
pub enum ParseError {
    #[error("line {line}: not a CIDR prefix: {text:?}")]
    BadPrefix { line: usize, text: String },
    #[error("line {line}: {net} has host bits set (did you mean {}?)", net.trunc())]
    NotCanonical { line: usize, net: IpNet },
    #[error("line {line}: bad CSV: {message}")]
    Csv { line: usize, message: String },
    #[error("CSV has no {0:?} column")]
    MissingColumn(&'static str),
    #[error("line {line}: {code:?} is not an ISO 3166-1 alpha-2 country code")]
    BadCountry { line: usize, code: String },
    #[error("line {line}: {net} is listed more than once")]
    DuplicatePrefix { line: usize, net: IpNet },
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
    fn lines_format_is_one_ungrouped_group() {
        let g = Format::Lines.parse("10.0.0.0/8\n").unwrap();
        assert_eq!(g.keys().collect::<Vec<_>>(), [""]);
    }
}
