//! RFC 8805 self-published IP geolocation feeds ("geofeeds"):
//! <https://www.rfc-editor.org/rfc/rfc8805>
//!
//! Each row is `prefix,country,region,city,postal`; only the first two are
//! used. A prefix goes into the group named after its ISO 3166-1 alpha-2
//! country code, lowercased (`se`), tagged `country-se` so the tag selects
//! that country across providers. The group's comment is the country's name.
//! An empty country means "do not geolocate" (RFC 8805 §2.1.1.2): such
//! prefixes stay in the provider's union but join no country group.
//!
//! Country codes are checked against ISO 3166-1 (`celes`); an unknown code,
//! a malformed prefix or a prefix listed twice rejects the whole feed.

use std::collections::HashSet;

use celes::Country;
use ipnet::IpNet;

use crate::parse::{Grouped, ParseError, Parsed, is_empty, push_prefix};

/// The tag a country group carries: `country-` and the lowercase alpha-2 code.
pub fn country_tag(alpha2: &str) -> String {
    format!("country-{}", alpha2.to_ascii_lowercase())
}

pub fn parse(body: &str) -> Result<Grouped, ParseError> {
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .comment(Some(b'#'))
        .trim(csv::Trim::All)
        .from_reader(body.as_bytes());

    let mut groups = Grouped::new();
    let mut seen = HashSet::new();

    for record in reader.records() {
        let record = record.map_err(|e| ParseError::Csv {
            line: e.position().map_or(0, |p| p.line() as usize),
            message: e.to_string(),
        })?;
        let line = record.position().map_or(0, |p| p.line() as usize);
        let prefix = record.get(0).unwrap_or("");
        if prefix.is_empty() {
            continue; // blank line
        }
        let code = record.get(1).unwrap_or("");

        let group = if code.is_empty() {
            groups.entry(String::new()).or_default()
        } else {
            let country = Country::from_alpha2(code).map_err(|_| ParseError::BadCountry {
                line,
                code: code.to_string(),
            })?;
            let name = country.alpha2.to_ascii_lowercase();
            groups.entry(name).or_insert_with(|| Parsed {
                tags: [country_tag(country.alpha2)].into(),
                names: [country.long_name.to_string()].into(),
                ..Parsed::default()
            })
        };
        push_prefix(&mut group.ranges, line, prefix)?;

        // push_prefix accepted it, so it parses.
        let net: IpNet = prefix.parse().expect("validated by push_prefix");
        if !seen.insert(net) {
            return Err(ParseError::DuplicatePrefix { line, net });
        }
    }

    if groups.values().all(|g| is_empty(&g.ranges)) {
        return Err(ParseError::Empty);
    }
    Ok(groups)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_by_country_with_tag_and_name() {
        let g = parse("# comment\n10.0.0.0/24,NO,NO-03,Oslo,\n2001:db8::/48,no,,,\n10.0.1.0/24,US,US-GA,Atlanta,\n").unwrap();
        assert_eq!(g.keys().collect::<Vec<_>>(), ["no", "us"]);
        assert_eq!(g["no"].ranges.v4.len(), 1);
        assert_eq!(g["no"].ranges.v6.len(), 1);
        assert_eq!(g["no"].tags, ["country-no".to_string()].into());
        assert_eq!(g["no"].names, ["Norway".to_string()].into());
    }

    #[test]
    fn empty_country_is_ungrouped() {
        let g = parse("10.0.0.0/24,,,,\n").unwrap();
        assert_eq!(g.keys().collect::<Vec<_>>(), [""]);
        assert!(g[""].tags.is_empty());
    }

    #[test]
    fn accepts_short_rows_and_quoted_cities() {
        let g = parse("10.0.0.0/24,FR\n10.0.1.0/24,US,US-DC,\"Washington, D.C.\",\n").unwrap();
        assert_eq!(g.keys().collect::<Vec<_>>(), ["fr", "us"]);
    }

    #[test]
    fn kosovo_is_accepted() {
        assert!(parse("10.0.0.0/24,XK,,,\n").unwrap().contains_key("xk"));
    }

    #[test]
    fn rejects_unknown_country() {
        assert_eq!(
            parse("10.0.0.0/24,SE,,,\n10.0.1.0/24,ZZ,,,\n"),
            Err(ParseError::BadCountry {
                line: 2,
                code: "ZZ".into()
            })
        );
        assert!(matches!(
            parse("10.0.0.0/24,Sweden,,,\n"),
            Err(ParseError::BadCountry { line: 1, .. })
        ));
    }

    #[test]
    fn rejects_bad_and_duplicate_prefixes() {
        assert!(matches!(
            parse("10.0.0.1/24,SE,,,\n"),
            Err(ParseError::NotCanonical { line: 1, .. })
        ));
        assert!(matches!(
            parse("<html>oops</html>\n"),
            Err(ParseError::BadPrefix { line: 1, .. })
        ));
        assert!(matches!(
            parse("10.0.0.0/24,SE,,,\n10.0.0.0/24,NO,,,\n"),
            Err(ParseError::DuplicatePrefix { line: 2, .. })
        ));
    }

    #[test]
    fn rejects_empty() {
        assert_eq!(parse("# nothing\n"), Err(ParseError::Empty));
    }

    #[test]
    fn cloudflare_fixture_parses() {
        let g = parse(include_str!(
            "../tests/fixtures/cloudflare-local-ip-ranges.csv"
        ))
        .unwrap();
        assert!(g.contains_key("us"));
        assert!(g.contains_key(""), "fixture keeps an ungeolocated row");
        for (name, p) in &g {
            if !name.is_empty() {
                assert_eq!(p.tags, [country_tag(name)].into());
            }
        }
    }
}
