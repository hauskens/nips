//! The IANA IPv4/IPv6 Special-Purpose Address Registries, as CSV:
//! <https://www.iana.org/assignments/iana-ipv4-special-registry/iana-ipv4-special-registry-1.csv>
//!
//! Each active row becomes part of a group named after its `Name`: a stable
//! alias for the well-known ones (`rfc1918`, `loopback`, …), so consumers'
//! references survive IANA renames, or else the slugified name. The group's
//! tags are the RFCs the row cites (`rfc1918`) and its comment is the IANA
//! name. Two derived groups collect rows by flag: `non-global` (Globally
//! Reachable = False) and `reserved-by-protocol`.

use std::collections::BTreeSet;

use crate::parse::{Grouped, ParseError, Parsed, is_empty, merge_into, push_prefix};

pub const NON_GLOBAL: &str = "non-global";
pub const RESERVED_BY_PROTOCOL: &str = "reserved-by-protocol";

/// Stable group name for an IANA `Name`.
fn group_for(name: &str) -> String {
    match name {
        "Private-Use" => "rfc1918".into(),
        "Unique-Local" => "ula".into(),
        "Shared Address Space" => "cgnat".into(),
        "Loopback" | "Loopback Address" => "loopback".into(),
        "Link Local" | "Link-Local Unicast" => "link-local".into(),
        n if n.starts_with("Documentation") => "documentation".into(),
        n => slug(n),
    }
}

/// `"IPv4-IPv6 Translat."` → `"ipv4-ipv6-translat"`.
fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_string()
}

/// Remove footnote markers like `[1]` (digits only; `[RFC 1918]` stays).
fn strip_footnotes(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(start) = rest.find('[') {
        let after = &rest[start + 1..];
        match after.find(']') {
            Some(end) if end > 0 && after[..end].bytes().all(|b| b.is_ascii_digit()) => {
                out.push_str(&rest[..start]);
                rest = &after[end + 1..];
            }
            _ => {
                out.push_str(&rest[..=start]);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out.trim().to_string()
}

/// `"[RFC 8880]; [RFC 7050, Section 2.2]"` → `{rfc7050, rfc8880}`. Errata and
/// drafts (`[RFC Errata 1752]`, `[RFC-ietf-…]`) are not RFC numbers and are skipped.
fn rfc_tags(cell: &str) -> BTreeSet<String> {
    cell.split("RFC ")
        .skip(1)
        .filter_map(|after| {
            let digits: String = after.chars().take_while(char::is_ascii_digit).collect();
            (!digits.is_empty()).then(|| format!("rfc{digits}"))
        })
        .collect()
}

/// `True` / `False` (with footnotes); `N/A` or empty is unknown.
fn flag(cell: &str) -> Option<bool> {
    match strip_footnotes(cell).as_str() {
        "True" => Some(true),
        "False" => Some(false),
        _ => None,
    }
}

pub fn parse(body: &str) -> Result<Grouped, ParseError> {
    let csv_err = |line: usize| {
        move |e: csv::Error| ParseError::Csv {
            line,
            message: e.to_string(),
        }
    };
    let mut reader = csv::Reader::from_reader(body.as_bytes());
    let headers = reader.headers().map_err(csv_err(1))?.clone();
    let column = |name: &'static str| {
        headers
            .iter()
            .position(|h| h.trim() == name)
            .ok_or(ParseError::MissingColumn(name))
    };
    let block = column("Address Block")?;
    let name_col = column("Name")?;
    let rfc = column("RFC")?;
    let terminated = column("Termination Date")?;
    let global = column("Globally Reachable")?;
    let reserved = column("Reserved-by-Protocol")?;

    let mut groups = Grouped::new();
    let mut non_global = Parsed::default();
    let mut by_protocol = Parsed::default();

    for record in reader.records() {
        let line = 1 + groups.len(); // fallback; replaced below when known
        let record = record.map_err(csv_err(line))?;
        let line = record.position().map_or(line, |p| p.line() as usize);
        let cell = |i: usize| record.get(i).unwrap_or("");

        let ended = strip_footnotes(cell(terminated));
        if !ended.is_empty() && ended != "N/A" {
            continue; // retired block
        }

        let name = strip_footnotes(cell(name_col))
            .trim_matches('"')
            .trim()
            .to_string();
        if name.is_empty() {
            return Err(ParseError::Csv {
                line,
                message: "row has no Name".into(),
            });
        }

        let mut row = Parsed::default();
        for prefix in strip_footnotes(cell(block)).split(',') {
            let prefix = prefix.trim();
            if !prefix.is_empty() {
                push_prefix(&mut row.ranges, line, prefix)?;
            }
        }
        if is_empty(&row.ranges) {
            return Err(ParseError::BadPrefix {
                line,
                text: cell(block).to_string(),
            });
        }

        if flag(cell(global)) == Some(false) {
            non_global.ranges.v4.extend(&row.ranges.v4);
            non_global.ranges.v6.extend(&row.ranges.v6);
        }
        if flag(cell(reserved)) == Some(true) {
            by_protocol.ranges.v4.extend(&row.ranges.v4);
            by_protocol.ranges.v6.extend(&row.ranges.v6);
        }

        row.tags = rfc_tags(cell(rfc));
        row.names.insert(name.clone());
        merge_into(&mut groups, Grouped::from([(group_for(&name), row)]));
    }

    if groups.is_empty() {
        return Err(ParseError::Empty);
    }
    for (group, mut parsed, comment) in [
        (
            NON_GLOBAL,
            non_global,
            "IANA special-purpose blocks that are not globally reachable",
        ),
        (
            RESERVED_BY_PROTOCOL,
            by_protocol,
            "IANA special-purpose blocks reserved by protocol",
        ),
    ] {
        if !is_empty(&parsed.ranges) {
            parsed.tags.insert(group.to_string());
            parsed.names.insert(comment.to_string());
            merge_into(&mut groups, Grouped::from([(group.to_string(), parsed)]));
        }
    }
    Ok(groups)
}

#[cfg(test)]
mod tests {
    use super::*;

    const V4: &str = include_str!("../tests/fixtures/iana-ipv4-special-registry-1.csv");
    const V6: &str = include_str!("../tests/fixtures/iana-ipv6-special-registry-1.csv");

    fn both() -> Grouped {
        let mut g = parse(V4).unwrap();
        merge_into(&mut g, parse(V6).unwrap());
        g
    }

    fn v4(g: &Parsed) -> Vec<String> {
        g.ranges.v4.iter().map(ToString::to_string).collect()
    }
    fn v6(g: &Parsed) -> Vec<String> {
        g.ranges.v6.iter().map(ToString::to_string).collect()
    }
    fn set(items: &[&str]) -> BTreeSet<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn stable_groups_have_the_expected_prefixes() {
        let g = both();
        assert_eq!(
            v4(&g["rfc1918"]),
            ["10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16"]
        );
        assert_eq!(v6(&g["ula"]), ["fc00::/7"]);
        assert_eq!(v4(&g["cgnat"]), ["100.64.0.0/10"]);
        assert_eq!(
            (v4(&g["loopback"]), v6(&g["loopback"])),
            (vec!["127.0.0.0/8".to_string()], vec!["::1/128".to_string()])
        );
        assert_eq!(
            (v4(&g["link-local"]), v6(&g["link-local"])),
            (
                vec!["169.254.0.0/16".to_string()],
                vec!["fe80::/10".to_string()]
            )
        );
        assert_eq!(g["documentation"].ranges.v4.len(), 3);
        assert_eq!(v6(&g["documentation"]), ["2001:db8::/32", "3fff::/20"]);
    }

    #[test]
    fn tags_are_rfcs_and_comment_is_the_iana_name() {
        let g = both();
        assert_eq!(g["rfc1918"].tags, set(&["rfc1918"]));
        assert_eq!(g["rfc1918"].names, set(&["Private-Use"]));
        assert_eq!(g["loopback"].names, set(&["Loopback", "Loopback Address"]));
        // Errata and drafts are not RFC tags.
        assert_eq!(g["benchmarking"].tags, set(&["rfc2544", "rfc5180"]));
        assert_eq!(g["ipv4-dummy-address"].tags, set(&["rfc7600"]));
    }

    #[test]
    fn handles_quotes_footnotes_and_multi_prefix_cells() {
        let g = both();
        assert_eq!(g["this-network"].names, set(&["This network"]));
        assert_eq!(v4(&g["ietf-protocol-assignments"]), ["192.0.0.0/24"]);
        assert_eq!(
            v4(&g["nat64-dns64-discovery"]),
            ["192.0.0.170/32", "192.0.0.171/32"]
        );
    }

    #[test]
    fn skips_retired_blocks() {
        let g = both();
        let all: Vec<String> = g.values().flat_map(v4).collect();
        assert!(!all.contains(&"192.88.99.0/24".to_string()));
        assert!(!g.contains_key("deprecated-6to4-relay-anycast"));
    }

    #[test]
    fn derived_flag_groups() {
        let g = both();
        let ng = v4(&g[NON_GLOBAL]);
        assert!(ng.contains(&"10.0.0.0/8".to_string()));
        assert!(ng.contains(&"127.0.0.0/8".to_string())); // "False [1]"
        assert!(!ng.contains(&"192.31.196.0/24".to_string())); // AS112: globally reachable
        assert!(!v6(&g[NON_GLOBAL]).contains(&"2001::/32".to_string())); // "N/A [2]"
        assert_eq!(g[NON_GLOBAL].tags, set(&[NON_GLOBAL]));
        assert!(v4(&g[RESERVED_BY_PROTOCOL]).contains(&"255.255.255.255/32".to_string()));
    }

    #[test]
    fn helpers() {
        assert_eq!(slug("IPv4-IPv6 Translat."), "ipv4-ipv6-translat");
        assert_eq!(slug("\"This network\""), "this-network");
        assert_eq!(strip_footnotes("192.0.0.0/24 [2]"), "192.0.0.0/24");
        assert_eq!(strip_footnotes("[RFC 1918]"), "[RFC 1918]");
        assert_eq!(flag("False [1]"), Some(false));
        assert_eq!(flag("N/A [2]"), None);
        assert_eq!(flag(""), None);
    }

    #[test]
    fn rejects_wrong_csv() {
        assert_eq!(
            parse("Prefix,Name\n10.0.0.0/8,x\n"),
            Err(ParseError::MissingColumn("Address Block"))
        );
        assert!(matches!(
            parse("<html>502</html>"),
            Err(ParseError::MissingColumn(_))
        ));
        let header = "Address Block,Name,RFC,Allocation Date,Termination Date,Source,Destination,Forwardable,Globally Reachable,Reserved-by-Protocol\n";
        assert_eq!(parse(header), Err(ParseError::Empty));
        assert!(matches!(
            parse(&format!("{header}10.0.0.1/8,X,[RFC 1],2000-01,N/A,,,,,\n")),
            Err(ParseError::NotCanonical { line: 2, .. })
        ));
    }
}
