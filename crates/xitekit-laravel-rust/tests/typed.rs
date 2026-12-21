//! XIT-570: a model column in a builder gives the same payload as its name, and the typed
//! constructors keep every builder check.

use laravel::model::model;
use laravel::numeric::Decimal;
use laravel::time::{Timestamp, civil};
use serde_json::to_value;
use xitekit_core::{Column, Currency, Field, Filter, Table, TextFormat};
use xitekit_laravel_rust::typed;

/// A product with one field of each checked kind.
#[model]
pub struct Product {
    /// Primary key.
    pub id: i64,
    /// Name.
    pub name: String,
    /// Price.
    pub price: Decimal,
    /// Old price, when discounted.
    pub old_price: Option<Decimal>,
    /// Stock.
    pub stock: i32,
    /// On sale.
    pub active: bool,
    /// Release day.
    pub released_on: civil::Date,
    /// Last change.
    pub updated_at: Option<Timestamp>,
}

#[test]
fn a_model_column_is_its_name_on_the_wire() {
    assert_eq!(
        to_value(
            Column::text(Product::name)
                .sortable_by(Product::id)
                .title("Name")
        )
        .unwrap(),
        to_value(Column::text("name").sortable_by("id").title("Name")).unwrap(),
    );
    assert_eq!(
        to_value(Field::text(Product::name).label("Name")).unwrap(),
        to_value(Field::text("name").label("Name")).unwrap(),
    );
    assert_eq!(
        to_value(Filter::date_range(Product::updated_at).title("Changed")).unwrap(),
        to_value(Filter::date_range("updated_at").title("Changed")).unwrap(),
    );
}

#[test]
fn typed_constructors_are_the_core_ones() {
    let pairs = [
        (
            typed::Column::money(Product::price),
            Column::formatted("price", TextFormat::Money),
        ),
        (
            typed::Column::money(Product::old_price),
            Column::formatted("old_price", TextFormat::Money),
        ),
        (
            typed::Column::number(Product::stock),
            Column::formatted("stock", TextFormat::Number),
        ),
        (
            typed::Column::boolean(Product::active),
            Column::formatted("active", TextFormat::Boolean),
        ),
        (
            typed::Column::date(Product::released_on),
            Column::formatted("released_on", TextFormat::Date),
        ),
        (
            typed::Column::datetime(Product::updated_at),
            Column::formatted("updated_at", TextFormat::Datetime),
        ),
        (typed::Column::text(Product::name), Column::text("name")),
    ];
    for (typed, plain) in pairs {
        assert_eq!(
            to_value(typed.title("T")).unwrap(),
            to_value(plain.title("T")).unwrap()
        );
    }
    assert_eq!(
        to_value(typed::Field::money(Product::price, Currency::USD).label("Price")).unwrap(),
        to_value(Field::money("price", Currency::USD).label("Price")).unwrap(),
    );
    assert_eq!(
        to_value(typed::Field::datetime(Product::updated_at).label("Changed")).unwrap(),
        to_value(Field::date("updated_at").with_time().label("Changed")).unwrap(),
    );
    assert_eq!(
        to_value(typed::Filter::boolean(Product::active).title("Active")).unwrap(),
        to_value(Filter::boolean("active").title("Active")).unwrap(),
    );
}

#[test]
fn a_typed_column_keeps_its_gate() {
    let table = || {
        Table::new("products")
            .column(typed::Column::text(Product::name).title("Name"))
            .column(
                typed::Column::money(Product::price)
                    .title("Price")
                    .can("prices.view"),
            )
    };
    let none: &[&str] = &[];
    let denied = serde_json::to_string(&table().authorize(none)).unwrap();
    assert!(!denied.contains("\"price\""), "{denied}");
    let allowed = serde_json::to_string(&table().authorize(&["prices.view"][..])).unwrap();
    assert!(allowed.contains("\"price\""), "{allowed}");
}
