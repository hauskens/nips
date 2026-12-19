use ipnet::IpNet;

use crate::model::Ranges;

#[derive(Debug, PartialEq, thiserror::Error)]
pub enum ParseError {
    #[error("line {line}: not a CIDR prefix: {text:?}")]
    BadPrefix { line: usize, text: String },
    #[error("line {line}: {net} has host bits set (did you mean {}?)", net.trunc())]
    NotCanonical { line: usize, net: IpNet },
    #[error("no prefixes found")]
    Empty,
}

/// One CIDR per line, v4 and v6 mixed freely; blank lines and `#` comments are ignored.
pub fn lines(body: &str) -> Result<Ranges, ParseError> {
    let mut ranges = Ranges::default();
    for (i, raw) in body.lines().enumerate() {
        let line = i + 1;
        let text = raw.trim();
        if text.is_empty() || text.starts_with('#') {
            continue;
        }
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
    }
    if ranges.v4.is_empty() && ranges.v6.is_empty() {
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
}
