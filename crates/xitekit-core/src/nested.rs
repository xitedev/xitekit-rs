//! Field groups and repeaters (D121, D122).
//!
//! A `group` is a named set of fields whose value is an object keyed by the child names; a
//! `repeater` is a list of rows built from its template fields, whose value is a list of such
//! objects and which a save replaces whole. Both nest at most [`MAX_NESTED_DEPTH`] levels below
//! the form, with at most [`MAX_NESTED_FIELDS`] children each, and only fields of the D121
//! allowlist as children. Errors use dotted paths (`address.city`, `lines.0.sku`).

use crate::ColumnRef;
use serde::Serializer;
use serde_json::{Map, Value};

use crate::ValidationError;
use crate::field::{Bound, Field, FieldType, InputType};
use crate::number::Figure;

/// Most levels of groups and repeaters below the form (D121 item 2).
pub const MAX_NESTED_DEPTH: usize = 3;
/// Most children of one group or repeater (D121 item 2).
pub const MAX_NESTED_FIELDS: usize = 50;
/// Most rows of a repeater, and its default `max` (D122 item 1).
pub const MAX_REPEATER_ROWS: u32 = 100;

impl Field {
    /// D121: a group of `fields` named `name`; its value is an object keyed by the child
    /// names, its errors are at `name.child`. `readonly` and `disabled` apply to every child.
    pub fn group(name: impl ColumnRef, fields: impl IntoIterator<Item = Field>) -> Self {
        let mut field = Self::new(FieldType::Group, name);
        field.fields = Some(fields.into_iter().collect());
        field
    }

    /// D122: a repeater named `name` whose rows are built from `fields`; its value is a list of
    /// row objects (`[]` when empty), its errors are at `name.0.child` and, for the list
    /// itself, at `name`. A save replaces the list. An actor who may not see every child (a
    /// gate) gets the repeater `readonly` (D122 item 3); to lock it for view-only access, make
    /// the repeater itself readonly, since an editable repeater with a readonly child fails.
    pub fn repeater(name: impl ColumnRef, fields: impl IntoIterator<Item = Field>) -> Self {
        let mut field = Self::new(FieldType::Repeater, name);
        field.fields = Some(fields.into_iter().collect());
        field
    }

    /// `repeater`: fewest rows (0 to 100).
    #[must_use]
    pub fn min_rows(mut self, rows: u32) -> Self {
        self.min = Some(Bound::Number(Figure::from(rows)));
        self
    }

    /// `repeater`: most rows (1 to 100; 100 when absent).
    #[must_use]
    pub fn max_rows(mut self, rows: u32) -> Self {
        self.max = Some(Bound::Number(Figure::from(rows)));
        self
    }

    /// `repeater`: the user may reorder the rows.
    #[must_use]
    pub fn sortable_rows(mut self) -> Self {
        self.sortable = Some(true);
        self
    }

    /// `repeater`: the add button's label (`ui.form.add_item` when absent).
    #[must_use]
    pub fn add_row_label(mut self, label: impl Into<String>) -> Self {
        self.add_label = Some(label.into());
        self
    }

    /// The child fields of a group or repeater; empty for any other field.
    #[must_use]
    pub fn children(&self) -> &[Field] {
        self.fields.as_deref().unwrap_or_default()
    }

    /// Whether this is a `group` or a `repeater`.
    #[must_use]
    pub fn is_nested(&self) -> bool {
        matches!(self.field_type, FieldType::Group | FieldType::Repeater)
    }

    /// `repeater`: the row bounds `(min, max)`, `max` 100 when absent.
    #[must_use]
    pub fn row_bounds(&self) -> (u32, u32) {
        (
            row_bound(self.min.as_ref()).unwrap_or(0),
            row_bound(self.max.as_ref()).unwrap_or(MAX_REPEATER_ROWS),
        )
    }

    /// D121, D122: the structural errors of a group or repeater value as the save would take
    /// it, with dotted keys under the field's name: a value of the wrong shape (`name`), too
    /// few or too many rows (`name`), a row that is not an object (`name.0`), and a required
    /// child without a value (`name.0.sku`, `address.city`). Children that the save does not
    /// write (hidden, `visible: false`, readonly, disabled) are not checked: their stored
    /// values stand. Pass the raw sent value (not the output of `values_for_rules`, which
    /// replaces a malformed group by its stored children). Run the application's own rules per
    /// child next, under the same keys, and answer live validation with
    /// [`ValidateResponse::for_target`](crate::ValidateResponse::for_target).
    /// `None` for any other field type or a valid value.
    ///
    /// ```
    /// use serde_json::json;
    /// use xitekit_core::Field;
    ///
    /// let lines = Field::repeater("lines", [Field::text("sku").required()]).min_rows(3);
    /// let errors = lines
    ///     .nested_errors(&json!([{"sku": "A-1"}, {"sku": ""}]))
    ///     .unwrap();
    /// assert!(errors.errors.contains_key("lines"));
    /// assert!(errors.errors.contains_key("lines.1.sku"));
    /// ```
    #[must_use]
    pub fn nested_errors(&self, value: &Value) -> Option<ValidationError> {
        if !self.is_nested() {
            return None;
        }
        let mut errors = ValidationError::new();
        collect_errors(self, value, &self.name, &mut errors);
        (!errors.is_empty()).then_some(errors)
    }
}

fn row_bound(bound: Option<&Bound>) -> Option<u32> {
    match bound? {
        Bound::Number(Figure::Int(int)) => u32::try_from(int.get()).ok(),
        _ => None,
    }
}

fn label(field: &Field) -> &str {
    field.label.as_deref().unwrap_or(&field.name)
}

fn blank(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => true,
        Some(Value::String(text)) => text.trim().is_empty(),
        Some(Value::Array(items)) => items.is_empty(),
        Some(_) => false,
    }
}

fn collect_errors(field: &Field, value: &Value, key: &str, errors: &mut ValidationError) {
    let mut add = |key: &str, message: String| {
        let taken = std::mem::take(errors);
        *errors = taken.error(key, message);
    };
    match field.field_type {
        FieldType::Group => {
            let Value::Object(object) = value else {
                add(
                    key,
                    crate::lang::text(
                        "The :label field must be a group of values.",
                        &[("label", &label(field))],
                    ),
                );
                return;
            };
            check_children(field, object, key, errors);
        }
        FieldType::Repeater => {
            let Value::Array(rows) = value else {
                add(
                    key,
                    crate::lang::text(
                        "The :label field must be a list.",
                        &[("label", &label(field))],
                    ),
                );
                return;
            };
            let (min, max) = field.row_bounds();
            if rows.len() < min as usize {
                add(
                    key,
                    crate::lang::choice(
                        min,
                        "The :label field needs at least :count row.",
                        "The :label field needs at least :count rows.",
                        &[("label", &label(field))],
                    ),
                );
            }
            if rows.len() > max as usize {
                add(
                    key,
                    crate::lang::choice(
                        max,
                        "The :label field has at most :count row.",
                        "The :label field has at most :count rows.",
                        &[("label", &label(field))],
                    ),
                );
                return;
            }
            for (index, row) in rows.iter().enumerate() {
                let row_key = format!("{key}.{index}");
                match row {
                    Value::Object(object) => check_children(field, object, &row_key, errors),
                    _ => {
                        let taken = std::mem::take(errors);
                        *errors = taken.error(
                            row_key,
                            crate::lang::text(
                                "Each row of :label must be a group of values.",
                                &[("label", &label(field))],
                            ),
                        );
                    }
                }
            }
        }
        _ => {}
    }
}

fn check_children(
    field: &Field,
    object: &Map<String, Value>,
    key: &str,
    errors: &mut ValidationError,
) {
    for child in field.children().iter().filter(|child| writes(child)) {
        let child_key = format!("{key}.{}", child.name);
        let value = object.get(&child.name);
        if child.required == Some(true) && blank(value) {
            let taken = std::mem::take(errors);
            *errors = taken.error(
                child_key.clone(),
                crate::lang::text("The :label field is required.", &[("label", &label(child))]),
            );
            continue;
        }
        if child.is_nested()
            && let Some(value) = value.filter(|value| !value.is_null())
        {
            collect_errors(child, value, &child_key, errors);
        } else if value.is_some_and(|value| child.stray_non_geographic(value)) {
            // D114 item 2: a non-geographic number the child does not accept, refused under
            // its own key like typed input.
            let taken = std::mem::take(errors);
            *errors = taken.error(
                child_key,
                crate::lang::text(
                    "The :label field does not accept this number.",
                    &[("label", &label(child))],
                ),
            );
        }
    }
}

/// Whether the save writes this field (§6a.6): sent and not `visible: false`, readonly,
/// disabled or masked.
fn writes(field: &Field) -> bool {
    crate::validate::writes(field)
}

/// D121 item 3: the child types a group or repeater may hold.
fn allowed_child(field_type: FieldType) -> bool {
    matches!(
        field_type,
        FieldType::Text
            | FieldType::Textarea
            | FieldType::Boolean
            | FieldType::Select
            | FieldType::Radio
            | FieldType::Checkbox
            | FieldType::Datetime
            | FieldType::Time
            | FieldType::Money
            | FieldType::Phone
            | FieldType::Tags
            | FieldType::TextList
            | FieldType::KeyValue
            | FieldType::RichText
            | FieldType::Markdown
            | FieldType::Group
            | FieldType::Repeater
    )
}

/// The keys a child carries that D121 item 3 refuses inside a group or repeater.
fn refused_child_key(child: &Field) -> Option<&'static str> {
    [
        (
            matches!(
                child.input_type,
                Some(InputType::Password | InputType::Hidden)
            ),
            "a password or hidden input",
        ),
        (child.confirmation == Some(true), "`confirmation`"),
        (
            child.autocomplete.as_deref() == Some("one-time-code"),
            "a one-time-code input",
        ),
        (child.masked == Some(true), "`masked`"),
        (child.mask.is_some(), "`mask`"),
        (child.revealable == Some(true), "`revealable`"),
        (child.sensitive == Some(true), "`sensitive`"),
        (
            child
                .depends_on
                .as_ref()
                .is_some_and(|names| !names.is_empty()),
            "`dependsOn`",
        ),
        (
            child.disable_until_dependencies_set == Some(true),
            "`disableUntilDependenciesSet`",
        ),
        (child.generator.is_some(), "`generator`"),
    ]
    .into_iter()
    .find_map(|(found, what)| found.then_some(what))
}

/// The keys a group or repeater itself never carries (`field.schema.json` sets them `false`).
fn refused_container_key(field: &Field) -> Option<&'static str> {
    [
        (field.placeholder.is_some(), "placeholder"),
        (field.rules.is_some(), "rules"),
        (field.depends_on.is_some(), "dependsOn"),
        (
            field.disable_until_dependencies_set.is_some(),
            "disableUntilDependenciesSet",
        ),
        (field.sensitive.is_some(), "sensitive"),
        (field.masked.is_some(), "masked"),
        (field.mask.is_some(), "mask"),
        (field.revealable.is_some(), "revealable"),
        (field.translatable.is_some(), "translatable"),
        (field.prepend.is_some(), "prepend"),
        (field.append.is_some(), "append"),
        (field.autocomplete.is_some(), "autocomplete"),
        (field.attrs.is_some(), "attrs"),
        (field.generator.is_some(), "generator"),
        (field.confirmation.is_some(), "confirmation"),
        (field.input_type.is_some(), "inputType"),
    ]
    .into_iter()
    .find_map(|(found, key)| found.then_some(key))
}

/// Levels of groups and repeaters in `field`, itself included (0 for any other field).
fn depth(field: &Field) -> usize {
    if !field.is_nested() {
        return 0;
    }
    1 + field.children().iter().map(depth).max().unwrap_or(0)
}

fn descendants(field: &Field) -> Vec<&Field> {
    let mut all = Vec::new();
    let mut pending: Vec<&Field> = field.children().iter().collect();
    while let Some(child) = pending.pop() {
        all.push(child);
        pending.extend(child.children());
    }
    all
}

/// The rules of D121 and D122 on one field: `fields` only on a group or repeater, which has 1
/// to 50 uniquely named children of allowed types without the refused keys, at most three
/// levels deep; a repeater's row bounds; no repeater inside a repeater; and an editable
/// repeater without a readonly, disabled or `visible: false` descendant.
pub(crate) fn field_problem(field: &Field) -> Option<String> {
    if !field.is_nested() {
        return field
            .fields
            .is_some()
            .then(|| "`fields` belongs to a `group` or `repeater` field (D121)".to_owned());
    }
    if let Some(key) = refused_container_key(field) {
        return Some(format!("a {} has no `{key}` (D121)", field.field_type));
    }
    let children = field.children();
    if children.is_empty() || children.len() > MAX_NESTED_FIELDS {
        return Some(format!(
            "a {} has 1 to {MAX_NESTED_FIELDS} fields, not {} (D121)",
            field.field_type,
            children.len()
        ));
    }
    let mut names: Vec<&str> = Vec::new();
    for child in children {
        if names.contains(&child.name.as_str()) {
            return Some(format!(
                "two children are named `{}` (D121)",
                child.name.escape_debug()
            ));
        }
        names.push(&child.name);
        if !allowed_child(child.field_type) {
            return Some(format!(
                "child `{}` is a {}, which a group or repeater does not hold (D121)",
                child.name, child.field_type
            ));
        }
        // A secret-looking child would need a mask, which nested fields never carry (XIT-154).
        if child.is_secret_name() {
            return Some(format!(
                "child `{}` looks like a secret, and nested fields are never masked: leave it \
                 out or mark it `.not_secret()` (XIT-154, D121)",
                child.name
            ));
        }
        if let Some(what) = refused_child_key(child) {
            return Some(format!(
                "child `{}` carries {what}, which a group or repeater does not hold (D121)",
                child.name
            ));
        }
        // Every declared child, sent or not, so a broken hidden one fails for every actor.
        if let Some(problem) = child.problem() {
            return Some(problem);
        }
    }
    if depth(field) > MAX_NESTED_DEPTH {
        return Some(format!(
            "groups and repeaters nest at most {MAX_NESTED_DEPTH} levels (D121)"
        ));
    }
    match field.field_type {
        FieldType::Repeater => {
            let bounds = [("min", &field.min, 0), ("max", &field.max, 1)];
            for (key, bound, least) in bounds {
                if let Some(bound) = bound
                    && !row_bound(Some(bound))
                        .is_some_and(|rows| (least..=MAX_REPEATER_ROWS).contains(&rows))
                {
                    return Some(format!(
                        "a repeater's `{key}` is a whole number of rows from {least} to \
                         {MAX_REPEATER_ROWS} (D122)"
                    ));
                }
            }
            if field
                .add_label
                .as_ref()
                .is_some_and(|label| !(1..=64).contains(&label.chars().count()))
            {
                return Some("a repeater's `addLabel` has 1 to 64 characters (D122)".to_owned());
            }
            let (min, max) = field.row_bounds();
            if min > max {
                return Some(format!(
                    "a repeater's `min` {min} is above its `max` {max} (D122)"
                ));
            }
            if descendants(field)
                .iter()
                .any(|child| child.field_type == FieldType::Repeater)
            {
                return Some("no repeater inside a repeater (D122)".to_owned());
            }
            if !locked_itself(field)
                && let Some(child) = descendants(field).into_iter().find(|child| {
                    child.readonly == Some(true)
                        || child.disabled == Some(true)
                        || child.visible == Some(false)
                })
            {
                return Some(format!(
                    "an editable repeater has no readonly, disabled or invisible child; `{}` is \
                     one: send the repeater readonly (D122)",
                    child.name
                ));
            }
        }
        _ => {
            if field.min.is_some() || field.max.is_some() || field.sortable.is_some() {
                return Some("`min`, `max` and `sortable` are not group keys (D121)".to_owned());
            }
        }
    }
    None
}

/// `serialize_with` for `fields`: children the actor may not see are left out, an unresolved
/// permission fails.
#[allow(clippy::ref_option)]
pub(crate) fn visible_children<S: Serializer>(
    fields: &Option<Vec<Field>>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    crate::access::visible(fields.as_deref().unwrap_or_default(), serializer)
}

/// Whether a declared child is not sent to this actor or not editable by them: a gate that is
/// not granted (or unresolved), `visible: false`, readonly or disabled, at any level.
fn locked(child: &Field) -> bool {
    use crate::access::Gated;

    !matches!(child.gate().check(), Ok(true))
        || child.visible == Some(false)
        || child.readonly == Some(true)
        || child.disabled == Some(true)
}

/// Whether a repeater is locked as declared: readonly or disabled itself.
fn locked_itself(field: &Field) -> bool {
    field.readonly == Some(true) || field.disabled == Some(true)
}

/// D122 item 3: `field` as sent to this actor: a repeater with a declared descendant the actor
/// may not see or edit (a gate not granted, `visible: false`, readonly, disabled, at any level)
/// goes out readonly, so a save never drops values the actor cannot see. Children not sent are
/// left out at every level. `None` when no child is left to send; an error while a child's
/// permission is unresolved.
pub(crate) fn settle(field: &Field) -> Result<Option<Field>, crate::UnresolvedPermission> {
    use crate::access::Gated;

    if !field.is_nested() {
        return Ok(Some(field.clone()));
    }
    let mut children = Vec::new();
    for child in field.children() {
        if !child.gate().check()? {
            continue;
        }
        if let Some(child) = settle(child)? {
            children.push(child);
        }
    }
    if children.is_empty() {
        return Ok(None);
    }
    let partial = field.field_type == FieldType::Repeater
        && !locked_itself(field)
        && descendants(field).into_iter().any(locked);
    let mut field = field.clone();
    field.fields = Some(children);
    if partial {
        field.readonly = Some(true);
    }
    Ok(Some(field))
}

/// Whether some child of a group or repeater is sent to this actor, at some level.
fn sends_a_child(field: &Field) -> bool {
    field
        .children()
        .iter()
        .any(|child| child.is_visible() && (!child.is_nested() || sends_a_child(child)))
}

/// Whether a group or repeater stays editable as sent to this actor ([`settle`]): `true` for
/// any other field.
pub(crate) fn editable_as_sent(field: &Field) -> bool {
    match field.field_type {
        FieldType::Group => sends_a_child(field),
        FieldType::Repeater => sends_a_child(field) && !descendants(field).into_iter().any(locked),
        _ => true,
    }
}

/// Whether a group or repeater is sent at all to this actor (some child left); `true` for any
/// other field.
pub(crate) fn sent_at_all(field: &Field) -> bool {
    !field.is_nested() || sends_a_child(field)
}

/// `value` of `field` with only what this actor is sent, at every level; `None` when the field
/// is not sent ([`settle`]) or a permission is unresolved.
pub(crate) fn visible_value(field: &Field, value: &Value) -> Option<Value> {
    if !field.is_nested() {
        return Some(value.clone());
    }
    let settled = settle(field).ok().flatten()?;
    Some(sent_value(&settled, value))
}

/// D121 item 4: a value for `field` (as declared) whose shape fits it: an object for a group,
/// a list of at most `max` row objects for a repeater, keyed by template names only. `None`
/// when it fits.
pub(crate) fn value_problem(field: &Field, value: &Value) -> Option<String> {
    let keys_fit = |object: &Map<String, Value>| -> Option<String> {
        for (name, value) in object {
            let Some(child) = field.children().iter().find(|child| child.name == *name) else {
                return Some(format!(
                    "`{}` carries `{}`, which is none of its fields",
                    field.name,
                    name.escape_debug()
                ));
            };
            if child.is_nested()
                && let Some(problem) = value_problem(child, value)
            {
                return Some(problem);
            }
        }
        None
    };
    match (field.field_type, value) {
        (_, Value::Null) => None,
        (FieldType::Group, Value::Object(object)) => keys_fit(object),
        (FieldType::Group, _) => Some(format!("the value of group `{}` is an object", field.name)),
        (FieldType::Repeater, Value::Array(rows)) => {
            let (_, max) = field.row_bounds();
            if rows.len() > max as usize {
                return Some(format!(
                    "the value of repeater `{}` has more than {max} rows",
                    field.name
                ));
            }
            rows.iter().find_map(|row| match row {
                Value::Object(object) => keys_fit(object),
                _ => Some(format!(
                    "a row of repeater `{}` is not an object",
                    field.name
                )),
            })
        }
        (FieldType::Repeater, _) => {
            Some(format!("the value of repeater `{}` is a list", field.name))
        }
        _ => None,
    }
}

/// `value` of `field` as sent: keys of children that are not sent are left out, at every
/// level (§6a per child, D121 item 4).
pub(crate) fn sent_value(field: &Field, value: &Value) -> Value {
    let strip = |object: &Map<String, Value>| -> Value {
        Value::Object(
            object
                .iter()
                .filter_map(|(name, value)| {
                    let child = field.children().iter().find(|child| child.name == *name)?;
                    Some((name.clone(), sent_value(child, value)))
                })
                .collect(),
        )
    };
    match (field.field_type, value) {
        (FieldType::Group, Value::Object(object)) => strip(object),
        (FieldType::Repeater, Value::Array(rows)) => Value::Array(
            rows.iter()
                .map(|row| match row {
                    Value::Object(object) => strip(object),
                    other => other.clone(),
                })
                .collect(),
        ),
        _ => value.clone(),
    }
}

/// D121 item 5: the value a save writes for a written group or repeater: a group takes each
/// written child's sent value (its stored value when not sent) and keeps the stored value of
/// every other child; a repeater takes the sent list whole, each row keyed by template names
/// only (an editable repeater has only written children).
pub(crate) fn saved_value(field: &Field, sent: &Value, stored: Option<&Value>) -> Value {
    let empty = Map::new();
    match (field.field_type, sent) {
        // A group sent as anything but an object changes no child: every child keeps its stored
        // value (`nested_errors` reports the shape).
        (FieldType::Group, sent) => {
            let sent = match sent {
                Value::Object(sent) => sent,
                _ => &empty,
            };
            let stored = match stored {
                Some(Value::Object(stored)) => Some(stored),
                _ => None,
            };
            let mut merged = Map::new();
            for child in field.children() {
                let stored_child = stored.and_then(|stored| stored.get(&child.name));
                let value = match sent.get(&child.name).filter(|_| writes(child)) {
                    Some(sent) => Some(saved_value(child, sent, stored_child)),
                    None => stored_child.cloned(),
                };
                if let Some(value) = value {
                    merged.insert(child.name.clone(), value);
                }
            }
            Value::Object(merged)
        }
        (FieldType::Repeater, Value::Array(rows)) => Value::Array(
            rows.iter()
                .map(|row| match row {
                    Value::Object(row) => Value::Object(
                        field
                            .children()
                            .iter()
                            .filter_map(|child| {
                                let value = row.get(&child.name)?;
                                Some((child.name.clone(), saved_value(child, value, None)))
                            })
                            .collect(),
                    ),
                    other => other.clone(),
                })
                .collect(),
        ),
        _ => match (sent, stored, &field.translatable) {
            // D71: a translatable child merges its listed locales over the stored ones.
            (Value::Object(sent), stored, Some(Some(locales))) => {
                let mut merged = match stored {
                    Some(Value::Object(stored)) => stored.clone(),
                    _ => Map::new(),
                };
                for (locale, value) in sent.iter().filter(|(locale, _)| locales.contains(locale)) {
                    merged.insert(locale.clone(), value.clone());
                }
                Value::Object(merged)
            }
            _ => sent.clone(),
        },
    }
}
