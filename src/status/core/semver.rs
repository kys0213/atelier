use std::cmp::Ordering;
use std::str::FromStr;

/// A SemVer 2.0 version. Build metadata is validated and then dropped, so two
/// versions that differ only in it are equal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    release: [Number; 3],
    prerelease: Vec<Identifier>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidVersion;

/// Decimal digits without a leading zero, kept as text so no size overflows.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Number(String);

/// Variant order is the precedence: numeric identifiers sort below the rest.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Identifier {
    Numeric(Number),
    Alphanumeric(String),
}

impl Ord for Number {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.0.len(), &self.0).cmp(&(other.0.len(), &other.0))
    }
}

impl PartialOrd for Number {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        self.release.cmp(&other.release).then_with(|| {
            match (self.prerelease.is_empty(), other.prerelease.is_empty()) {
                (true, true) => Ordering::Equal,
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                (false, false) => self.prerelease.cmp(&other.prerelease),
            }
        })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl FromStr for Version {
    type Err = InvalidVersion;

    fn from_str(text: &str) -> Result<Self, InvalidVersion> {
        let (text, build) = split_suffix(text, '+');
        let (release, prerelease) = split_suffix(text, '-');
        if let Some(build) = build {
            if !build.split('.').all(is_identifier) {
                return Err(InvalidVersion);
            }
        }
        let release: Vec<Number> = release
            .split('.')
            .map(str::parse)
            .collect::<Result<_, _>>()?;
        let prerelease = match prerelease {
            Some(text) => text.split('.').map(str::parse).collect::<Result<_, _>>()?,
            None => Vec::new(),
        };
        Ok(Self {
            release: release.try_into().map_err(|_| InvalidVersion)?,
            prerelease,
        })
    }
}

impl FromStr for Number {
    type Err = InvalidVersion;

    fn from_str(text: &str) -> Result<Self, InvalidVersion> {
        let has_leading_zero = text.len() > 1 && text.starts_with('0');
        if text.is_empty() || !is_digits(text) || has_leading_zero {
            return Err(InvalidVersion);
        }
        Ok(Self(text.to_string()))
    }
}

impl FromStr for Identifier {
    type Err = InvalidVersion;

    fn from_str(text: &str) -> Result<Self, InvalidVersion> {
        if !is_identifier(text) {
            return Err(InvalidVersion);
        }
        if is_digits(text) {
            return text.parse().map(Identifier::Numeric);
        }
        Ok(Identifier::Alphanumeric(text.to_string()))
    }
}

fn split_suffix(text: &str, separator: char) -> (&str, Option<&str>) {
    match text.split_once(separator) {
        Some((head, tail)) => (head, Some(tail)),
        None => (text, None),
    }
}

fn is_digits(text: &str) -> bool {
    text.bytes().all(|b| b.is_ascii_digit())
}

fn is_identifier(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}
