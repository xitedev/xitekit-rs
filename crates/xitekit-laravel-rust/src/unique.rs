//! A `unique` rule inside the actor's scope (security §3, D102): whether a value is taken is
//! decided only over rows the actor may reach, minus the record being edited, so the rule tells
//! nothing about rows outside the scope.

use std::sync::Arc;

use laravel::db::{Builder, col};
use serde_json::Value;
use xitekit_core::{Key, ValidationError};

type BaseFn = Arc<dyn Fn() -> Builder + Send + Sync>;

/// A uniqueness check of one column over the actor's base query (the same scope the save
/// reaches its record through). Keep the generator's uniqueness suffix
/// ([`xitekit_core::unique_value`]) on the same rows (D146).
///
/// - Back it with a unique index over exactly the scope's columns and this one (a partial
///   index when `base` leaves soft-deleted rows out): the check runs before the write, so the
///   index decides a race, and an index wider than the scope would refuse a value this check
///   called free with a server error, telling the same as the `422` would.
/// - Pass the value as the save will store it (trimmed, lower-cased for a case-insensitive
///   column), and compare with the column's own collation in mind.
/// - Pass strings for text columns and integers for integer ones (and keys of the key
///   column's type): some engines refuse a comparison across types.
/// - `column` and the key column are plain column names from code, never client input.
///
/// ```no_run
/// use laravel::db::{self, col};
/// use serde_json::json;
/// use xitekit_laravel_rust::ScopedUnique;
///
/// # async fn check(team: i64) -> laravel::Result<()> {
/// let codes = ScopedUnique::scoped(move || db::table("items").filter(col("team_id").eq(team)), "code");
/// if let Some(error) = codes.error("code", "Code", &json!("AC-1"), None).await? {
///     return Err(xitekit_laravel_rust::invalid(&error));
/// }
/// # Ok(())
/// # }
/// ```
#[derive(Clone)]
#[must_use]
pub struct ScopedUnique {
    base: BaseFn,
    column: String,
    key_column: String,
}

impl std::fmt::Debug for ScopedUnique {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScopedUnique")
            .field("column", &self.column)
            .field("key_column", &self.key_column)
            .finish_non_exhaustive()
    }
}

impl ScopedUnique {
    /// `column` must be unique among the rows of `base`, the actor's scope built from the actor
    /// alone (tenant, owner, soft-deleted rows out). The key column is `id`.
    pub fn scoped(
        base: impl Fn() -> Builder + Send + Sync + 'static,
        column: impl Into<String>,
    ) -> Self {
        Self {
            base: Arc::new(base),
            column: column.into(),
            key_column: "id".to_owned(),
        }
    }

    /// The key column the edited record is left out by (default `id`).
    pub fn key_column(mut self, column: impl Into<String>) -> Self {
        self.key_column = column.into();
        self
    }

    /// Whether another row of the scope holds `value` in the column: `record` (the edited
    /// record's key) is left out. `null`, a blank string and values other than strings and
    /// integers are never taken (other rules refuse them).
    ///
    /// # Errors
    ///
    /// Database failures.
    pub async fn taken(&self, value: &Value, record: Option<&Key>) -> laravel::Result<bool> {
        let same = match value {
            Value::String(text) if !text.trim().is_empty() => {
                col(self.column.as_str()).eq(text.clone())
            }
            Value::Number(number) => match number.as_i64() {
                Some(int) => col(self.column.as_str()).eq(int),
                None => return Ok(false),
            },
            _ => return Ok(false),
        };
        let mut query = (self.base)().filter(same);
        if let Some(record) = record {
            query = query.filter(match record {
                Key::Int(int) => col(self.key_column.as_str()).ne(int.get()),
                Key::Str(text) => col(self.key_column.as_str()).ne(text.clone()),
            });
        }
        query.exists().await
    }

    /// The `422` of a taken value under `field` (`"{label} has already been taken."`), or
    /// `None`. A value taken only outside the scope gets `None`, as a free one does.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub async fn error(
        &self,
        field: &str,
        label: &str,
        value: &Value,
        record: Option<&Key>,
    ) -> laravel::Result<Option<ValidationError>> {
        Ok(self.taken(value, record).await?.then(|| {
            xitekit_core::validation_error(
                field,
                xitekit_core::lang::text(":label has already been taken.", &[("label", &label)]),
            )
        }))
    }
}
