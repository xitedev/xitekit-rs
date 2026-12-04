//! JSON numbers on the wire: safe integers only.
//!
//! A JSON number must survive JavaScript's `Number` (an IEEE double) exactly, so the contract
//! sends only integers within ±(2^53 − 1) as numbers. Fractional values and larger integers are
//! decimal strings (`"12.50"`, `"9007199254740993"`), and money is `{amount, currency}` with a
//! decimal string amount.
//!
//! The types enforce it:
//!
//! - [`SafeInt`] holds an integer in range; deserializing a float or an integer out of range
//!   fails.
//! - Integer conversions into values that also accept strings ([`Key`](crate::Key),
//!   [`Scalar`](crate::Scalar), [`StatValue`](crate::StatValue)) fall back to the decimal string
//!   for integers out of range, and `rust_decimal::Decimal` becomes a decimal string. There is no
//!   conversion from `f64`.
//! - Free-form JSON slots (form `values`, `attrs`, `fill`, envelope `props`, ...) are checked
//!   when serialized: a fractional or unsafe number fails serialization with an [`UnsafeNumber`]
//!   message instead of reaching the client.

use std::fmt;

use rust_decimal::Decimal;
use serde::de::Error as _;
use serde::ser::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

/// Largest integer a JSON number may carry, `2^53 − 1`.
pub const MAX_SAFE_INTEGER: i64 = 9_007_199_254_740_991;
/// Smallest integer a JSON number may carry, `−(2^53 − 1)`.
pub const MIN_SAFE_INTEGER: i64 = -MAX_SAFE_INTEGER;

/// A number the contract does not allow on the wire: a fraction, an integer beyond
/// ±(2^53 − 1), or a decimal string that is not in its canonical form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnsafeNumber(pub String);

impl fmt::Display for UnsafeNumber {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "`{}` is not a safe JSON integer (|n| <= 2^53 - 1) or a canonical decimal string; \
             send fractions as decimal strings",
            self.0
        )
    }
}

impl std::error::Error for UnsafeNumber {}

/// An integer within ±(2^53 − 1), sent as a JSON number.
///
/// ```
/// use xitekit_core::number::{SafeInt, MAX_SAFE_INTEGER};
///
/// assert_eq!(SafeInt::try_from(42_i64).unwrap().get(), 42);
/// assert!(SafeInt::try_from(MAX_SAFE_INTEGER + 1).is_err());
/// assert!(serde_json::from_str::<SafeInt>("1.5").is_err());
/// assert!(serde_json::from_str::<SafeInt>("9007199254740992").is_err());
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct SafeInt(i64);

impl SafeInt {
    /// The integer, or `None` when it is out of range.
    #[must_use]
    pub const fn new(value: i64) -> Option<Self> {
        if value >= MIN_SAFE_INTEGER && value <= MAX_SAFE_INTEGER {
            Some(Self(value))
        } else {
            None
        }
    }

    /// The value.
    #[must_use]
    pub const fn get(self) -> i64 {
        self.0
    }
}

impl fmt::Display for SafeInt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

macro_rules! safe_from_small {
    ($($t:ty),*) => {$(
        impl From<$t> for SafeInt {
            fn from(value: $t) -> Self {
                Self(i64::from(value))
            }
        }
    )*};
}
safe_from_small!(i8, i16, i32, u8, u16, u32);

macro_rules! safe_try_from {
    ($($t:ty),*) => {$(
        impl TryFrom<$t> for SafeInt {
            type Error = UnsafeNumber;

            fn try_from(value: $t) -> Result<Self, UnsafeNumber> {
                i64::try_from(value)
                    .ok()
                    .and_then(Self::new)
                    .ok_or_else(|| UnsafeNumber(value.to_string()))
            }
        }
    )*};
}
safe_try_from!(i64, u64, i128, u128, isize, usize);

impl From<SafeInt> for i64 {
    fn from(value: SafeInt) -> Self {
        value.0
    }
}

impl Serialize for SafeInt {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_i64(self.0)
    }
}

impl<'de> Deserialize<'de> for SafeInt {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = i64::deserialize(deserializer)?;
        Self::new(value).ok_or_else(|| D::Error::custom(UnsafeNumber(value.to_string())))
    }
}

/// An integer as a [`SafeInt`], or its decimal string when it is out of range.
pub(crate) fn int_or_string<T: Copy + ToString>(value: T) -> Result<SafeInt, String>
where
    SafeInt: TryFrom<T>,
{
    SafeInt::try_from(value).map_err(|_| value.to_string())
}

/// A figure in its one wire encoding (spec D19): an integer as a JSON number, anything else as
/// a canonical decimal string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Figure {
    /// An integer within ±(2^53 − 1), sent as a JSON number.
    Int(SafeInt),
    /// A non-integral value as a canonical decimal string (`"3.75"`): at least one fraction
    /// digit, the last one non-zero, no exponent and no leading `+` or zeros.
    Decimal(String),
}

impl Serialize for Figure {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Int(int) => int.serialize(serializer),
            Self::Decimal(text) => {
                parse_canonical_decimal(text).map_err(S::Error::custom)?;
                serializer.serialize_str(text)
            }
        }
    }
}

/// `serialize_with` for a figure that must be greater than zero, such as a `step`.
pub(crate) fn positive_figure<S: Serializer>(
    value: &Option<Figure>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match value {
        Some(figure) if figure.to_decimal() <= Decimal::ZERO => Err(S::Error::custom(format!(
            "a step must be greater than zero, got {figure:?}"
        ))),
        _ => value.serialize(serializer),
    }
}

impl Figure {
    /// The decimal value.
    #[must_use]
    pub fn to_decimal(&self) -> Decimal {
        match self {
            Self::Int(int) => Decimal::from(i64::from(*int)),
            Self::Decimal(text) => text.parse().unwrap_or_default(),
        }
    }
}

macro_rules! figure_from_int {
    ($($t:ty),*) => {$(
        impl From<$t> for Figure {
            fn from(value: $t) -> Self {
                Self::Int(SafeInt::from(value))
            }
        }
    )*};
}
figure_from_int!(i8, i16, i32, u8, u16, u32);

impl From<SafeInt> for Figure {
    fn from(value: SafeInt) -> Self {
        Self::Int(value)
    }
}

impl TryFrom<Decimal> for Figure {
    type Error = UnsafeNumber;

    fn try_from(value: Decimal) -> Result<Self, UnsafeNumber> {
        figure(value)
    }
}

impl TryFrom<i64> for Figure {
    type Error = UnsafeNumber;

    fn try_from(value: i64) -> Result<Self, UnsafeNumber> {
        SafeInt::try_from(value).map(Self::Int)
    }
}

/// Reads the one encoding of [`Serialize`]: a safe integer, or a canonical decimal string. A
/// fractional JSON number is rejected (D19), although the older number-typed keys of the pinned
/// schema still allow one (spec open question 10).
impl<'de> Deserialize<'de> for Figure {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match Value::deserialize(deserializer)? {
            Value::String(text) => parse_canonical_decimal(&text)
                .map(|_| Self::Decimal(text))
                .map_err(D::Error::custom),
            Value::Number(number) => match number.as_i64() {
                Some(int) => SafeInt::try_from(int)
                    .map(Self::Int)
                    .map_err(D::Error::custom),
                None => Err(D::Error::custom(UnsafeNumber(number.to_string()))),
            },
            other => Err(D::Error::custom(format!(
                "expected a safe integer or a decimal string, got {other}"
            ))),
        }
    }
}

/// The one encoding of `value` (spec D19, `common.schema.json#/$defs/safeInteger` and
/// `$defs/decimal`): trailing zeros are dropped, an integral value becomes a JSON number and a
/// fraction a canonical decimal string. `128.00` is `128`, `3.750` is `"3.75"`, `-0.0` is `0`.
///
/// ```
/// use rust_decimal::Decimal;
/// use xitekit_core::number::{Figure, figure};
///
/// assert_eq!(figure(Decimal::new(12800, 2)).unwrap(), Figure::Int(128.into()));
/// assert_eq!(figure(Decimal::new(3750, 3)).unwrap(), Figure::Decimal("3.75".into()));
/// assert!(figure(Decimal::from(9_007_199_254_740_992_i64)).is_err());
/// ```
///
/// # Errors
///
/// An integral value outside ±(2^53 − 1): it has no wire encoding.
pub fn figure(value: Decimal) -> Result<Figure, UnsafeNumber> {
    let mut value = value.normalize();
    if value.is_zero() {
        value.set_sign_positive(true);
    }
    if value.scale() == 0 {
        let int = i64::try_from(value).map_err(|_| UnsafeNumber(value.to_string()))?;
        return SafeInt::try_from(int).map(Figure::Int);
    }
    Ok(Figure::Decimal(value.to_string()))
}

/// Parses a canonical non-integral decimal string (`common.schema.json#/$defs/decimal`).
pub(crate) fn parse_canonical_decimal(text: &str) -> Result<Decimal, UnsafeNumber> {
    let invalid = || UnsafeNumber(text.to_owned());
    let unsigned = text.strip_prefix('-').unwrap_or(text);
    let (int, frac) = unsigned.split_once('.').ok_or_else(invalid)?;
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    if text.len() > 40
        || !digits(int)
        || (int.len() > 1 && int.starts_with('0'))
        || !digits(frac)
        || frac.ends_with('0')
    {
        return Err(invalid());
    }
    Decimal::from_str_exact(text).map_err(|_| invalid())
}

/// Every number in `value` is a safe integer.
///
/// # Errors
///
/// The first number that is a fraction or out of range.
pub fn check_json(value: &Value) -> Result<(), UnsafeNumber> {
    match value {
        Value::Number(number) => match number.as_i64() {
            Some(int) if SafeInt::new(int).is_some() => Ok(()),
            _ => Err(UnsafeNumber(number.to_string())),
        },
        Value::Array(items) => items.iter().try_for_each(check_json),
        Value::Object(map) => map.values().try_for_each(check_json),
        Value::Null | Value::Bool(_) | Value::String(_) => Ok(()),
    }
}

/// `serialize_with` for free-form JSON slots: serializes through [`check_json`].
pub(crate) fn checked<T, S>(value: &T, serializer: S) -> Result<S::Ok, S::Error>
where
    T: Serialize,
    S: Serializer,
{
    let json = serde_json::to_value(value).map_err(S::Error::custom)?;
    check_json(&json).map_err(S::Error::custom)?;
    json.serialize(serializer)
}

/// `serialize_with` for counters kept as `u64`.
pub(crate) fn safe_u64<S: Serializer>(value: &u64, serializer: S) -> Result<S::Ok, S::Error> {
    SafeInt::try_from(*value)
        .map_err(S::Error::custom)?
        .serialize(serializer)
}

/// `serialize_with` for optional counters kept as `u64`.
pub(crate) fn safe_u64_opt<S: Serializer>(
    value: &Option<u64>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match value {
        Some(value) => safe_u64(value, serializer),
        None => serializer.serialize_none(),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn bounds() {
        assert!(SafeInt::new(MAX_SAFE_INTEGER).is_some());
        assert!(SafeInt::new(MIN_SAFE_INTEGER).is_some());
        assert!(SafeInt::new(MAX_SAFE_INTEGER + 1).is_none());
        assert!(SafeInt::new(MIN_SAFE_INTEGER - 1).is_none());
        assert!(SafeInt::try_from(u64::MAX).is_err());
        assert_eq!(int_or_string(i64::MAX), Err(i64::MAX.to_string()));
    }

    #[test]
    fn json_check() {
        assert!(check_json(&json!({"a": [1, -2, "1.5", null, true]})).is_ok());
        assert!(check_json(&json!({"a": [1.5]})).is_err());
        assert!(check_json(&json!(9_007_199_254_740_992_i64)).is_err());
        assert!(check_json(&json!(u64::MAX)).is_err());
        // `1.0` is a float in serde_json: integers must be written without a fraction.
        assert!(check_json(&json!(1.0)).is_err());
    }

    #[test]
    fn figures_have_one_encoding() {
        let mut negative_zero = Decimal::new(0, 2);
        negative_zero.set_sign_negative(true);
        assert_eq!(figure(negative_zero).unwrap(), Figure::Int(SafeInt(0)));
        assert_eq!(
            figure(Decimal::new(1250, 2)).unwrap(),
            Figure::Decimal("12.5".into())
        );
        assert_eq!(
            figure(Decimal::new(-5, 1)).unwrap(),
            Figure::Decimal("-0.5".into())
        );
        assert_eq!(
            figure(Decimal::new(1280, 1)).unwrap(),
            Figure::Int(SafeInt(128))
        );
        assert!(figure(Decimal::from(MAX_SAFE_INTEGER) + Decimal::ONE).is_err());
        assert_eq!(
            figure(Decimal::from(MAX_SAFE_INTEGER) + Decimal::new(5, 1)).unwrap(),
            Figure::Decimal("9007199254740991.5".into())
        );
    }

    #[test]
    fn canonical_decimal_strings() {
        for good in ["3.75", "-0.5", "0.1", "12345.678"] {
            assert!(parse_canonical_decimal(good).is_ok(), "{good}");
        }
        for bad in [
            "128", "128.0", "3.750", "1.5e3", "+1.5", "01.5", ".5", "1.", "-0", "1,5",
        ] {
            assert!(parse_canonical_decimal(bad).is_err(), "{bad}");
        }
    }
}
