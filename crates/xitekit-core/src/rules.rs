//! Client rule hints (D84): the vocabulary of a form's `rulesClient` and a field's `rules`.
//!
//! Client rules ship to the browser, so a rule that reveals data is refused when serialized:
//! value allowlists (`in:`, `not_in:`), patterns (`regex:`, `not_regex:`, also a ReDoS and
//! dialect risk) and existence checks (`unique`, `exists`, an enumeration oracle), whatever
//! their case or surrounding space. A vocabulary rule with a malformed parameter is refused
//! too. Every other rule (`same:`, `required_if:`, `starts_with:`, ...) is left out when sent:
//! only the D84 vocabulary goes to the browser. Send only rules the server's own validation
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
/// assert!(client_rule_problem(" IN:a,b").is_some());
/// ```
#[must_use]
pub fn client_rule_problem(rule: &str) -> Option<String> {
    let (name, parameter) = rule
        .split_once(':')
        .map_or((rule, None), |(n, p)| (n, Some(p)));
    if REVEALING_RULES.contains(&name.trim().to_ascii_lowercase().as_str()) {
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

/// Whether `rule` is a D84 vocabulary rule (`required`, `min`, `max`, `between`, `email`,
/// `url`, `integer`, `numeric`) with a well-formed parameter: the only rules sent.
///
/// ```
/// use xitekit_core::is_client_rule;
///
/// assert!(is_client_rule("max:120"));
/// assert!(!is_client_rule("same:password"));
/// assert!(!is_client_rule("Required"));
/// ```
#[must_use]
pub fn is_client_rule(rule: &str) -> bool {
    let name = rule.split_once(':').map_or(rule, |(name, _)| name);
    matches!(
        name,
        "required" | "min" | "max" | "between" | "email" | "url" | "integer" | "numeric"
    ) && client_rule_problem(rule).is_none()
}

/// `skip_serializing_if` for a field's `rules`: nothing would be sent and nothing must fail.
#[allow(clippy::ref_option)]
pub(crate) fn sends_no_rule(rules: &Option<Vec<String>>) -> bool {
    // An empty list stays as written; a list whose every rule is left out is omitted.
    rules.as_ref().is_none_or(|rules| {
        !rules.is_empty()
            && rules
                .iter()
                .all(|rule| !is_client_rule(rule) && client_rule_problem(rule).is_none())
    })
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
    rules
        .as_ref()
        .map(|rules| {
            rules
                .iter()
                .filter(|rule| is_client_rule(rule))
                .collect::<Vec<_>>()
        })
        .serialize(serializer)
}
