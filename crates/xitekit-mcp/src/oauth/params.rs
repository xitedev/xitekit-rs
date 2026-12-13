//! OAuth parameters from a query string or a form body: every parameter at most once, and an
//! empty value counts as absent (RFC 6749 §3.1).

use url::form_urlencoded;

use super::error::OAuthError;

/// The most bytes a query string or form body may carry.
pub const MAX_PARAMS_BYTES: usize = 8 * 1024;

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
        Ok(Self(
            form_urlencoded::parse(raw.as_bytes())
                .map(|(name, value)| (name.into_owned(), value.into_owned()))
                .collect(),
        ))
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
    }
}
