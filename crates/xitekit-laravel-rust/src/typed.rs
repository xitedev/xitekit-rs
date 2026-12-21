//! Column, field and filter constructors over laravel-rust model columns that also check the
//! field's type: `typed::Column::money(Product::price)` compiles only when `price` holds a
//! decimal or [`Money`](xitekit_core::Money). They return the ordinary core builders, so every
//! builder check, gate and mask applies unchanged; the wire name is the database column's name.
//!
//! The plain core constructors take model columns too (`xitekit_core::Column::text(Post::title)`,
//! feature `laravel-rust-columns` of `xitekit-core`), with the name checked but not the type.
//!
//! The marker traits (`MoneyValue`, `NumberValue`, …) are open: implement one for an app's own
//! newtype to use it with the matching constructor. A time column takes only `civil::Time`; a
//! date-and-time column uses `datetime`.
//!
//! ```
//! use laravel::model::model;
//! use laravel::numeric::Decimal;
//! use xitekit_laravel_rust::typed;
//!
//! #[model]
//! pub struct Product {
//!     pub id: i64,
//!     pub name: String,
//!     pub price: Decimal,
//! }
//!
//! let price = typed::Column::money(Product::price).title("Price");
//! let name = xitekit_core::Column::text(Product::name).title("Name");
//! ```
//!
//! A money column over a text field does not compile:
//!
//! ```compile_fail,E0277
//! use laravel::model::model;
//! use xitekit_laravel_rust::typed;
//!
//! #[model]
//! pub struct Product {
//!     pub id: i64,
//!     pub name: String,
//! }
//!
//! let price = typed::Column::money(Product::name);
//! ```

use laravel::model::Column as ModelColumn;
use laravel::numeric::Decimal as LaravelDecimal;
use laravel::time::{Timestamp, ZonedDateTime, civil};
use xitekit_core::{Currency, Decimal, Money, TextFormat};

/// A model field a money column, field or filter can show.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a money value",
    label = "a money column needs a decimal or `Money` field",
    note = "money takes `laravel::numeric::Decimal`, `xitekit_core::Decimal`, `xitekit_core::Money` or an `Option` of one"
)]
pub trait MoneyValue {}
impl MoneyValue for LaravelDecimal {}
impl MoneyValue for Decimal {}
impl MoneyValue for Money {}
impl<T: MoneyValue> MoneyValue for Option<T> {}

/// A model field a number column, field or filter can show.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a number",
    label = "a number column needs an integer, float or decimal field",
    note = "number takes the integer and float types, decimals or an `Option` of one"
)]
pub trait NumberValue {}
macro_rules! numbers {
    ($($t:ty),*) => { $(impl NumberValue for $t {})* };
}
numbers!(
    i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, u128, usize, f32, f64
);
impl NumberValue for LaravelDecimal {}
impl NumberValue for Decimal {}
impl<T: NumberValue> NumberValue for Option<T> {}

/// A model field a boolean column, field or filter can show.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a boolean",
    label = "a boolean column needs a `bool` field",
    note = "boolean takes `bool` or `Option<bool>`"
)]
pub trait BooleanValue {}
impl BooleanValue for bool {}
impl<T: BooleanValue> BooleanValue for Option<T> {}

/// A model field a date column, field or filter can show.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a date",
    label = "a date column needs a date field",
    note = "date takes `laravel::time::civil::Date` or `Option<..>` of it"
)]
pub trait DateValue {}
impl DateValue for civil::Date {}
impl<T: DateValue> DateValue for Option<T> {}

/// A model field a date-and-time column or filter can show.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a date and time",
    label = "a datetime column needs a timestamp field",
    note = "datetime takes `Timestamp`, `ZonedDateTime`, `civil::DateTime` or an `Option` of one"
)]
pub trait DatetimeValue {}
impl DatetimeValue for Timestamp {}
impl DatetimeValue for ZonedDateTime {}
impl DatetimeValue for civil::DateTime {}
impl<T: DatetimeValue> DatetimeValue for Option<T> {}

/// A model field a time column or field can show.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a time of day",
    label = "a time column needs a `civil::Time` field",
    note = "time takes `laravel::time::civil::Time` or `Option<..>` of it"
)]
pub trait TimeValue {}
impl TimeValue for civil::Time {}
impl<T: TimeValue> TimeValue for Option<T> {}

/// A date filter or date range over a date or a date-and-time field.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a date or a date and time",
    label = "a date filter needs a date or timestamp field"
)]
pub trait DateLike {}
impl DateLike for civil::Date {}
impl DateLike for civil::DateTime {}
impl DateLike for Timestamp {}
impl DateLike for ZonedDateTime {}
impl<T: DateLike> DateLike for Option<T> {}

/// Table columns over model columns.
pub struct Column;

impl Column {
    /// A plain `text` column (any field type).
    pub fn text<M, T>(column: ModelColumn<M, T>) -> xitekit_core::Column {
        xitekit_core::Column::text(column)
    }

    /// A `badge` column (any field type).
    pub fn badge<M, T>(column: ModelColumn<M, T>) -> xitekit_core::Column {
        xitekit_core::Column::badge(column)
    }

    /// A `link` column (any field type).
    pub fn link<M, T>(column: ModelColumn<M, T>) -> xitekit_core::Column {
        xitekit_core::Column::link(column)
    }

    /// A `text` column formatted as money.
    pub fn money<M, T: MoneyValue>(column: ModelColumn<M, T>) -> xitekit_core::Column {
        xitekit_core::Column::formatted(column, TextFormat::Money)
    }

    /// A `text` column formatted as a number.
    pub fn number<M, T: NumberValue>(column: ModelColumn<M, T>) -> xitekit_core::Column {
        xitekit_core::Column::formatted(column, TextFormat::Number)
    }

    /// A `text` column formatted as a percent.
    pub fn percent<M, T: NumberValue>(column: ModelColumn<M, T>) -> xitekit_core::Column {
        xitekit_core::Column::formatted(column, TextFormat::Percent)
    }

    /// A `text` column formatted as a boolean.
    pub fn boolean<M, T: BooleanValue>(column: ModelColumn<M, T>) -> xitekit_core::Column {
        xitekit_core::Column::formatted(column, TextFormat::Boolean)
    }

    /// A `text` column formatted as a date.
    pub fn date<M, T: DateValue>(column: ModelColumn<M, T>) -> xitekit_core::Column {
        xitekit_core::Column::formatted(column, TextFormat::Date)
    }

    /// A `text` column formatted as a date and time.
    pub fn datetime<M, T: DatetimeValue>(column: ModelColumn<M, T>) -> xitekit_core::Column {
        xitekit_core::Column::formatted(column, TextFormat::Datetime)
    }

    /// A `text` column formatted as a time.
    pub fn time<M, T: TimeValue>(column: ModelColumn<M, T>) -> xitekit_core::Column {
        xitekit_core::Column::formatted(column, TextFormat::Time)
    }
}

/// Form fields over model columns.
pub struct Field;

impl Field {
    /// A `text` field (any field type).
    pub fn text<M, T>(column: ModelColumn<M, T>) -> xitekit_core::Field {
        xitekit_core::Field::text(column)
    }

    /// A `textarea` field (any field type).
    pub fn textarea<M, T>(column: ModelColumn<M, T>) -> xitekit_core::Field {
        xitekit_core::Field::textarea(column)
    }

    /// An `email` field (any field type).
    pub fn email<M, T>(column: ModelColumn<M, T>) -> xitekit_core::Field {
        xitekit_core::Field::email(column)
    }

    /// A `number` field.
    pub fn number<M, T: NumberValue>(column: ModelColumn<M, T>) -> xitekit_core::Field {
        xitekit_core::Field::number(column)
    }

    /// A `money` field.
    pub fn money<M, T: MoneyValue>(
        column: ModelColumn<M, T>,
        currency: Currency,
    ) -> xitekit_core::Field {
        xitekit_core::Field::money(column, currency)
    }

    /// A `boolean` field.
    pub fn boolean<M, T: BooleanValue>(column: ModelColumn<M, T>) -> xitekit_core::Field {
        xitekit_core::Field::boolean(column)
    }

    /// A `checkbox` field.
    pub fn checkbox<M, T: BooleanValue>(column: ModelColumn<M, T>) -> xitekit_core::Field {
        xitekit_core::Field::checkbox(column)
    }

    /// A `date` field.
    pub fn date<M, T: DateValue>(column: ModelColumn<M, T>) -> xitekit_core::Field {
        xitekit_core::Field::date(column)
    }

    /// A `date` field with time (`withTime`) over a date-and-time column.
    pub fn datetime<M, T: DatetimeValue>(column: ModelColumn<M, T>) -> xitekit_core::Field {
        xitekit_core::Field::date(column).with_time()
    }

    /// A `time` field.
    pub fn time<M, T: TimeValue>(column: ModelColumn<M, T>) -> xitekit_core::Field {
        xitekit_core::Field::time(column)
    }
}

/// Table filters over model columns.
pub struct Filter;

impl Filter {
    /// A `text` filter (any field type).
    pub fn text<M, T>(column: ModelColumn<M, T>) -> xitekit_core::Filter {
        xitekit_core::Filter::text(column)
    }

    /// A `number` filter.
    pub fn number<M, T: NumberValue>(column: ModelColumn<M, T>) -> xitekit_core::Filter {
        xitekit_core::Filter::number(column)
    }

    /// A `number_range` filter.
    pub fn number_range<M, T: NumberValue>(column: ModelColumn<M, T>) -> xitekit_core::Filter {
        xitekit_core::Filter::number_range(column)
    }

    /// A `boolean` filter.
    pub fn boolean<M, T: BooleanValue>(column: ModelColumn<M, T>) -> xitekit_core::Filter {
        xitekit_core::Filter::boolean(column)
    }

    /// A `date` filter.
    pub fn date<M, T: DateLike>(column: ModelColumn<M, T>) -> xitekit_core::Filter {
        xitekit_core::Filter::date(column)
    }

    /// A `date_range` filter.
    pub fn date_range<M, T: DateLike>(column: ModelColumn<M, T>) -> xitekit_core::Filter {
        xitekit_core::Filter::date_range(column)
    }
}
