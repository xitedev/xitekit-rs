//! Client rule hints (D84): the vocabulary of a form's `rulesClient` and a field's `rules`.
//!
//! Client rules ship to the browser, so a rule that reveals data is refused when serialized:
//! value allowlists (`in:`, `not_in:`), patterns (`regex:`, `not_regex:`, also a ReDoS and
//! dialect risk) and existence checks (`unique`, `exists`, an enumeration oracle). A
//! vocabulary rule with a malformed parameter is refused too. Other names pass through: a
//! renderer ignores a rule it does not know. Send only rules the server's own validation
//! enforces for that input, never stricter.

/// Rule names that reveal data and never go to the browser (D84).
pub const REVEALING_RULES: &[&str] = &["in", "not_in", "regex", "not_regex", "unique", "exists"];

/// Why `rule` may not be sent as a client rule hint (D84), if it may not.
///
/// ```
/// use xitekit_core::client_rule_problem;
///
/// assert!(client_rule_problem("between:2,120").is_none());
/// assert!(client_rule_problem("max:1.5").is_none());
/// assert!(client_rule_problem("max:1.50").is_some());
/// assert!(client_rule_problem("unique:users,email").is_some());
/// assert!(client_rule_problem("regex:/^a/").is_some());
/// assert!(client_rule_problem("between:5,2").is_some());
/// assert!(client_rule_problem("max:ten").is_some());
/// ```
#[must_use]
pub fn client_rule_problem(rule: &str) -> Option<String> {
    let (name, parameter) = rule
        .split_once(':')
        .map_or((rule, None), |(n, p)| (n, Some(p)));
    if REVEALING_RULES.contains(&name) {
        return Some(format!(
            "client rule `{name}` reveals data and is never sent (D84)"
        ));
    }
    let bound = |text: &str| -> Option<rust_decimal::Decimal> {
        let unsigned = text.strip_prefix('-').unwrap_or(text);
        let integer = !unsigned.is_empty()
            && unsigned.bytes().all(|b| b.is_ascii_digit())
            && (unsigned == "0" || !unsigned.starts_with('0'))
            && text != "-0";
        if integer {
            text.parse::<i64>()
                .ok()
                .filter(|n| n.unsigned_abs() < (1 << 53))
                .map(rust_decimal::Decimal::from)
        } else {
            crate::number::parse_canonical_decimal(text).ok()
        }
    };
    let malformed = match (name, parameter) {
        ("required" | "email" | "url" | "integer" | "numeric", None) => false,
        ("required" | "email" | "url" | "integer" | "numeric", Some(_)) => true,
        ("min" | "max", Some(parameter)) => bound(parameter).is_none(),
        ("min" | "max" | "between", None) => true,
        ("between", Some(parameter)) => match parameter.split_once(',') {
            Some((low, high)) => match (bound(low), bound(high)) {
                (Some(low), Some(high)) => low > high,
                _ => true,
            },
            None => true,
        },
        _ => false,
    };
    malformed.then(|| format!("client rule `{rule}` has a malformed parameter (D84)"))
}

/// `serialize_with` for a field's `rules`.
#[allow(clippy::ref_option)]
pub(crate) fn checked_rules<S: serde::Serializer>(
    rules: &Option<Vec<String>>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    use serde::Serialize as _;

    if let Some(problem) = rules
        .iter()
        .flatten()
        .find_map(|rule| client_rule_problem(rule))
    {
        return Err(serde::ser::Error::custom(problem));
    }
    rules.serialize(serializer)
}
