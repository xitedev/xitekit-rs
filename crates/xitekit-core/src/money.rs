//! Money and phone wire values (§8.13).
//!
//! The canonical scale of an amount is the ISO 4217 minor unit of its currency (spec decision
//! S4): `"12.50"` USD, `"12.50"` HUF, `"1.500"` IQD, `"1200"` JPY. Codes whose minor unit is
//! "N.A." (XAU, XDR, XTS, XXX, ...) and codes outside ISO 4217 List One are not money.

use std::fmt;
use std::str::FromStr;

use rust_decimal::{Decimal, RoundingStrategy};
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Edition of ISO 4217 List One the minor-unit table follows. It is the edition the spec's
/// money vectors record in `data.iso4217` (`fixtures/money/*/case.json`), and the table is the
/// spec's own oracle table (`scripts/check-vectors.mjs` in xitekit-spec, MIT).
pub const ISO_4217_EDITION: &str = "2026-09-17";

/// Every ISO 4217 List One code with a numeric minor unit, sorted by code.
const ISO_4217_MINOR: &[([u8; 3], u8)] = &[
    (*b"AED", 2),
    (*b"AFN", 2),
    (*b"ALL", 2),
    (*b"AMD", 2),
    (*b"AOA", 2),
    (*b"ARS", 2),
    (*b"AUD", 2),
    (*b"AWG", 2),
    (*b"AZN", 2),
    (*b"BAM", 2),
    (*b"BBD", 2),
    (*b"BDT", 2),
    (*b"BHD", 3),
    (*b"BIF", 0),
    (*b"BMD", 2),
    (*b"BND", 2),
    (*b"BOB", 2),
    (*b"BOV", 2),
    (*b"BRL", 2),
    (*b"BSD", 2),
    (*b"BTN", 2),
    (*b"BWP", 2),
    (*b"BYN", 2),
    (*b"BZD", 2),
    (*b"CAD", 2),
    (*b"CDF", 2),
    (*b"CHE", 2),
    (*b"CHF", 2),
    (*b"CHW", 2),
    (*b"CLF", 4),
    (*b"CLP", 0),
    (*b"CNY", 2),
    (*b"COP", 2),
    (*b"COU", 2),
    (*b"CRC", 2),
    (*b"CUP", 2),
    (*b"CVE", 2),
    (*b"CZK", 2),
    (*b"DJF", 0),
    (*b"DKK", 2),
    (*b"DOP", 2),
    (*b"DZD", 2),
    (*b"EGP", 2),
    (*b"ERN", 2),
    (*b"ETB", 2),
    (*b"EUR", 2),
    (*b"FJD", 2),
    (*b"FKP", 2),
    (*b"GBP", 2),
    (*b"GEL", 2),
    (*b"GHS", 2),
    (*b"GIP", 2),
    (*b"GMD", 2),
    (*b"GNF", 0),
    (*b"GTQ", 2),
    (*b"GYD", 2),
    (*b"HKD", 2),
    (*b"HNL", 2),
    (*b"HTG", 2),
    (*b"HUF", 2),
    (*b"IDR", 2),
    (*b"ILS", 2),
    (*b"INR", 2),
    (*b"IQD", 3),
    (*b"IRR", 2),
    (*b"ISK", 0),
    (*b"JMD", 2),
    (*b"JOD", 3),
    (*b"JPY", 0),
    (*b"KES", 2),
    (*b"KGS", 2),
    (*b"KHR", 2),
    (*b"KMF", 0),
    (*b"KPW", 2),
    (*b"KRW", 0),
    (*b"KWD", 3),
    (*b"KYD", 2),
    (*b"KZT", 2),
    (*b"LAK", 2),
    (*b"LBP", 2),
    (*b"LKR", 2),
    (*b"LRD", 2),
    (*b"LSL", 2),
    (*b"LYD", 3),
    (*b"MAD", 2),
    (*b"MDL", 2),
    (*b"MGA", 2),
    (*b"MKD", 2),
    (*b"MMK", 2),
    (*b"MNT", 2),
    (*b"MOP", 2),
    (*b"MRU", 2),
    (*b"MUR", 2),
    (*b"MVR", 2),
    (*b"MWK", 2),
    (*b"MXN", 2),
    (*b"MXV", 2),
    (*b"MYR", 2),
    (*b"MZN", 2),
    (*b"NAD", 2),
    (*b"NGN", 2),
    (*b"NIO", 2),
    (*b"NOK", 2),
    (*b"NPR", 2),
    (*b"NZD", 2),
    (*b"OMR", 3),
    (*b"PAB", 2),
    (*b"PEN", 2),
    (*b"PGK", 2),
    (*b"PHP", 2),
    (*b"PKR", 2),
    (*b"PLN", 2),
    (*b"PYG", 0),
    (*b"QAR", 2),
    (*b"RON", 2),
    (*b"RSD", 2),
    (*b"RUB", 2),
    (*b"RWF", 0),
    (*b"SAR", 2),
    (*b"SBD", 2),
    (*b"SCR", 2),
    (*b"SDG", 2),
    (*b"SEK", 2),
    (*b"SGD", 2),
    (*b"SHP", 2),
    (*b"SLE", 2),
    (*b"SOS", 2),
    (*b"SRD", 2),
    (*b"SSP", 2),
    (*b"STN", 2),
    (*b"SVC", 2),
    (*b"SYP", 2),
    (*b"SZL", 2),
    (*b"THB", 2),
    (*b"TJS", 2),
    (*b"TMT", 2),
    (*b"TND", 3),
    (*b"TOP", 2),
    (*b"TRY", 2),
    (*b"TTD", 2),
    (*b"TWD", 2),
    (*b"TZS", 2),
    (*b"UAH", 2),
    (*b"UGX", 0),
    (*b"USD", 2),
    (*b"USN", 2),
    (*b"UYI", 0),
    (*b"UYU", 2),
    (*b"UYW", 4),
    (*b"UZS", 2),
    (*b"VED", 2),
    (*b"VES", 2),
    (*b"VND", 0),
    (*b"VUV", 0),
    (*b"WST", 2),
    (*b"XAD", 2),
    (*b"XAF", 0),
    (*b"XCD", 2),
    (*b"XCG", 2),
    (*b"XOF", 0),
    (*b"XPF", 0),
    (*b"YER", 2),
    (*b"ZAR", 2),
    (*b"ZMW", 2),
    (*b"ZWG", 2),
];

fn minor_unit_of(code: [u8; 3]) -> Option<u32> {
    ISO_4217_MINOR
        .binary_search_by(|(known, _)| known.cmp(&code))
        .ok()
        .map(|index| u32::from(ISO_4217_MINOR[index].1))
}

/// What is wrong with a money value; the codes are the spec's (`fixtures/money/canonicalize`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum MoneyErrorKind {
    /// `invalid_amount`: not a plain decimal amount.
    InvalidAmount,
    /// `invalid_currency`: not an ISO 4217 code with a numeric minor unit.
    InvalidCurrency,
    /// `scale_exceeds_precision`: the amount has more significant fraction digits than the
    /// scale allows, so it would have to be rounded.
    ScaleExceedsPrecision,
    /// `invalid_precision` (not a spec code): a `precision` below the currency's minor unit or
    /// above 8 (`precision` in `column.schema.json` and `field.schema.json`).
    InvalidPrecision,
}

impl MoneyErrorKind {
    /// The spec's error code.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::InvalidAmount => "invalid_amount",
            Self::InvalidCurrency => "invalid_currency",
            Self::ScaleExceedsPrecision => "scale_exceeds_precision",
            Self::InvalidPrecision => "invalid_precision",
        }
    }
}

/// An invalid money amount or currency.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidMoney {
    kind: MoneyErrorKind,
    message: String,
}

impl InvalidMoney {
    fn new(kind: MoneyErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    /// The kind of error.
    #[must_use]
    pub const fn kind(&self) -> MoneyErrorKind {
        self.kind
    }
}

impl fmt::Display for InvalidMoney {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({})", self.message, self.kind.code())
    }
}

impl std::error::Error for InvalidMoney {}

/// An ISO 4217 currency with a numeric minor unit (List One, edition [`ISO_4217_EDITION`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Currency([u8; 3]);

impl Currency {
    /// Ukrainian hryvnia.
    pub const UAH: Self = Self(*b"UAH");
    /// US dollar.
    pub const USD: Self = Self(*b"USD");
    /// Euro.
    pub const EUR: Self = Self(*b"EUR");
    /// Japanese yen.
    pub const JPY: Self = Self(*b"JPY");

    /// Parses a code such as `"UAH"`.
    ///
    /// # Errors
    ///
    /// `invalid_currency` unless `code` is an ISO 4217 List One code with a numeric minor unit:
    /// lowercase codes, unknown codes and codes whose minor unit is "N.A." (XAU, XDR, XTS,
    /// XXX, ...) are rejected.
    ///
    /// ```
    /// use xitekit_core::Currency;
    ///
    /// assert_eq!(Currency::new("HUF").unwrap().minor_unit(), 2);
    /// assert_eq!(Currency::new("IQD").unwrap().minor_unit(), 3);
    /// assert!(Currency::new("XXX").is_err());
    /// assert!(Currency::new("usd").is_err());
    /// ```
    pub fn new(code: &str) -> Result<Self, InvalidMoney> {
        let invalid = || {
            InvalidMoney::new(
                MoneyErrorKind::InvalidCurrency,
                format!("`{code}` is not an ISO 4217 currency with a minor unit"),
            )
        };
        let bytes: [u8; 3] = code.as_bytes().try_into().map_err(|_| invalid())?;
        if !bytes.iter().all(u8::is_ascii_uppercase) || minor_unit_of(bytes).is_none() {
            return Err(invalid());
        }
        Ok(Self(bytes))
    }

    /// The code.
    #[must_use]
    pub fn as_str(&self) -> &str {
        // Only codes from the table are ever stored.
        std::str::from_utf8(&self.0).unwrap_or("XXX")
    }

    /// The ISO 4217 minor unit: the canonical scale of an amount in this currency.
    #[must_use]
    pub fn minor_unit(&self) -> u32 {
        minor_unit_of(self.0).unwrap_or(0)
    }
}

impl fmt::Display for Currency {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Currency {
    type Err = InvalidMoney;

    fn from_str(code: &str) -> Result<Self, Self::Err> {
        Self::new(code)
    }
}

impl Serialize for Currency {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for Currency {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let code = String::deserialize(deserializer)?;
        Self::new(&code).map_err(D::Error::custom)
    }
}

/// `amount` at exactly `scale` fraction digits, without rounding.
fn at_scale(amount: Decimal, scale: u32) -> Result<Decimal, InvalidMoney> {
    let mut scaled = amount;
    if scaled.scale() > scale {
        let normalized = scaled.normalize();
        if normalized.scale() > scale {
            return Err(InvalidMoney::new(
                MoneyErrorKind::ScaleExceedsPrecision,
                format!("`{amount}` has more than {scale} fraction digits"),
            ));
        }
        scaled = normalized;
    }
    scaled.rescale(scale);
    if scaled.scale() != scale {
        return Err(InvalidMoney::new(
            MoneyErrorKind::InvalidAmount,
            format!("`{amount}` cannot be written with {scale} fraction digits"),
        ));
    }
    if scaled.is_zero() {
        scaled.set_sign_positive(true);
    }
    Ok(scaled)
}

/// The largest `precision` a money column or field declares (`column.schema.json`,
/// `field.schema.json`).
pub const MAX_PRECISION: u32 = 8;

/// Money `{amount, currency}`: `amount` is a decimal string in major units, never a number.
///
/// The amount is always at the canonical scale of its currency, the ISO 4217 minor unit (spec
/// decision S4), or at a larger `precision` that a column or field declares
/// ([`Money::with_precision`]). Constructors never round silently: an amount with more
/// significant fraction digits fails with `scale_exceeds_precision`; round on purpose with
/// [`Money::round`] (HALF_EVEN, the spec's rule for money arithmetic). Negative zero is written
/// as zero.
///
/// ```
/// use xitekit_core::Decimal;
/// use xitekit_core::{Currency, Money};
///
/// let price = Money::new(Decimal::new(125, 1), Currency::UAH).unwrap();
/// assert_eq!(
///     serde_json::to_string(&price).unwrap(),
///     r#"{"amount":"12.50","currency":"UAH"}"#
/// );
/// assert_eq!(Money::new(Decimal::new(12000, 1), Currency::JPY).unwrap().amount_string(), "1200");
/// assert!(Money::new(Decimal::new(12505, 3), Currency::USD).is_err());
/// assert_eq!(Money::round(Decimal::new(12505, 3), Currency::USD).unwrap().amount_string(), "12.50");
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Money {
    amount: Decimal,
    currency: Currency,
}

impl Money {
    /// Money at the canonical scale of `currency`.
    ///
    /// # Errors
    ///
    /// `scale_exceeds_precision` when the amount has more significant fraction digits than
    /// the currency's minor unit.
    pub fn new(amount: Decimal, currency: Currency) -> Result<Self, InvalidMoney> {
        Self::with_precision(amount, currency, currency.minor_unit())
    }

    /// Money with exactly `precision` fraction digits, for a column or field that declares
    /// `precision`: from the currency's minor unit up to [`MAX_PRECISION`].
    ///
    /// # Errors
    ///
    /// `scale_exceeds_precision` when the amount has more significant fraction digits, and
    /// `invalid_precision` when `precision` is below the minor unit (`12` USD at precision 0
    /// would not be canonical) or above [`MAX_PRECISION`].
    pub fn with_precision(
        amount: Decimal,
        currency: Currency,
        precision: u32,
    ) -> Result<Self, InvalidMoney> {
        if precision < currency.minor_unit() || precision > MAX_PRECISION {
            return Err(InvalidMoney::new(
                MoneyErrorKind::InvalidPrecision,
                format!(
                    "precision {precision} is outside {}..={MAX_PRECISION} for {currency}",
                    currency.minor_unit()
                ),
            ));
        }
        Ok(Self {
            amount: at_scale(amount, precision)?,
            currency,
        })
    }

    /// Money at the canonical scale of `currency`, rounding HALF_EVEN when the amount has more
    /// fraction digits (the spec's rounding for money division and conversion).
    ///
    /// # Errors
    ///
    /// `invalid_amount` when the rounded amount cannot be written at the currency's scale: a
    /// `Decimal` holds 28 significant digits, so an amount within a few digits of
    /// `Decimal::MAX` has no room for the fraction digits.
    pub fn round(amount: Decimal, currency: Currency) -> Result<Self, InvalidMoney> {
        let scale = currency.minor_unit();
        let rounded = amount.round_dp_with_strategy(scale, RoundingStrategy::MidpointNearestEven);
        Self::new(rounded, currency)
    }

    /// The spec's `canonicalize` operation (`fixtures/money/canonicalize`): input grammar
    /// `-?[0-9]+(.[0-9]+)?` (leading zeros allowed), padded or trimmed to the minor unit, or to
    /// `precision` when given, without rounding.
    ///
    /// # Errors
    ///
    /// `invalid_amount`, `invalid_currency` or `scale_exceeds_precision`, as the spec's vectors.
    pub fn canonicalize(
        amount: &str,
        currency: &str,
        precision: Option<u32>,
    ) -> Result<Self, InvalidMoney> {
        let invalid = || {
            InvalidMoney::new(
                MoneyErrorKind::InvalidAmount,
                format!("`{amount}` is not a decimal amount"),
            )
        };
        let unsigned = amount.strip_prefix('-').unwrap_or(amount);
        let (int, frac) = match unsigned.split_once('.') {
            Some((int, frac)) => (int, Some(frac)),
            None => (unsigned, None),
        };
        let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
        if !digits(int) || frac.is_some_and(|f| !digits(f)) {
            return Err(invalid());
        }
        let currency = Currency::new(currency)?;
        let value = Decimal::from_str_exact(amount).map_err(|_| invalid())?;
        Self::with_precision(
            value,
            currency,
            precision.unwrap_or_else(|| currency.minor_unit()),
        )
    }

    /// Parses a wire value: an amount as `money.schema.json` writes it (`"12.50"`) and a
    /// currency code (`"UAH"`).
    ///
    /// # Errors
    ///
    /// Fails for anything `money.schema.json` rejects (a leading `+` or zero, an exponent,
    /// grouping, a comma, negative zero), for a currency without a minor unit, and for an
    /// amount below the canonical scale (`"12.5"` USD); a larger scale up to [`MAX_PRECISION`]
    /// is kept, as a declared `precision` allows.
    pub fn parse(amount: &str, currency: &str) -> Result<Self, InvalidMoney> {
        let currency = Currency::new(currency)?;
        let value = parse_amount(amount)?;
        if value.scale() > MAX_PRECISION {
            return Err(InvalidMoney::new(
                MoneyErrorKind::ScaleExceedsPrecision,
                format!("`{amount}` has more than {MAX_PRECISION} fraction digits"),
            ));
        }
        if value.scale() < currency.minor_unit() {
            return Err(InvalidMoney::new(
                MoneyErrorKind::InvalidAmount,
                format!(
                    "`{amount}` is not at the canonical scale of {currency} ({} digits)",
                    currency.minor_unit()
                ),
            ));
        }
        Ok(Self {
            amount: value,
            currency,
        })
    }

    /// The amount.
    #[must_use]
    pub const fn amount(&self) -> Decimal {
        self.amount
    }

    /// The currency.
    #[must_use]
    pub const fn currency(&self) -> Currency {
        self.currency
    }

    /// The wire amount string.
    #[must_use]
    pub fn amount_string(&self) -> String {
        self.amount.to_string()
    }
}

/// A wire amount (`money.schema.json#/$defs/amount`) as a decimal, keeping its scale.
pub(crate) fn parse_amount(text: &str) -> Result<Decimal, InvalidMoney> {
    let invalid = || {
        InvalidMoney::new(
            MoneyErrorKind::InvalidAmount,
            format!("`{text}` is not a plain decimal amount"),
        )
    };
    let unsigned = text.strip_prefix('-').unwrap_or(text);
    let (int, frac) = match unsigned.split_once('.') {
        Some((int, frac)) => (int, Some(frac)),
        None => (unsigned, None),
    };
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    if text.len() > 40
        || !digits(int)
        || (int.len() > 1 && int.starts_with('0'))
        || frac.is_some_and(|f| !digits(f))
    {
        return Err(invalid());
    }
    let amount = Decimal::from_str_exact(text).map_err(|_| invalid())?;
    if amount.is_zero() && text.starts_with('-') {
        return Err(InvalidMoney::new(
            MoneyErrorKind::InvalidAmount,
            format!("`{text}` is negative zero"),
        ));
    }
    Ok(amount)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct MoneyWire {
    amount: String,
    currency: String,
}

impl Serialize for Money {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        MoneyWire {
            amount: self.amount_string(),
            currency: self.currency.as_str().to_owned(),
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Money {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = MoneyWire::deserialize(deserializer)?;
        Self::parse(&wire.amount, &wire.currency).map_err(D::Error::custom)
    }
}

/// Phone `{number, country}`: E.164 number and the ISO 3166-1 region of the number itself, or
/// `country: None` (`null`) for a non-geographic number (D114: +800, +808, +870, +878, +881,
/// +882, +883, +888, +979), which only a field with [`Field::non_geographic`] accepts.
///
/// Values are checked against `phone.schema.json` when written and read ([`Phone::problem`]:
/// E.164 shape, a region with a geographic calling code, `null` with a non-geographic one).
/// There is no libphonenumber here, so a number that has the right shape but is not valid for
/// its region is not caught.
///
/// [`Field::non_geographic`]: crate::Field::non_geographic
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Phone {
    /// E.164, e.g. `+380501234567`.
    pub number: String,
    /// Region of the number, e.g. `UA`; `None` for a non-geographic number.
    pub country: Option<String>,
}

/// The calling codes without a region (D114).
pub const NON_GEOGRAPHIC_CALLING_CODES: [&str; 9] = [
    "800", "808", "870", "878", "881", "882", "883", "888", "979",
];

/// Whether `number` starts with a non-geographic calling code (`+800`, …, `+979`, D114). Only
/// the prefix of a canonical E.164 string (`+` then digits, no separators) is read; the rest of
/// the number is not checked.
#[must_use]
pub fn is_non_geographic(number: &str) -> bool {
    number.strip_prefix('+').is_some_and(|digits| {
        NON_GEOGRAPHIC_CALLING_CODES
            .iter()
            .any(|code| digits.starts_with(code))
    })
}

impl Phone {
    /// A geographic number with its region.
    pub fn new(number: impl Into<String>, country: impl Into<String>) -> Self {
        Self {
            number: number.into(),
            country: Some(country.into()),
        }
    }

    /// A non-geographic number (`country: null`, D114).
    pub fn non_geographic(number: impl Into<String>) -> Self {
        Self {
            number: number.into(),
            country: None,
        }
    }

    /// Whether the value has no region (`country: null`, D114).
    #[must_use]
    pub fn is_non_geographic(&self) -> bool {
        self.country.is_none()
    }

    /// Why this value may not be sent, if it may not: not the `phone.schema.json` shape (`+`
    /// and 7 to 15 digits without a leading zero and a region `^[A-Z]{2}$`, or a non-geographic
    /// calling code with a national number of 7 to 12 digits), a `null` country with a
    /// geographic calling code, or a region with a non-geographic one (D114 item 1). The
    /// message never quotes the number.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        let digits = self.number.strip_prefix('+').unwrap_or_default();
        let plain = !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit());
        let shape = match &self.country {
            Some(country) => {
                plain
                    && !digits.starts_with('0')
                    && (7..=15).contains(&digits.len())
                    && country.len() == 2
                    && country.bytes().all(|b| b.is_ascii_uppercase())
            }
            None => plain && (10..=15).contains(&digits.len()),
        };
        if !shape {
            return Some("a phone value is `{number: E.164, country}` (phone.schema.json)".into());
        }
        match (&self.country, is_non_geographic(&self.number)) {
            (None, false) => Some(
                "a phone value without a region needs a non-geographic calling code (D114)".into(),
            ),
            (Some(_), true) => Some(
                "a non-geographic phone number has no region: send `country: null` (D114)".into(),
            ),
            _ => None,
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PhoneWire {
    number: String,
    #[serde(deserialize_with = "present_country")]
    country: Option<String>,
}

/// `country` must be present; `null` is a value.
fn present_country<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    Option::<String>::deserialize(deserializer)
}

impl Serialize for Phone {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(problem) = self.problem() {
            return Err(serde::ser::Error::custom(problem));
        }
        PhoneWire {
            number: self.number.clone(),
            country: self.country.clone(),
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Phone {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = PhoneWire::deserialize(deserializer)?;
        let phone = Self {
            number: wire.number,
            country: wire.country,
        };
        match phone.problem() {
            Some(problem) => Err(D::Error::custom(problem)),
            None => Ok(phone),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn money(amount: &str, code: &str) -> Result<String, MoneyErrorKind> {
        let currency = Currency::new(code).map_err(|e| e.kind())?;
        Money::new(Decimal::from_str_exact(amount).unwrap(), currency)
            .map(|m| m.amount_string())
            .map_err(|e| e.kind())
    }

    #[test]
    fn table_is_sorted_and_complete() {
        assert!(ISO_4217_MINOR.windows(2).all(|w| w[0].0 < w[1].0));
        assert_eq!(ISO_4217_MINOR.len(), 165);
    }

    #[test]
    fn amounts_take_the_minor_unit() {
        assert_eq!(money("12.5", "USD").unwrap(), "12.50");
        assert_eq!(money("12.5", "HUF").unwrap(), "12.50");
        assert_eq!(money("1.5", "IQD").unwrap(), "1.500");
        assert_eq!(money("1200.0", "JPY").unwrap(), "1200");
        assert_eq!(money("1200", "UAH").unwrap(), "1200.00");
        assert_eq!(money("1", "CLF").unwrap(), "1.0000");
        assert_eq!(money("-0.00", "USD").unwrap(), "0.00");
        assert_eq!(money("12.500", "USD").unwrap(), "12.50");
        assert_eq!(
            money("12.505", "USD"),
            Err(MoneyErrorKind::ScaleExceedsPrecision)
        );
        assert_eq!(
            money("1.005", "HUF"),
            Err(MoneyErrorKind::ScaleExceedsPrecision)
        );
        assert_eq!(
            money("0.5", "JPY"),
            Err(MoneyErrorKind::ScaleExceedsPrecision)
        );
        assert_eq!(
            Money::round(Decimal::new(125, 3), Currency::UAH)
                .unwrap()
                .amount_string(),
            "0.12"
        );
        assert_eq!(
            Money::round(Decimal::new(135, 3), Currency::UAH)
                .unwrap()
                .amount_string(),
            "0.14"
        );
    }

    /// Round 2 N7: rounding that cannot reach the currency scale fails instead of returning an
    /// amount off the scale, and `precision` stays within minor unit..=8.
    #[test]
    fn edge_cases_fail_instead_of_leaving_the_scale() {
        let kind = |result: Result<Money, InvalidMoney>| {
            result.map(|m| m.amount_string()).map_err(|e| e.kind())
        };
        assert_eq!(
            kind(Money::round(Decimal::MAX, Currency::USD)),
            Err(MoneyErrorKind::InvalidAmount)
        );
        assert_eq!(
            kind(Money::round(Decimal::MIN, Currency::USD)),
            Err(MoneyErrorKind::InvalidAmount)
        );
        assert_eq!(
            kind(Money::round(Decimal::MAX, Currency::JPY)),
            Ok("79228162514264337593543950335".into())
        );
        for (precision, ok) in [(0, false), (1, false), (2, true), (8, true), (9, false)] {
            let result = Money::with_precision(Decimal::new(12, 0), Currency::USD, precision);
            assert_eq!(result.is_ok(), ok, "{precision}");
            if !ok {
                assert_eq!(result.unwrap_err().kind(), MoneyErrorKind::InvalidPrecision);
            }
        }
        assert_eq!(
            kind(Money::with_precision(Decimal::new(12, 0), Currency::JPY, 0)),
            Ok("12".into())
        );
        assert_eq!(
            kind(Money::canonicalize("1.5", "USD", Some(1))),
            Err(MoneyErrorKind::InvalidPrecision)
        );
        assert_eq!(
            kind(Money::parse("1.12345678", "USD")),
            Ok("1.12345678".into())
        );
        assert_eq!(
            kind(Money::parse("1.123456789", "USD")),
            Err(MoneyErrorKind::ScaleExceedsPrecision)
        );
    }

    #[test]
    fn codes_without_a_minor_unit_are_not_money() {
        for code in [
            "XXX", "XAU", "XDR", "XTS", "XAG", "ABC", "usd", "US", "USDT",
        ] {
            assert_eq!(
                Currency::new(code).map_err(|e| e.kind()),
                Err(MoneyErrorKind::InvalidCurrency),
                "{code}"
            );
        }
        assert!(serde_json::from_str::<Money>(r#"{"amount":"1.00","currency":"XAU"}"#).is_err());
    }

    #[test]
    fn rejects_non_canonical_amounts() {
        for bad in [
            "+1.00", "01.00", "1e3", "1,00", "-0.00", "1.", ".5", "", "-", "1 000", "12.5",
        ] {
            assert!(Money::parse(bad, "UAH").is_err(), "{bad}");
        }
        assert!(Money::parse("12.50", "uah").is_err());
        assert_eq!(
            Money::parse("-12.500", "UAH").unwrap().amount_string(),
            "-12.500"
        );
    }

    #[test]
    fn rejects_number_amounts() {
        assert!(serde_json::from_str::<Money>(r#"{"amount":12.5,"currency":"UAH"}"#).is_err());
        assert!(serde_json::from_str::<Money>(r#"{"amount":"12.50"}"#).is_err());
    }
}
