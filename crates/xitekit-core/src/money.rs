//! Money and phone wire values (§8.13).

use std::fmt;
use std::str::FromStr;

use rust_decimal::Decimal;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// ISO 4217 alphabetic code: three uppercase ASCII letters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Currency([u8; 3]);

impl Currency {
    /// Ukrainian hryvnia.
    pub const UAH: Self = Self(*b"UAH");
    /// US dollar.
    pub const USD: Self = Self(*b"USD");
    /// Euro.
    pub const EUR: Self = Self(*b"EUR");

    /// Parses a code such as `"UAH"`.
    ///
    /// # Errors
    ///
    /// Fails unless `code` is exactly three uppercase ASCII letters.
    pub fn new(code: &str) -> Result<Self, InvalidMoney> {
        match code.as_bytes() {
            &[a, b, c] if [a, b, c].iter().all(u8::is_ascii_uppercase) => Ok(Self([a, b, c])),
            _ => Err(InvalidMoney(format!(
                "`{code}` is not an ISO 4217 code (three uppercase letters)"
            ))),
        }
    }

    /// The code.
    #[must_use]
    pub fn as_str(&self) -> &str {
        // Only ASCII letters are ever stored.
        std::str::from_utf8(&self.0).unwrap_or("XXX")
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

/// An invalid money amount or currency.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidMoney(String);

impl fmt::Display for InvalidMoney {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for InvalidMoney {}

/// Money `{amount, currency}`: `amount` is a decimal string in major units, never a number.
///
/// The amount keeps the [`Decimal`]'s scale, so `Decimal::new(1250, 2)` is `"12.50"`. The spec's
/// canonical scale is the currency's ISO 4217 exponent (`"12.50"` UAH, `"1200"` JPY); choosing the
/// scale is up to the caller for now (see [`Money::rescale`]). Negative zero is written as zero.
///
/// ```
/// use rust_decimal::Decimal;
/// use xitekit_core::{Currency, Money};
///
/// let price = Money::new(Decimal::new(1250, 2), Currency::UAH);
/// assert_eq!(
///     serde_json::to_string(&price).unwrap(),
///     r#"{"amount":"12.50","currency":"UAH"}"#
/// );
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Money {
    amount: Decimal,
    currency: Currency,
}

impl Money {
    /// Money from a decimal amount and a currency.
    #[must_use]
    pub fn new(amount: Decimal, currency: Currency) -> Self {
        let mut amount = amount;
        if amount.is_zero() {
            amount.set_sign_positive(true);
        }
        Self { amount, currency }
    }

    /// Parses a wire amount (`"12.50"`) and currency code (`"UAH"`).
    ///
    /// # Errors
    ///
    /// Fails for anything `money.schema.json` rejects: a leading `+` or zero, an exponent,
    /// grouping, a comma, negative zero, or a currency that isn't three uppercase letters.
    pub fn parse(amount: &str, currency: &str) -> Result<Self, InvalidMoney> {
        let currency = Currency::new(currency)?;
        Ok(Self {
            amount: parse_amount(amount)?,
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

    /// The amount with exactly `scale` decimal places (HALF_EVEN when it shortens the amount).
    #[must_use]
    pub fn rescale(mut self, scale: u32) -> Self {
        self.amount = self
            .amount
            .round_dp_with_strategy(scale, rust_decimal::RoundingStrategy::MidpointNearestEven);
        self.amount.rescale(scale);
        Self::new(self.amount, self.currency)
    }

    /// The wire amount string.
    #[must_use]
    pub fn amount_string(&self) -> String {
        self.amount.to_string()
    }
}

pub(crate) fn parse_amount(text: &str) -> Result<Decimal, InvalidMoney> {
    let invalid = || InvalidMoney(format!("`{text}` is not a plain decimal amount"));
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
        return Err(InvalidMoney(format!("`{text}` is negative zero")));
    }
    Ok(amount)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct MoneyWire {
    amount: String,
    currency: Currency,
}

impl Serialize for Money {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        MoneyWire {
            amount: self.amount_string(),
            currency: self.currency,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Money {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = MoneyWire::deserialize(deserializer)?;
        let amount = parse_amount(&wire.amount).map_err(D::Error::custom)?;
        Ok(Self {
            amount,
            currency: wire.currency,
        })
    }
}

/// Phone `{number, country}`: E.164 number and the ISO 3166-1 region of the number itself.
///
/// No parsing or validation here yet (libphonenumber vectors are deferred).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Phone {
    /// E.164, e.g. `+380501234567`.
    pub number: String,
    /// Region of the number, e.g. `UA`.
    pub country: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amounts_keep_their_scale() {
        let money = Money::new(Decimal::new(1200, 0), Currency::new("JPY").unwrap());
        assert_eq!(money.amount_string(), "1200");
        assert_eq!(
            Money::new(Decimal::new(-0, 2), Currency::UAH).amount_string(),
            "0.00"
        );
        assert_eq!(
            Money::new(Decimal::new(5, 1), Currency::UAH)
                .rescale(2)
                .amount_string(),
            "0.50"
        );
        assert_eq!(
            Money::new(Decimal::new(125, 3), Currency::UAH)
                .rescale(2)
                .amount_string(),
            "0.12"
        );
    }

    #[test]
    fn rejects_non_canonical_amounts() {
        for bad in [
            "+1.00", "01.00", "1e3", "1,00", "-0.00", "1.", ".5", "", "-", "1 000",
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
