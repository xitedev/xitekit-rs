//! [`MediaField`]: a `file` or `media_gallery` field backed by a collection of
//! [`spatie_medialibrary`], with D69 uploads ([`Uploads`](crate::Uploads)) attached on save.
//!
//! Show the collection with [`MediaField::existing`] (the field's `existing`, and the ids its
//! value starts from), then on save:
//!
//! 1. [`Uploads::sent`](crate::Uploads::sent) reads the value, and [`MediaField::check`] checks
//!    each new upload against the collection's rules as the library will: the type detected
//!    from the file's bytes with the same detector (`file-format`), `accepts_file`, the
//!    library's size limit, disallowed and allowed extensions, and the number of files an
//!    `only_keep_latest` / `single_file` collection holds; merge both into the save's one `422`.
//! 2. [`Uploads::consume`](crate::Uploads::consume) takes the uploads.
//! 3. In one `laravel::db::transaction` with the owner's own write, [`MediaField::save`]
//!    detaches every media of the collection the value no longer lists (owner-checked:
//!    `clear_media_collection_except`), attaches the new files and stores the order the user
//!    gave. Only the rows go inside the transaction: the library removes a detached media's
//!    files in its cleanup job, which laravel's queue pushes once the transaction commits, so a
//!    save that rolls back (the owner's write or the save itself failing) keeps them.
//!
//! ```no_run
//! # async fn save(request: &laravel::http::Request, form: &xitekit_core::Form,
//! #     values: &serde_json::Map<String, serde_json::Value>,
//! #     library: &spatie_medialibrary::MediaLibrary) -> laravel::Result<()> {
//! use spatie_medialibrary::ModelRef;
//! use xitekit_core::{Key, Scope};
//! use xitekit_laravel_rust::Uploads;
//! use xitekit_laravel_rust::spatie::media::MediaField;
//!
//! struct Article { id: i64 }
//!
//! /// The articles of the actor's team.
//! struct TeamArticles { team: i64 }
//!
//! impl Scope for TeamArticles {
//!     type Record = Article;
//!     type Error = laravel::Error;
//!     async fn reach(&self, key: &Key) -> laravel::Result<Option<Article>> {
//!         // SELECT id FROM articles WHERE id = ? AND team_id = ?
//!         # let _ = (key, self.team);
//!         Ok(None)
//!     }
//! }
//!
//! // The record reached through the actor's scope, and its media owner derived from it.
//! let article = xitekit_laravel_rust::reach_param(request, "id", &TeamArticles { team: 3 }).await?;
//! let owner = article.map(|article| ModelRef::new("App\\Models\\Article", article.id));
//! let photos = MediaField::new(library, owner.as_ref(), "photos").thumbnail("thumb");
//! let uploads = Uploads::new("42");
//! let files = uploads
//!     .sent(request, form, "photos", values)
//!     .await
//!     .map_err(|error| xitekit_laravel_rust::invalid(&error))?;
//! if let Some(files) = files {
//!     photos.check(&files).await?;
//!     uploads.consume(request, &files).await?;
//!     laravel::db::transaction(async |_| photos.save(&files).await).await?;
//! }
//! # Ok(()) }
//! ```
//!
//! The owner is a [`Reached`] record: reached through the actor's scope (XIT-158), never one
//! named by the request and looked up directly. Derive the [`ModelRef`] from the reached record
//! with [`Reached::map`], and pass it borrowed ([`Reached::as_ref`]). Should the library still refuse a file after
//! [`consume`](crate::Uploads::consume) (a custom file namer, a rule changed in between), the
//! save fails with a `422` under that item and rolls back; the save's tokens are spent, so the
//! user uploads again, and originals already written for earlier items of that save stay on
//! the media disk until `media-library:clean`. Mirror the collection's rules in the field's
//! `accept` and `max_size` so the upload call refuses most files first.
//!
//! The library reads each file into memory (up to its `max_file_size`, 10 MiB by default) to
//! check and to store it.
//!
//! The spatie crate turns on laravel-rust's `database` feature without a driver, so the
//! application enables one of laravel-rust's `database-*` features.

use std::time::Duration;

use spatie_medialibrary::{Error as MediaError, FileInfo, MediaLibrary, ModelRef};
use xitekit_core::{Href, Key, Media, Reached, ValidationError};

use crate::{PendingUpload, ResolvedFile, UPLOAD_SIZE_MESSAGE, UPLOAD_TYPE_MESSAGE};

/// The message of a value with more files than an `only_keep_latest` collection holds.
pub const MEDIA_COUNT_MESSAGE: &str = "Too many files.";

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
    /// The `collection` of `owner`, a record reached through the actor's scope, in `library`.
    /// URLs are the library's public URLs; call [`temporary_urls`](Self::temporary_urls) for a
    /// private disk.
    pub fn new(
        library: &'a MediaLibrary,
        owner: Reached<&'a ModelRef>,
        collection: &'a str,
    ) -> Self {
        Self {
            library,
            owner: owner.into_record(),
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
    ///
    /// These URLs bind no login session, so they do not meet D134 item 5 or D143 item 1 for
    /// media an actor must be allowed to see: put [`SignedMedia`](crate::SignedMedia) URLs in
    /// the payload instead, and stream or redirect with [`MediaRedirect`](crate::MediaRedirect)
    /// on the media route.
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
    /// Database or storage errors, and a URL the spec's `href` check refuses (longer than 2048
    /// characters, which a presigned S3 URL with a session token can be, or an unsafe scheme):
    /// an error rather than a broken link.
    pub async fn existing(&self) -> laravel::Result<Vec<Media>> {
        let mut items = Vec::new();
        for media in self.library.get_media(self.owner, self.collection).await? {
            let url = self.url(&media, "").await?;
            let thumbnail = match self.thumbnail {
                Some(conversion) if media.has_generated_conversion(conversion) => {
                    Some(self.url(&media, conversion).await?)
                }
                // Until the conversion runs, an image shows itself; other files show no picture.
                Some(_) if media.mime_type.starts_with("image/") => Some(url.clone()),
                _ => None,
            };
            let mut item = Media::new(media.id, url);
            item.thumbnail = thumbnail.map(Href::new);
            item.name = Some(media.file_name.clone());
            item.mime =
                Some(media.mime_type.clone()).filter(|mime| xitekit_core::is_upload_mime(mime));
            item.size = Some(media.size);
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
    /// [`consume`](crate::Uploads::consume), reading each temporary file to detect its type as
    /// the library does. Refusals go under the item's key, with [`UPLOAD_TYPE_MESSAGE`],
    /// [`UPLOAD_SIZE_MESSAGE`], or [`MEDIA_COUNT_MESSAGE`] when the value lists more files than
    /// an `only_keep_latest` / `single_file` collection keeps (the library would drop the
    /// oldest ones the user kept).
    ///
    /// # Errors
    ///
    /// The `422` (see [`invalid`](crate::invalid)) for the refused items, or a storage error.
    pub async fn check(&self, files: &[ResolvedFile]) -> laravel::Result<()> {
        let collection = self
            .library
            .registered_collections(self.owner)
            .into_iter()
            .find(|collection| collection.name == self.collection);
        let config = &self.library.config;
        let default_disk = default_disk();
        let mut error = ValidationError::new();
        let mut last_new = None;
        for upload in new_uploads(files) {
            last_new = Some(upload.key());
            if upload.size() > config.max_file_size {
                error = error.error(upload.key(), crate::tr(UPLOAD_SIZE_MESSAGE));
                continue;
            }
            let file_name = upload
                .name()
                .unwrap_or_else(|| upload.path().rsplit('/').next().unwrap_or_default());
            let disk = laravel::storage::disk(upload.disk().unwrap_or(&default_disk))?;
            let bytes = disk
                .get_with_limit(upload.path(), config.max_file_size)
                .await?;
            let head = &bytes[..bytes.len().min(64 * 1024)];
            let format = file_format::FileFormat::from_bytes(head);
            let mime = format.media_type();
            let info = FileInfo {
                file_name,
                mime_type: mime,
                size: bytes.len() as u64,
            };
            let refused = !extension_allowed(config, file_name)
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
            if refused {
                error = error.error(upload.key(), crate::tr(UPLOAD_TYPE_MESSAGE));
            }
        }
        if let (Some(keep), Some(key)) = (
            collection.and_then(|collection| collection.keep_latest),
            last_new,
        ) && files.len() > keep.get()
        {
            error = error.error(key, crate::tr(MEDIA_COUNT_MESSAGE));
        }
        if error.is_empty() {
            Ok(())
        } else {
            Err(crate::invalid(&error))
        }
    }

    /// Make the collection hold exactly `files`, in their order: detach the media of the
    /// collection the value no longer lists, attach each consumed upload (from its temporary
    /// file, under the client's cleaned file name) and store the order when it changed, all in
    /// one transaction. Run it in the owner's write transaction, after [`check`](Self::check)
    /// and [`consume`](crate::Uploads::consume), so the owner's write and the collection commit
    /// together. Detached media lose their files only once the outermost transaction commits;
    /// should laravel's queue then fail to take the cleanup job, the save has committed and
    /// those files stay on the disk.
    ///
    /// # Errors
    ///
    /// A `422` under the item's key when the library still refuses an upload (see the module
    /// docs: the save's tokens are spent and earlier originals of the save stay on the disk);
    /// a server error for a kept id that is not an integer, which [`existing`](Self::existing)
    /// never produces; database and storage errors otherwise. The transaction rolls back, the
    /// media it detached keep their rows and files, and the temporary files stay for
    /// `prune_uploads`. One exception: an error that
    /// `is::<laravel::db::AfterCommitError>()` comes after the commit (when `save` is the
    /// outermost transaction, or from the owner's): the collection has changed, and the cleanup
    /// pushes and temporary-file removals after the failed one were skipped, so those files stay
    /// until `media-library:clean` and `prune_uploads`.
    pub async fn save(
        &self,
        files: &[ResolvedFile],
    ) -> laravel::Result<Vec<spatie_medialibrary::Media>> {
        // Its own transaction (a savepoint inside the owner's on the default connection): called outside one, a refused
        // upload would otherwise leave the media it already detached deleted. Boxed: nested in
        // the owner's transaction the future is too deep for the compiler's layout limit.
        laravel::db::transaction(async |_| Box::pin(self.save_in_transaction(files)).await).await
    }

    async fn save_in_transaction(
        &self,
        files: &[ResolvedFile],
    ) -> laravel::Result<Vec<spatie_medialibrary::Media>> {
        let mut kept = Vec::new();
        for (index, file) in files.iter().enumerate() {
            if let ResolvedFile::Kept(key) = file {
                // `sent` only lets through ids of the field's `existing`, built from integers.
                kept.push(media_id(key).ok_or_else(|| {
                    laravel::Error::msg(format!("kept media id at item {index} is not an integer"))
                })?);
            }
        }
        // Detach first: a collection with `only_keep_latest` trims its oldest media when one
        // is attached, and those must be the ones the user dropped, not ones the user kept.
        self.library
            .clear_media_collection_except(self.owner, self.collection, &kept)
            .await?;
        let default_disk = default_disk();
        let mut ids = Vec::with_capacity(files.len());
        let mut kept = kept.into_iter();
        for file in files {
            match file {
                ResolvedFile::Kept(_) => ids.extend(kept.next()),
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
                            return Err(refused(upload, &crate::tr(UPLOAD_TYPE_MESSAGE)));
                        }
                        Err(MediaError::TooBig { .. }) => {
                            return Err(refused(upload, &crate::tr(UPLOAD_SIZE_MESSAGE)));
                        }
                        Err(error) => return Err(error.into()),
                    }
                }
            }
        }
        let mut media = self.library.get_media(self.owner, self.collection).await?;
        media.sort_by_key(|media| media.order_column);
        let stored: Vec<i64> = media.iter().map(|media| media.id).collect();
        // A kept media removed concurrently is gone; order what is left.
        ids.retain(|id| stored.contains(id));
        if stored != ids && ids.len() > 1 {
            self.library.set_new_order(self.owner, &ids, 1).await?;
            media = self.library.get_media(self.owner, self.collection).await?;
            media.sort_by_key(|media| ids.iter().position(|id| *id == media.id));
        }
        Ok(media)
    }
}

fn default_disk() -> String {
    laravel::config()
        .section::<laravel::config::filesystems::Filesystems>()
        .default
        .clone()
}

/// The library's extension rules (`validate_extension`): no disallowed extension anywhere in
/// the name, and the last one on the allow-list when there is one.
fn extension_allowed(config: &spatie_medialibrary::Config, name: &str) -> bool {
    let parts: Vec<String> = name
        .split('.')
        .skip(1)
        .map(str::to_ascii_lowercase)
        .collect();
    let listed = |list: &[String], part: &str| {
        list.iter()
            .any(|extension| extension.trim_start_matches('.').eq_ignore_ascii_case(part))
    };
    if parts
        .iter()
        .any(|part| listed(&config.disallowed_extensions, part))
    {
        return false;
    }
    match &config.allowed_extensions {
        Some(allowed) if !allowed.is_empty() => {
            parts.last().is_some_and(|part| listed(allowed, part))
        }
        _ => true,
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
