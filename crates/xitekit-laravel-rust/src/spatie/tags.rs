//! `tags` fields backed by [`spatie_tags`]: the PHP package's `tags` and `taggables` tables,
//! read and written through spatie's [`Tags`] and [`Taggable`].
//!
//! A [`TagsField`] is one namespace (`type`) in one locale. Show the field with
//! [`TagsField::value`] and [`TagsField::suggestions`] (which take a [`TagScope`]: suggestions
//! list existing tag names, which can be other tenants' data, so the default is none); save it with [`TagsField::save`], which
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
//! use xitekit_laravel_rust::spatie::tags::{TagScope, TagsField};
//!
//! let tags = Tags::new("en")?;
//! // One namespace per tenant, so every tag in it is the actor's tenant's.
//! let topics = TagsField::new(&tags).of_type("tenant-7:topics");
//! let post = Taggable::new("App\\Models\\Post", post_id);
//!
//! let field = Field::tags("topics").suggestions(topics.suggestions(TagScope::Namespace, 200).await?);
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
use xitekit_core::{Field, MAX_STRING_LIST_ITEM, Reached};

/// Which existing tags [`TagsField::suggestions`] may offer an actor (XIT-158).
///
/// Suggestions are only one way a tag namespace shows its contents: [`TagsField::save`] matches
/// a typed name or slug against every tag of the namespace, and [`TagsField::value`] then shows
/// the stored spelling. A namespace several tenants write into is therefore an oracle even
/// without suggestions: give each tenant its own namespace (`of_type("tenant-7:topics")`).
#[derive(Debug, Default)]
#[non_exhaustive]
pub enum TagScope<'s, T: TagModel = Tag> {
    /// No suggestions: the default.
    #[default]
    None,
    /// Every tag of the namespace: only for a namespace the actor may read whole, such as a
    /// vocabulary the application curates for everyone, or one namespace per tenant
    /// (`of_type("tenant-7:topics")`).
    Namespace,
    /// The namespace's tags attached to these records, each reached through the actor's scope.
    /// One query per record: pass a bounded list.
    AttachedTo(&'s [Reached<Taggable<'s, T>>]),
}

impl<T: TagModel> Clone for TagScope<'_, T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: TagModel> Copy for TagScope<'_, T> {}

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

    /// The field's value: the names of the model's tags in this namespace, in spatie's global
    /// tag order (spatie keeps no per-model order, as in PHP), each name once. Only names that
    /// are valid D60 labels are shown (trimmed, not empty, at most 255 characters, no control
    /// characters); a tag without such a name in the locale is not shown (no fallback), and
    /// [`save`](Self::save) keeps it attached.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn value(&self, taggable: &Taggable<'_, T>) -> laravel::Result<Value> {
        let attached = taggable.tags_with_type(self.tag_type).get().await?;
        Ok(Value::Array(
            self.labels(&attached)
                .into_iter()
                .map(|name| Value::String(name.to_owned()))
                .collect(),
        ))
    }

    /// Up to `limit` names of existing tags in this namespace that `scope` lets the actor see,
    /// for [`Field::suggestions`]: valid labels, each once. [`TagScope::None`] offers nothing
    /// and reads nothing; [`TagScope::Namespace`] reads the whole namespace in spatie's tag
    /// order, so keep such namespaces small; [`TagScope::AttachedTo`] reads the tags of the
    /// reached records, in their order. With [`Field::only_suggestions`],
    /// [`save`](Self::save) also accepts the names already attached, so a limit below the
    /// namespace size never refuses an unchanged value.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn suggestions(
        &self,
        scope: TagScope<'_, T>,
        limit: usize,
    ) -> laravel::Result<Vec<String>> {
        let existing = match scope {
            TagScope::None => return Ok(vec![]),
            TagScope::Namespace => Tags::<T>::with_type(self.tag_type).get().await?,
            TagScope::AttachedTo(records) => {
                let mut tags = Vec::new();
                for record in records {
                    tags.extend(record.tags_with_type(self.tag_type).get().await?);
                }
                tags
            }
        };
        Ok(self
            .labels(&existing)
            .into_iter()
            .take(limit)
            .map(str::to_owned)
            .collect())
    }

    /// Save the field from the form's `values`, in one transaction: the value is cleaned as D60
    /// says ([`Field::string_list`]; a field with `allowCreate: false` also accepts the names
    /// already attached), then the model's tags of this namespace are replaced. A name matches
    /// an attached tag with that name first, then spatie's lookup (a name or a slug in the
    /// locale), and an unknown name becomes a new tag in the locale. Tags in other namespaces
    /// stay attached, and so do attached tags that [`value`](Self::value) does not show.
    /// Does nothing when the field is absent from `values`, `readonly`, `disabled` or not sent
    /// to the actor. `required` is the application's rule.
    ///
    /// # Errors
    ///
    /// A `422` ([`crate::invalid`]) for a value D60 refuses; a database or spatie error. Nothing
    /// is written then.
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
        // The tag model's connection, as spatie picks it, so spatie's own transactions nest in this one.
        let connection = match T::META.connection {
            Some(name) => db::connection(name),
            None => db::default_connection(),
        }?;
        connection
            .transaction(async |_| {
                let attached = taggable.tags_with_type(self.tag_type).get().await?;
                let shown = self.labels(&attached);
                let names = self
                    .accepting(field, &shown)
                    .string_list(Some(sent))
                    .map_err(|error| crate::invalid(&error))?;
                let unknown: Vec<&str> = names
                    .iter()
                    .map(String::as_str)
                    .filter(|name| !shown.contains(name))
                    .collect();
                let found =
                    Box::pin(self.tags.find_many_or_create(&unknown, self.tag_type)).await?;
                let mut found = found.iter().map(|tag| *T::META.key.get(tag));
                let mut ids = Vec::new();
                for name in &names {
                    if shown.contains(&name.as_str()) {
                        ids.extend(
                            attached
                                .iter()
                                .filter(|tag| self.label(tag) == Some(name.as_str()))
                                .map(|tag| *T::META.key.get(tag)),
                        );
                    } else {
                        ids.extend(found.next());
                    }
                }
                ids.extend(
                    attached
                        .iter()
                        .filter(|tag| self.label(tag).is_none())
                        .map(|tag| *T::META.key.get(tag)),
                );
                let mut seen = BTreeSet::new();
                ids.retain(|id| seen.insert(*id));
                Box::pin(taggable.sync_with_type(&ids, self.tag_type)).await
            })
            .await
    }

    fn accepting(&self, field: &Field, shown: &[&str]) -> Field {
        let mut field = field.clone();
        if field.allow_create == Some(false) {
            field
                .suggestions
                .get_or_insert_default()
                .extend(shown.iter().map(|name| (*name).to_owned()));
        }
        field
    }

    /// The distinct labels of `tags`, in order.
    fn labels<'t>(&self, tags: &'t [T]) -> Vec<&'t str> {
        let mut seen = BTreeSet::new();
        tags.iter()
            .filter_map(|tag| self.label(tag))
            .filter(|name| seen.insert(*name))
            .collect()
    }

    /// The tag's name in the locale when it is a valid D60 label, which a save gives back
    /// unchanged.
    fn label<'t>(&self, tag: &'t T) -> Option<&'t str> {
        let name = T::NAME.get(tag).0.get(self.tags.locale())?.as_str()?;
        (!name.is_empty()
            && name == name.trim()
            && name.chars().count() <= MAX_STRING_LIST_ITEM
            && !name.chars().any(char::is_control))
        .then_some(name)
    }
}
