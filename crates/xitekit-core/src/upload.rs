//! Uploads of `file` and `media_gallery` fields (D69): the answer of
//! `POST {endpoint}/upload/{name}` ([`UploadResponse`]), the field value ([`FileValue`],
//! [`FileItem`]) and the reading of a sent value on save ([`sent_files`]).
//!
//! The token store (issue, resolve, single-use consume) needs the session and storage, so it
//! lives in the adapter (`xitekit_laravel_rust::receive_upload` and friends).

use std::collections::BTreeSet;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::{Field, FieldType, Key, ValidationError};

/// Most items of a list value, whatever `maxFiles` says (D69 item 6).
pub const MAX_FILE_ITEMS: usize = 1000;

/// The message of a malformed item, or an `{id}` that is not one of the field's media.
pub const FILE_ITEM_MESSAGE: &str = "This file is not one of the field's files.";

/// The message of a list with more items than `maxFiles` (or [`MAX_FILE_ITEMS`]).
pub const TOO_MANY_FILES_MESSAGE: &str = "Too many files.";

/// The message of a list that names one file twice.
pub const REPEATED_FILE_MESSAGE: &str = "A file is listed twice.";

/// The message of a value of the wrong shape: a list for a single file, `null` or one item
/// for a list.
pub const FILE_VALUE_MESSAGE: &str = "The files sent are not valid.";

/// The message of a `required` upload field without a file.
pub const FILE_REQUIRED_MESSAGE: &str = "Add a file.";

/// Whether `token` is an `upload.schema.json#/$defs/token`: 22 to 256 characters of
/// `[A-Za-z0-9._~-]`.
#[must_use]
pub fn is_upload_token(token: &str) -> bool {
    (22..=256).contains(&token.len())
        && token
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'~' | b'-'))
}

/// Whether `name` is an `upload.schema.json#/$defs/fileName`: 1 to 255 characters, no `/`,
/// `\`, control character or leading dot.
#[must_use]
pub fn is_upload_file_name(name: &str) -> bool {
    (1..=255).contains(&name.chars().count())
        && !name.starts_with('.')
        && !name
            .chars()
            .any(|c| matches!(c, '/' | '\\') || c.is_ascii_control())
}

/// The display name of an upload from the name the client sent: the part after the last `/`
/// or `\`, without control characters and leading dots, cut to 255 characters; `None` when
/// nothing is left. It is for display only, never a storage path.
///
/// ```
/// use xitekit_core::upload_file_name;
///
/// assert_eq!(upload_file_name("C:\\photos\\cat.png").as_deref(), Some("cat.png"));
/// assert_eq!(upload_file_name("../.env").as_deref(), Some("env"));
/// assert_eq!(upload_file_name(".."), None);
/// ```
#[must_use]
pub fn upload_file_name(client: &str) -> Option<String> {
    let base = client.rsplit(['/', '\\']).next().unwrap_or_default();
    let clean: String = base
        .chars()
        .filter(|c| !c.is_ascii_control())
        .skip_while(|c| *c == '.')
        .take(255)
        .collect();
    is_upload_file_name(&clean).then_some(clean)
}

/// Whether `mime` is the `mime` of an [`UploadResponse`]: a lowercase `type/subtype` of at most
/// 255 characters.
#[must_use]
pub fn is_upload_mime(mime: &str) -> bool {
    let Some((kind, subtype)) = mime.split_once('/') else {
        return false;
    };
    mime.len() <= 255
        && !kind.is_empty()
        && kind.bytes().all(|byte| byte.is_ascii_lowercase())
        && !subtype.is_empty()
        && subtype.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'.' | b'+' | b'-')
        })
}

/// The answer (`201`) of `POST {endpoint}/upload/{name}` (`upload.schema.json`, D69 item 4).
/// It never carries a URL of the temporary file. `Debug` leaves the token out; a body that
/// breaks the schema fails to serialize and to deserialize.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self", rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct UploadResponse {
    /// The upload's handle, sent back in the field value as `{token}`.
    pub token: String,
    /// The base name, for display.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The type detected from the content.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mime: Option<String>,
    /// Bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
}

impl UploadResponse {
    /// The answer for `token`.
    pub fn new(token: impl Into<String>) -> Self {
        Self {
            token: token.into(),
            name: None,
            mime: None,
            size: None,
        }
    }

    /// The display name ([`upload_file_name`] makes one from the client's name).
    #[must_use]
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// The detected type, such as `image/png`.
    #[must_use]
    pub fn mime(mut self, mime: impl Into<String>) -> Self {
        self.mime = Some(mime.into());
        self
    }

    /// The size in bytes.
    #[must_use]
    pub fn size(mut self, size: u64) -> Self {
        self.size = Some(size);
        self
    }

    /// Why this answer breaks `upload.schema.json`, if it does. The message never quotes the
    /// token.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        if !is_upload_token(&self.token) {
            return Some("an upload token has 22 to 256 characters of [A-Za-z0-9._~-]".into());
        }
        if let Some(name) = self.name.as_ref().filter(|name| !is_upload_file_name(name)) {
            return Some(format!(
                "upload `name` `{}` is not a base name",
                name.escape_debug()
            ));
        }
        if let Some(mime) = self.mime.as_ref().filter(|mime| !is_upload_mime(mime)) {
            return Some(format!(
                "upload `mime` `{}` is not a lowercase type/subtype",
                mime.escape_debug()
            ));
        }
        if self
            .size
            .is_some_and(|size| size > crate::number::MAX_SAFE_INTEGER.unsigned_abs())
        {
            return Some("upload `size` is above 2^53 - 1".into());
        }
        None
    }
}

impl std::fmt::Debug for UploadResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UploadResponse")
            .field("token", &"<redacted>")
            .field("name", &self.name)
            .field("mime", &self.mime)
            .field("size", &self.size)
            .finish()
    }
}

impl Serialize for UploadResponse {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(problem) = self.problem() {
            return Err(serde::ser::Error::custom(problem));
        }
        UploadResponse::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for UploadResponse {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let response = UploadResponse::deserialize(deserializer)?;
        match response.problem() {
            Some(problem) => Err(serde::de::Error::custom(problem)),
            None => Ok(response),
        }
    }
}

/// An upload handle (`upload.schema.json#/$defs/token`), checked when built from the wire.
/// `Debug` leaves it out.
#[derive(Clone, PartialEq, Eq, Hash, Serialize)]
#[serde(transparent)]
pub struct UploadToken(String);

impl UploadToken {
    /// The token, if it has the schema's shape.
    #[must_use]
    pub fn new(token: impl Into<String>) -> Option<Self> {
        let token = token.into();
        is_upload_token(&token).then_some(Self(token))
    }

    /// The token text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for UploadToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("UploadToken(<redacted>)")
    }
}

impl<'de> Deserialize<'de> for UploadToken {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let token = String::deserialize(deserializer)?;
        Self::new(token).ok_or_else(|| {
            serde::de::Error::custom("an upload token has 22 to 256 characters of [A-Za-z0-9._~-]")
        })
    }
}

/// One item of a `file` or `media_gallery` value (`upload.schema.json#/$defs/item`): `{id}`
/// keeps a stored media, `{token}` attaches a new upload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum FileItem {
    /// `{id}`: one of the field's `existing` media stays attached.
    Kept(KeptMedia),
    /// `{token}`: a new upload.
    New(NewUpload),
}

impl FileItem {
    /// `{id}`.
    pub fn kept(id: impl Into<Key>) -> Self {
        Self::Kept(KeptMedia { id: id.into() })
    }

    /// `{token}`.
    #[must_use]
    pub fn new_upload(token: UploadToken) -> Self {
        Self::New(NewUpload { token })
    }
}

/// `{id}` of [`FileItem`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeptMedia {
    /// The media id.
    pub id: Key,
}

/// `{token}` of [`FileItem`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewUpload {
    /// The upload's handle.
    pub token: UploadToken,
}

/// The value of a `file` or `media_gallery` field (`upload.schema.json#/$defs/value`) as a
/// server sends it in `values[name]`: `null`, one item, or a list without repeats of at most
/// [`MAX_FILE_ITEMS`]. To read a value a client sent, use [`sent_files`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileValue {
    /// `null`: a single file without a file.
    Null,
    /// One item: a single file.
    One(FileItem),
    /// A list (`file` with `multiple`, `media_gallery`), in the user's order.
    List(Vec<FileItem>),
}

impl FileValue {
    /// A list of the `existing` ids of `field`, the value a client starts from (D69 item 7),
    /// or `null` / the one id for a single file.
    #[must_use]
    pub fn existing(field: &Field) -> Self {
        let kept = field
            .existing
            .iter()
            .flatten()
            .map(|media| FileItem::kept(media.id.clone()));
        if is_list(field) {
            Self::List(kept.collect())
        } else {
            kept.take(1).next().map_or(Self::Null, Self::One)
        }
    }

    /// Why this value breaks the schema, if it does: a repeated item or more than
    /// [`MAX_FILE_ITEMS`].
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        let Self::List(items) = self else {
            return None;
        };
        if items.len() > MAX_FILE_ITEMS {
            return Some(format!("a file value has at most {MAX_FILE_ITEMS} items"));
        }
        let mut seen = BTreeSet::new();
        items
            .iter()
            .any(|item| !seen.insert(item_identity(item)))
            .then(|| "a file value lists an item twice".into())
    }
}

impl Serialize for FileValue {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(problem) = self.problem() {
            return Err(serde::ser::Error::custom(problem));
        }
        match self {
            Self::Null => serializer.serialize_unit(),
            Self::One(item) => item.serialize(serializer),
            Self::List(items) => items.serialize(serializer),
        }
    }
}

/// Why `values[field.name]` of an upload field may not be sent (D69 items 6, 7 and 9), if it
/// may not: `null` or one item for a single file, `null` or a list (never one bare item) of
/// at most `maxFiles` and 1000 items for a `multiple` file or a gallery; each item exactly
/// `{id}` naming one of the field's `existing` media, or `{token}` of the token shape (a server
/// MAY keep the uploads on the `303` of a failed submit, item 9); no item twice. `None` for
/// other fields and for a field without a value.
pub(crate) fn value_problem(
    field: &Field,
    values: &serde_json::Map<String, serde_json::Value>,
) -> Option<&'static str> {
    if !matches!(field.field_type, FieldType::File | FieldType::MediaGallery) {
        return None;
    }
    let value = values.get(&field.name)?;
    let list = field.multiple == Some(true) || field.field_type == FieldType::MediaGallery;
    let items: Vec<&serde_json::Value> = match value {
        serde_json::Value::Null => return None,
        serde_json::Value::Array(items) if list => items.iter().collect(),
        serde_json::Value::Array(_) => return Some("is a list, but the field takes one file"),
        _ if list => return Some("is one item, but the field takes a list"),
        item => vec![item],
    };
    let cap = field
        .max_files
        .and_then(|max| usize::try_from(max).ok())
        .unwrap_or(1000)
        .min(1000);
    if items.len() > cap {
        return Some("has more items than the field takes");
    }
    let existing: BTreeSet<String> = field
        .existing
        .iter()
        .flatten()
        .map(|media| key_text(&media.id))
        .collect();
    let mut seen = BTreeSet::new();
    for item in items {
        let Some((name, inner)) = item
            .as_object()
            .filter(|object| object.len() == 1)
            .and_then(|object| object.iter().next())
        else {
            return Some("holds an item that is not exactly `{id}` or `{token}`");
        };
        let identity = match name.as_str() {
            "id" => {
                let Ok(id) = serde_json::from_value::<Key>(inner.clone()) else {
                    return Some("names an id outside `existing`");
                };
                let id = key_text(&id);
                if !existing.contains(&id) {
                    return Some("names an id outside `existing`");
                }
                format!("id:{id}")
            }
            "token" => match inner.as_str() {
                Some(token) if is_upload_token(token) => format!("token:{token}"),
                _ => return Some("holds a malformed upload token"),
            },
            _ => return Some("holds an item that is not exactly `{id}` or `{token}`"),
        };
        if !seen.insert(identity) {
            return Some("lists an item twice");
        }
    }
    None
}

impl<'de> Deserialize<'de> for FileValue {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Wire {
            Null(()),
            One(FileItem),
            List(Vec<FileItem>),
        }
        let value = match Wire::deserialize(deserializer)? {
            Wire::Null(()) => Self::Null,
            Wire::One(item) => Self::One(item),
            Wire::List(items) => Self::List(items),
        };
        match value.problem() {
            Some(problem) => Err(serde::de::Error::custom(problem)),
            None => Ok(value),
        }
    }
}

/// Identical JSON is the same item; so is the same media id sent as a number or a string.
fn item_identity(item: &FileItem) -> (bool, String) {
    match item {
        FileItem::Kept(kept) => (false, key_text(&kept.id)),
        FileItem::New(new) => (true, new.token.as_str().to_owned()),
    }
}

fn key_text(key: &Key) -> String {
    match key {
        Key::Int(int) => int.get().to_string(),
        Key::Str(text) => text.clone(),
    }
}

fn is_list(field: &Field) -> bool {
    field.field_type == FieldType::MediaGallery || field.multiple == Some(true)
}

/// What a save sent for an upload field ([`sent_files`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SentFiles {
    /// Leave the stored media as they are: the field is absent from the sent values, or
    /// `readonly`, `disabled` or not sent to the actor (D69 items 8, 10).
    Untouched,
    /// The media the field holds after the save, in the user's order: kept ids, and tokens
    /// still to resolve. Every stored media whose id is not listed is detached.
    Items(Vec<SentFile>),
}

/// One item of a sent value, with the error key it answers under.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SentFile {
    /// The error key of this item: `name.index` for a list, `name` for a single file.
    pub key: String,
    /// The item.
    pub item: SentItem,
}

/// A sent item. A token is kept as sent, even malformed: resolving it gives the same refusal
/// as an unknown one (D69 item 8), never an earlier error.
#[derive(Clone, PartialEq, Eq)]
pub enum SentItem {
    /// `{id}`, one of the field's `existing` media, as `existing` names it (`{"id": "7"}`
    /// comes back as the stored `7`).
    Kept(Key),
    /// `{token}`, as sent. `Debug` leaves it out.
    New(String),
}

impl std::fmt::Debug for SentItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Kept(key) => f.debug_tuple("Kept").field(key).finish(),
            Self::New(_) => f.write_str("New(<redacted>)"),
        }
    }
}

/// Read the value a save sent for the upload field `field` (D69 items 6, 8, 10) out of
/// `values`, the sent values by name. `field` is the field of the form built for this actor
/// and record, so its `existing` lists the record's media of the field: an `{id}` outside
/// it is refused.
///
/// - [`SentFiles::Untouched`] when `values` has no entry for the field, or the field is
///   `readonly`, `disabled`, hidden from the actor or `visible: false`;
/// - a `422` under `name.index` for a malformed item or an unknown id in a list, under `name`
///   for a single file, and under `name` for a list-level problem (`null` or one item for a
///   list, a list for a single file, more than `maxFiles` or [`MAX_FILE_ITEMS`] items, an item
///   listed twice, no file on a `required` field);
/// - otherwise the items, tokens unresolved. Resolve and consume them with the adapter.
///
/// ```
/// use serde_json::json;
/// use xitekit_core::{Field, Media, SentFiles, SentItem, sent_files};
///
/// let field = Field::media_gallery("photos", "photos").existing([Media::new(7, "/m/7.png")]);
/// let values = json!({"photos": [{"id": "7"}, {"token": "a-new-upload-token-of-22"}]});
/// let SentFiles::Items(items) = sent_files(&field, values.as_object().unwrap()).unwrap() else {
///     unreachable!()
/// };
/// assert_eq!(items[0].item, SentItem::Kept(7.into()));
/// assert_eq!(items[1].key, "photos.1");
///
/// let values = json!({"photos": [{"id": 8}]});
/// let error = sent_files(&field, values.as_object().unwrap()).unwrap_err();
/// assert!(error.errors.contains_key("photos.0"));
/// ```
///
/// # Errors
///
/// The `422` body described above.
pub fn sent_files(
    field: &Field,
    values: &serde_json::Map<String, serde_json::Value>,
) -> Result<SentFiles, ValidationError> {
    let name = field.name.as_str();
    let Some(sent) = values.get(name) else {
        return Ok(SentFiles::Untouched);
    };
    if field.readonly == Some(true)
        || field.disabled == Some(true)
        || !field.is_visible()
        || field.visible == Some(false)
    {
        return Ok(SentFiles::Untouched);
    }
    let refuse = |message: &str| {
        Err(crate::validation_error(
            name,
            crate::lang::text(message, &[]),
        ))
    };
    let list = is_list(field);
    let items: Vec<(String, &serde_json::Value)> = match (list, sent) {
        (true, serde_json::Value::Array(items)) => items
            .iter()
            .enumerate()
            .map(|(index, item)| (format!("{name}.{index}"), item))
            .collect(),
        (false, serde_json::Value::Null) => Vec::new(),
        (false, item @ serde_json::Value::Object(_)) => vec![(name.to_owned(), item)],
        _ => return refuse(FILE_VALUE_MESSAGE),
    };
    let most = field
        .max_files
        .and_then(|most| usize::try_from(most).ok())
        .map_or(MAX_FILE_ITEMS, |most| most.min(MAX_FILE_ITEMS));
    if items.len() > most {
        return refuse(TOO_MANY_FILES_MESSAGE);
    }
    let existing: std::collections::BTreeMap<String, &Key> = field
        .existing
        .iter()
        .flatten()
        .map(|media| (key_text(&media.id), &media.id))
        .collect();
    let mut error = ValidationError::new();
    let mut seen = BTreeSet::new();
    let mut repeated = false;
    let mut sent_files = Vec::with_capacity(items.len());
    for (key, item) in items {
        let item = match read_item(item) {
            Some(SentItem::Kept(id)) => existing
                .get(&key_text(&id))
                .map(|stored| SentItem::Kept((*stored).clone())),
            item => item,
        };
        match item {
            Some(item) => {
                let identity = match &item {
                    SentItem::Kept(id) => (false, key_text(id)),
                    SentItem::New(token) => (true, token.clone()),
                };
                repeated |= !seen.insert(identity);
                sent_files.push(SentFile { key, item });
            }
            None => error = error.error(key, crate::lang::text(FILE_ITEM_MESSAGE, &[])),
        }
    }
    if repeated {
        error = error.error(name, crate::lang::text(REPEATED_FILE_MESSAGE, &[]));
    }
    if !error.is_empty() {
        return Err(error);
    }
    if field.required == Some(true) && sent_files.is_empty() {
        return refuse(FILE_REQUIRED_MESSAGE);
    }
    Ok(SentFiles::Items(sent_files))
}

/// `{id}` with a valid key, or `{token}` with any value (a token that is not a string is an
/// unresolvable token, not a malformed item). Anything else is malformed.
fn read_item(item: &serde_json::Value) -> Option<SentItem> {
    let object = item.as_object().filter(|object| object.len() == 1)?;
    if let Some(id) = object.get("id") {
        return serde_json::from_value::<Key>(id.clone())
            .ok()
            .map(SentItem::Kept);
    }
    let token = object.get("token")?;
    Some(SentItem::New(token.as_str().unwrap_or_default().to_owned()))
}
