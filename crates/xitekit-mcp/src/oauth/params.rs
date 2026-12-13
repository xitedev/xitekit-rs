//! OAuth parameters from a query string or a form body: every parameter at most once, and an
//! empty value counts as absent (RFC 6749 §3.1).

use super::error::OAuthError;

/// The most bytes a query string or form body may carry.
pub const MAX_PARAMS_BYTES: usize = 8 * 1024;

/// Decodes one `application/x-www-form-urlencoded` component strictly: `+` is a space, every
/// `%` starts two hex digits, the result is UTF-8 without NUL.
#[must_use]
pub fn decode(component: &str) -> Option<String> {
    let bytes = component.as_bytes();
    let well_formed = bytes.iter().enumerate().all(|(at, byte)| {
        *byte != b'%'
            || (bytes.get(at + 1).is_some_and(u8::is_ascii_hexdigit)
                && bytes.get(at + 2).is_some_and(u8::is_ascii_hexdigit))
    });
    if !well_formed {
        return None;
    }
    let spaced = component.replace('+', " ");
    let decoded = percent_encoding::percent_decode_str(&spaced)
        .decode_utf8()
        .ok()?
        .into_owned();
    (!decoded.contains('\0')).then_some(decoded)
}

/// Parsed parameters.
#[derive(Debug, Clone, Default)]
pub struct Params(Vec<(String, String)>);

impl Params {
    /// Parses `application/x-www-form-urlencoded` text (a query string without `?`, or a
    /// form body).
    ///
    /// # Errors
    ///
    /// `invalid_request` when the text is longer than [`MAX_PARAMS_BYTES`].
    pub fn parse(raw: &str) -> Result<Self, OAuthError> {
        if raw.len() > MAX_PARAMS_BYTES {
            return Err(OAuthError::invalid_request("request too large"));
        }
        raw.split('&')
            .filter(|pair| !pair.is_empty())
            .map(|pair| {
                let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
                match (decode(name), decode(value)) {
                    (Some(name), Some(value)) => Ok((name, value)),
                    _ => Err(OAuthError::invalid_request("malformed parameter")),
                }
            })
            .collect::<Result<_, _>>()
            .map(Self)
    }

    /// The value of `name`, `None` when absent or empty.
    ///
    /// # Errors
    ///
    /// `invalid_request` when `name` appears more than once (RFC 6749 §3.1), even with an
    /// empty value.
    pub fn one(&self, name: &str) -> Result<Option<&str>, OAuthError> {
        let mut values = self.0.iter().filter(|(key, _)| key == name);
        let first = values.next();
        if values.next().is_some() {
            return Err(OAuthError::invalid_request("a parameter is repeated"));
        }
        Ok(first
            .map(|(_, value)| value.as_str())
            .filter(|value| !value.is_empty()))
    }

    /// Whether `name` is present at all (even empty).
    #[must_use]
    pub fn has(&self, name: &str) -> bool {
        self.0.iter().any(|(key, _)| key == name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_value_per_name() {
        let params = Params::parse("a=1&b=&c=x%20y&d=1&d=2").unwrap();
        assert_eq!(params.one("a").unwrap(), Some("1"));
        assert_eq!(params.one("b").unwrap(), None);
        assert!(params.has("b"));
        assert_eq!(params.one("c").unwrap(), Some("x y"));
        assert!(params.one("d").is_err());
        assert_eq!(params.one("e").unwrap(), None);
        assert!(Params::parse("a=1&a=").unwrap().one("a").is_err());
        assert!(Params::parse(&"a".repeat(MAX_PARAMS_BYTES + 1)).is_err());
        assert!(Params::parse("state=%FF").is_err());
        assert!(Params::parse("state=%ZZ").is_err());
        assert!(Params::parse("state=%00").is_err());
        assert_eq!(
            Params::parse("a=x+y%2B").unwrap().one("a").unwrap(),
            Some("x y+")
        );
    }
}
