//! `tags` fields backed by [`spatie_tags`]: the PHP package's `tags` and `taggables` tables,
//! read and written through spatie's [`Tags`] and [`Taggable`].
//!
//! A [`TagsField`] is one namespace (`type`) in one locale. Show the field with
//! [`TagsField::value`] and [`TagsField::suggestions`]; save it with [`TagsField::save`], which
//! cleans the value as D60 says (one `422` with the field's errors) and replaces the model's
//! tags in that namespace:
//!
//! ```no_run
//! # async fn edit(
//! #     form: xitekit_core::Form,
//! #     post_id: i64,
//! #     values: &serde_json::Map<String, serde_json::Value>,
//! # ) -> laravel::Result<()> {
//! use spatie_tags::{Taggable, Tags};
//! use xitekit_core::Field;
//! use xitekit_laravel_rust::spatie::tags::TagsField;
//!
//! let tags = Tags::new("en")?;
//! let topics = TagsField::new(&tags).of_type("topics");
//! let post = Taggable::new("App\\Models\\Post", post_id);
//!
//! let field = Field::tags("topics").suggestions(topics.suggestions(200).await?);
//! let form = form
//!     .field_without_value(field.clone())
//!     .value("topics", topics.value(&post).await?);
//! // On save, with the same field and the sent values:
//! topics.save(&field, values, &post).await?;
//! # Ok(()) }
//! ```
//!
//! The spatie crate turns on laravel-rust's `database` feature without a driver, so the
//! application enables one of laravel-rust's `database-*` features.

use std::collections::BTreeSet;

use laravel::db;
use serde_json::{Map, Value};
use spatie_tags::{Tag, TagModel, Taggable, Tags};
use xitekit_core::Field;

/// The longest suggestion sent (the spec's 255-character label limit).
const MAX_SUGGESTION: usize = 255;

/// A `tags` field over one spatie tag namespace in one locale.
#[derive(Debug, Clone, Copy)]
#[must_use]
pub struct TagsField<'a, T: TagModel = Tag> {
    tags: &'a Tags<T>,
    tag_type: Option<&'a str>,
}

impl<'a, T: TagModel> TagsField<'a, T> {
    /// Untyped tags (`type` is `NULL`), named in `tags`' locale.
    pub fn new(tags: &'a Tags<T>) -> Self {
        Self {
            tags,
            tag_type: None,
        }
    }

    /// Tags of the namespace `tag_type` only.
    pub fn of_type(mut self, tag_type: &'a str) -> Self {
        self.tag_type = Some(tag_type);
        self
    }

    /// The field's value: names of the model's tags in this namespace, in spatie's tag order.
    /// A tag without a name in the locale is left out (no fallback); [`save`](Self::save) keeps
    /// it attached.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn value(&self, taggable: &Taggable<'_, T>) -> laravel::Result<Value> {
        let attached = taggable.tags_with_type(self.tag_type).get().await?;
        Ok(Value::Array(
            attached
                .iter()
                .filter_map(|tag| self.name(tag))
                .map(|name| Value::String(name.to_owned()))
                .collect(),
        ))
    }

    /// Up to `limit` names of existing tags in this namespace, in spatie's tag order, for
    /// [`Field::suggestions`]: unique, not empty, at most 255 characters. A field built with
    /// [`Field::only_suggestions`] accepts only these, so pass a limit that covers the namespace.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn suggestions(&self, limit: usize) -> laravel::Result<Vec<String>> {
        let mut seen = BTreeSet::new();
        Ok(Tags::<T>::with_type(self.tag_type)
            .get()
            .await?
            .iter()
            .filter_map(|tag| self.name(tag))
            .filter(|name| {
                !name.trim().is_empty()
                    && name.chars().count() <= MAX_SUGGESTION
                    && !name.chars().any(char::is_control)
            })
            .filter(|name| seen.insert(name.to_owned()))
            .take(limit)
            .map(str::to_owned)
            .collect())
    }

    /// Save the field from the form's `values`: replace the model's tags in this namespace with
    /// the cleaned names ([`Field::string_list`]), creating unknown tags in this locale (spatie
    /// matches a name or a slug). Tags in other namespaces stay attached, and so do attached
    /// tags of this namespace that have no name in the locale, since the form did not show them.
    /// Does nothing when the field is absent from `values`, `readonly`, `disabled` or not sent
    /// to the actor.
    ///
    /// # Errors
    ///
    /// A `422` ([`crate::invalid`]) for a value D60 refuses; a database or spatie error. The
    /// write is one transaction.
    pub async fn save(
        &self,
        field: &Field,
        values: &Map<String, Value>,
        taggable: &Taggable<'_, T>,
    ) -> laravel::Result<()> {
        let Some(sent) = values.get(&field.name) else {
            return Ok(());
        };
        if field.readonly == Some(true)
            || field.disabled == Some(true)
            || !field.is_visible()
            || field.visible == Some(false)
        {
            return Ok(());
        }
        let names = field
            .string_list(Some(sent))
            .map_err(|error| crate::invalid(&error))?;
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let connection = match T::META.connection {
            Some(name) => db::connection(name),
            None => db::default_connection(),
        }?;
        connection
            .transaction(async |_| {
                let unnamed = taggable
                    .tags_with_type(self.tag_type)
                    .get()
                    .await?
                    .into_iter()
                    .filter(|tag| self.name(tag).is_none())
                    .map(|tag| *T::META.key.get(&tag));
                let resolved = Box::pin(self.tags.find_many_or_create(&names, self.tag_type))
                    .await?
                    .into_iter()
                    .map(|tag| *T::META.key.get(&tag));
                let mut seen = BTreeSet::new();
                let ids: Vec<i64> = resolved
                    .chain(unnamed)
                    .filter(|id| seen.insert(*id))
                    .collect();
                Box::pin(taggable.sync_with_type(&ids, self.tag_type)).await
            })
            .await
    }

    fn name<'t>(&self, tag: &'t T) -> Option<&'t str> {
        T::NAME.get(tag).0.get(self.tags.locale())?.as_str()
    }
}
