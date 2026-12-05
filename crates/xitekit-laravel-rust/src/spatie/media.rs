//! [`MediaField`]: a `file` or `media_gallery` field backed by a collection of
//! [`spatie_medialibrary`], with D69 uploads ([`Uploads`](crate::Uploads)) attached on save.
//!
//! Show the collection with [`MediaField::existing`] (the field's `existing`, and the ids its
//! value starts from), then on save:
//!
//! 1. [`Uploads::sent`](crate::Uploads::sent) reads the value, and [`MediaField::check`] checks
//!    each new upload against the collection's rules (mime types, `accepts_file`, the library's
//!    size limit and disallowed extensions); merge both into the save's one `422`.
//! 2. [`Uploads::consume`](crate::Uploads::consume) takes the uploads.
//! 3. In one `laravel::db::transaction` with the owner's own write, [`MediaField::save`]
//!    attaches the new files, detaches every media of the collection the value no longer lists
//!    (owner-checked: `clear_media_collection_except`) and stores the order the user gave.
//!
//! ```no_run
//! # async fn save(request: &laravel::http::Request, form: &xitekit_core::Form,
//! #     values: &serde_json::Map<String, serde_json::Value>,
//! #     library: &spatie_medialibrary::MediaLibrary) -> laravel::Result<()> {
//! use spatie_medialibrary::ModelRef;
//! use xitekit_laravel_rust::Uploads;
//! use xitekit_laravel_rust::spatie::media::MediaField;
//!
//! // The record the actor was authorized for.
//! let article = ModelRef::new("App\\Models\\Article", 7);
//! let photos = MediaField::new(library, &article, "photos").thumbnail("thumb");
//! let uploads = Uploads::new("42");
//! let files = uploads
//!     .sent(request, form, "photos", values)
//!     .await
//!     .map_err(|error| xitekit_laravel_rust::invalid(&error))?;
//! if let Some(files) = files {
//!     photos.check(&files).map_err(|error| xitekit_laravel_rust::invalid(&error))?;
//!     uploads.consume(request, &files).await?;
//!     laravel::db::transaction(async |_| photos.save(&files).await).await?;
//! }
//! # Ok(()) }
//! ```
//!
//! The owner ([`ModelRef`]) is the record the actor was authorized for, never one named by the
//! request. [`MediaField::check`] sees the type the client declared; the library detects the
//! type from the bytes when it stores the file, and a file it still refuses after
//! [`consume`](crate::Uploads::consume) fails the save with a `422` under that item, so the
//! user uploads it again. Mirror the collection's rules in the field's `accept` and `max_size`
//! so the upload call refuses most of them first.
//!
//! The spatie crate turns on laravel-rust's `database` feature without a driver, so the
//! application enables one of laravel-rust's `database-*` features.

use std::time::Duration;

use spatie_medialibrary::{Error as MediaError, FileInfo, MediaLibrary, ModelRef};
use xitekit_core::{Href, Key, Media, ValidationError};

use crate::{PendingUpload, ResolvedFile, UPLOAD_SIZE_MESSAGE, UPLOAD_TYPE_MESSAGE};

/// Default lifetime of a temporary URL: it lands in page props and browser history.
pub const TEMPORARY_URL_TTL: Duration = Duration::from_secs(5 * 60);

/// A collection of one owner, shown and saved through a `file` or `media_gallery` field.
#[derive(Clone, Copy)]
pub struct MediaField<'a> {
    library: &'a MediaLibrary,
    owner: &'a ModelRef,
    collection: &'a str,
    thumbnail: Option<&'a str>,
    temporary: Option<Duration>,
}

impl std::fmt::Debug for MediaField<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("MediaField")
            .field("owner", &self.owner)
            .field("collection", &self.collection)
            .field("thumbnail", &self.thumbnail)
            .field("temporary", &self.temporary)
            .finish_non_exhaustive()
    }
}

impl<'a> MediaField<'a> {
    /// The `collection` of `owner` in `library`. URLs are the library's public URLs; call
    /// [`temporary_urls`](Self::temporary_urls) for a private disk.
    pub fn new(library: &'a MediaLibrary, owner: &'a ModelRef, collection: &'a str) -> Self {
        Self {
            library,
            owner,
            collection,
            thumbnail: None,
            temporary: None,
        }
    }

    /// Show the `conversion` as each item's thumbnail once it is generated (conversions run in
    /// jobs); until then the thumbnail is the original.
    #[must_use]
    pub fn thumbnail(mut self, conversion: &'a str) -> Self {
        self.thumbnail = Some(conversion);
        self
    }

    /// Signed temporary URLs that expire after `ttl` (use [`TEMPORARY_URL_TTL`]), for a
    /// collection on a private disk.
    #[must_use]
    pub fn temporary_urls(mut self, ttl: Duration) -> Self {
        self.temporary = Some(ttl);
        self
    }

    /// The collection's media, in order, as field items: id, URL, thumbnail, file name, mime
    /// type and size. Pass them to `Field::existing`; call it only after the actor's view check.
    ///
    /// # Errors
    ///
    /// Database or storage errors, and a URL the spec's `href` refuses (too long, not `https`
    /// or same-origin): an error rather than a broken link.
    pub async fn existing(&self) -> laravel::Result<Vec<Media>> {
        let mut items = Vec::new();
        for media in self.library.get_media(self.owner, self.collection).await? {
            let url = self.url(&media, "").await?;
            let mut item = Media::new(media.id, url);
            item.name = Some(media.file_name.clone());
            item.mime = Some(media.mime_type.clone()).filter(|mime| !mime.is_empty());
            item.size = Some(media.size);
            if let Some(conversion) = self.thumbnail {
                let thumbnail = if media.has_generated_conversion(conversion) {
                    self.url(&media, conversion).await?
                } else {
                    self.url(&media, "").await?
                };
                item.thumbnail = Some(Href::new(thumbnail));
            }
            items.push(item);
        }
        Ok(items)
    }

    async fn url(
        &self,
        media: &spatie_medialibrary::Media,
        conversion: &str,
    ) -> laravel::Result<String> {
        let url = match self.temporary {
            Some(ttl) => {
                let ttl = i64::try_from(ttl.as_secs()).unwrap_or(i64::MAX);
                let expires = laravel::now().timestamp().as_second().saturating_add(ttl);
                let expires = u64::try_from(expires).unwrap_or_default();
                self.library
                    .get_temporary_url(media, conversion, expires)
                    .await?
            }
            None => self.library.get_url(media, conversion).await?,
        };
        Href::parse(&url).map_err(|error| laravel::Error::msg(error.to_string()))?;
        Ok(url)
    }

    /// Check each new upload of `files` against the collection's rules before
    /// [`consume`](crate::Uploads::consume). Refusals go under the item's key, with
    /// [`UPLOAD_TYPE_MESSAGE`] or [`UPLOAD_SIZE_MESSAGE`].
    ///
    /// # Errors
    ///
    /// The `422` body for the refused items.
    pub fn check(&self, files: &[ResolvedFile]) -> Result<(), ValidationError> {
        let collection = self
            .library
            .registered_collections(self.owner)
            .into_iter()
            .find(|collection| collection.name == self.collection);
        let config = &self.library.config;
        let mut error = ValidationError::new();
        for upload in new_uploads(files) {
            let file_name = upload.name().unwrap_or_default();
            let mime = upload.mime().unwrap_or_default();
            let info = FileInfo {
                file_name,
                mime_type: mime,
                size: upload.size(),
            };
            let extension_refused = file_name.split('.').skip(1).any(|part| {
                config
                    .disallowed_extensions
                    .iter()
                    .any(|extension| extension.trim_start_matches('.').eq_ignore_ascii_case(part))
            });
            let type_refused = extension_refused
                || collection.is_some_and(|collection| {
                    (!collection.mime_types.is_empty()
                        && !collection
                            .mime_types
                            .iter()
                            .any(|accepted| accepted == mime))
                        || collection
                            .accepts
                            .as_ref()
                            .is_some_and(|accepts| !accepts(&info))
                });
            if type_refused {
                error = error.error(upload.key(), UPLOAD_TYPE_MESSAGE);
            } else if upload.size() > config.max_file_size {
                error = error.error(upload.key(), UPLOAD_SIZE_MESSAGE);
            }
        }
        if error.is_empty() { Ok(()) } else { Err(error) }
    }

    /// Make the collection hold exactly `files`, in their order: attach each consumed upload
    /// (moved from its temporary file, named after the client's cleaned file name), keep the
    /// listed ids, detach the other media of the collection and store the order. Run it in the
    /// owner's write transaction, after [`consume`](crate::Uploads::consume).
    ///
    /// # Errors
    ///
    /// A `422` under the item's key when the library still refuses an upload, or a kept id
    /// that is not an integer; database and storage errors otherwise. The transaction rolls
    /// back; temporary files stay for `prune_uploads`.
    pub async fn save(
        &self,
        files: &[ResolvedFile],
    ) -> laravel::Result<Vec<spatie_medialibrary::Media>> {
        let default_disk = laravel::config()
            .section::<laravel::config::filesystems::Filesystems>()
            .default
            .clone();
        let mut ids = Vec::with_capacity(files.len());
        for (index, file) in files.iter().enumerate() {
            match file {
                ResolvedFile::Kept(key) => {
                    // `sent` only lets through ids of the field's `existing`, built from integers.
                    let id = media_id(key).ok_or_else(|| {
                        laravel::Error::msg(format!(
                            "kept media id at item {index} is not an integer"
                        ))
                    })?;
                    ids.push(id);
                }
                ResolvedFile::New(upload) => {
                    let disk = upload.disk().unwrap_or(&default_disk);
                    let mut adder = self
                        .library
                        .add_media_from_disk(self.owner, disk, upload.path())
                        .await?;
                    if let Some(name) = upload.name() {
                        adder = adder.using_file_name(name);
                    }
                    match adder.to_media_collection(self.collection, None).await {
                        Ok(media) => ids.push(media.id),
                        Err(MediaError::Rejected(_)) => {
                            return Err(refused(upload, UPLOAD_TYPE_MESSAGE));
                        }
                        Err(MediaError::TooBig { .. }) => {
                            return Err(refused(upload, UPLOAD_SIZE_MESSAGE));
                        }
                        Err(error) => return Err(error.into()),
                    }
                }
            }
        }
        self.library
            .clear_media_collection_except(self.owner, self.collection, &ids)
            .await?;
        // A single-file collection may already have dropped a kept id.
        let left = self.library.get_media(self.owner, self.collection).await?;
        let order: Vec<i64> = ids
            .into_iter()
            .filter(|id| left.iter().any(|media| media.id == *id))
            .collect();
        if order.len() > 1 {
            self.library.set_new_order(self.owner, &order, 1).await?;
        }
        let mut media = self.library.get_media(self.owner, self.collection).await?;
        media.sort_by_key(|media| order.iter().position(|id| *id == media.id));
        Ok(media)
    }
}

fn new_uploads(files: &[ResolvedFile]) -> impl Iterator<Item = &PendingUpload> {
    files.iter().filter_map(|file| match file {
        ResolvedFile::New(upload) => Some(upload),
        ResolvedFile::Kept(_) => None,
    })
}

fn refused(upload: &PendingUpload, message: &str) -> laravel::Error {
    crate::invalid(&xitekit_core::validation_error(upload.key(), message))
}

fn media_id(key: &Key) -> Option<i64> {
    match key {
        Key::Int(id) => Some(id.get()),
        Key::Str(id) => id
            .parse()
            .ok()
            .filter(|_| id.bytes().all(|byte| byte.is_ascii_digit())),
    }
}
