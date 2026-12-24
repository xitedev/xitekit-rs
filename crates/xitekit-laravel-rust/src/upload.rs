//! Uploads of `file` and `media_gallery` fields (D69): `POST {endpoint}/upload/{name}`
//! ([`Uploads::receive`]) stores the file as a temporary upload and answers a token; the save
//! names it in the field value, [`Uploads::sent`] reads and resolves the value, and
//! [`Uploads::consume`] takes the tokens, once, right before the save writes.
//!
//! A token is `{id}.{secret}`: 22 and 43 characters from `laravel::str::random` (the operating
//! system's CSPRNG), so the secret holds about 256 bits. The cache keeps the upload under
//! `xk_upload:{id}` with the SHA-256 of the secret, compared in constant time, and its bindings:
//! actor, login session, form id and field name. The id half shows in cache keys and traces;
//! the secret never does. The login session is a random id kept in the session under one actor,
//! replaced when another actor calls and ended by
//! [`revoke_locked_states`](crate::revoke_locked_states) (call it right after every sign-in,
//! impersonation start or stop and password change, as for D66). Concurrent first uploads of a
//! session agree on one login id through `cache::add`. A token carries no actor, session,
//! record or path in clear, is never logged (`Debug` leaves it out) and never goes into a URL,
//! `Location`, toast or message.
//!
//! Use a server-side session driver (`database`, `redis`): the pending list does not fit a
//! cookie, and a replayed cookie would bring an ended login session back. The pending cap
//! ([`Uploads::max_pending`], [`MAX_PENDING_UPLOADS`] by default) is read and written with the
//! session, without a lock, so parallel uploads can pass it by a few: it bounds abandoned
//! uploads, it is not a quota. A place whose upload is gone from the cache (taken by a save
//! whose session write a parallel upload overwrote) is dropped before counting, so a race
//! never locks the field out.
//!
//! **Single use.** [`Uploads::consume`] removes each upload from the cache; the removal that
//! finds it is the one that owns it (`cache::forget` says whether it removed a live value, in
//! one step on every store), so two concurrent saves cannot both attach a token. When one token
//! of a save is already gone, the uploads that save took are put back and it is refused: a
//! failed save consumes nothing. Pass the files of **every** upload field of the save to one
//! `consume` call, so the all-or-nothing rule covers the whole save. Use a cache shared by every server process (`database`,
//! `redis`): the `memory` store is per process.
//!
//! **Files.** The upload is copied to [`UPLOAD_DIRECTORY`] on the disk you name (the default
//! disk otherwise) under a random name, never one derived from the client's. Use a disk that is
//! not served publicly. After [`Uploads::consume`] the file is yours: move it to the media
//! storage ([`PendingUpload::path`]). Abandoned uploads are reclaimed by [`prune_uploads`];
//! schedule it.
//!
//! Order on an upload (D128): `400` without `X-Xitekit`
//! ([`RequireXitekitHeader`](crate::RequireXitekitHeader)), `404` for a field that is not an
//! upload field of the form built for the actor, `403` without the save ability, for a
//! readonly or disabled field or a guest, `422` for the file, then `201` with `no-store`. An
//! actor who may not load the form at all is refused before [`Uploads::receive`], as its load
//! is.
//!
//! Order on a save: session and CSRF (middleware), ability, the locked state, then
//! [`Uploads::sent`] with the other values' validation (one `422` for all of them), the lock
//! comparison, then [`Uploads::consume`] and the write.

use std::time::Duration;

use laravel::http::{Created, IntoResponse, Request, Response, UploadedFile};
use serde::{Deserialize, Serialize};
use xitekit_core::{Form, Key, SentFile, SentFiles, SentItem, UploadResponse, ValidationError};

/// How long an upload resolves after it is received, in seconds.
pub const UPLOAD_TTL: i64 = 12 * 60 * 60;

/// The default and the most pending (not yet saved) uploads kept per login session, form and
/// field ([`Uploads::max_pending`]); one more is refused with [`UPLOAD_PENDING_MESSAGE`] (D69
/// item 3).
pub const MAX_PENDING_UPLOADS: usize = 20;

/// The directory of temporary uploads on the upload disk.
pub const UPLOAD_DIRECTORY: &str = "xitekit-uploads";

/// The message of every token that does not resolve (D69 item 8, D128): unknown, malformed,
/// expired, used, or bound to another actor, login session, form or field. It is the `en` text
/// of the catalog key `form.validation.upload_invalid`; the body is the same whatever the cause.
pub const UPLOAD_REFUSED_MESSAGE: &str =
    "The uploaded file is no longer available. Upload it again.";

/// The message of an upload request that is not exactly one part `file` holding one file.
pub const UPLOAD_PARTS_MESSAGE: &str = "Send exactly one file.";

/// The message of a file whose type or extension matches no entry of `accept`.
pub const UPLOAD_TYPE_MESSAGE: &str = "This type of file is not accepted.";

/// The message of a file over `maxSize`.
pub const UPLOAD_SIZE_MESSAGE: &str = "The file is too large.";

/// The message of an upload beyond the pending cap ([`Uploads::max_pending`]).
pub const UPLOAD_PENDING_MESSAGE: &str = "Too many files are waiting. Save the form first.";

pub(crate) const SESSION_KEY: &str = "_xk_uploads";
const CACHE_PREFIX: &str = "xk_upload:";
const ID_LENGTH: usize = 22;
const SECRET_LENGTH: usize = 43;
const LOGIN_LENGTH: usize = 40;
const LOGIN_PREFIX: &str = "xk_upload_login:";
/// The actor of a login session ended by [`revoke_locked_states`](crate::revoke_locked_states):
/// no caller has it, so the next call starts a new login session.
const ENDED: &str = "\u{0}ended";

/// Uploads for one actor: the authenticated user's id (`""` for a guest), named with its guard
/// when there are several (`"admin:7"`), as for [`LockScope`](crate::LockScope).
#[derive(Debug, Clone)]
pub struct Uploads {
    actor: String,
    disk: Option<String>,
    guests: bool,
    max_pending: usize,
}

impl Uploads {
    /// Uploads of `actor`, kept on the default disk. A guest (`""`) is refused with `403`
    /// unless [`allow_guests`](Self::allow_guests).
    pub fn new(actor: impl Into<String>) -> Self {
        Self {
            actor: actor.into(),
            disk: None,
            guests: false,
            max_pending: MAX_PENDING_UPLOADS,
        }
    }

    /// Pending uploads kept per login session, form and field (D69 item 3, D154 item 2):
    /// `most`, at most [`MAX_PENDING_UPLOADS`] (the default). Only accepted uploads take a
    /// place; a save that attaches tokens ([`consume`](Self::consume)) frees theirs, a refused
    /// save none; one more is refused with a `422` under the field.
    #[must_use]
    /// `most` is clamped to `1..=MAX_PENDING_UPLOADS`.
    pub fn max_pending(mut self, most: usize) -> Self {
        self.max_pending = most.clamp(1, MAX_PENDING_UPLOADS);
        self
    }

    /// Keep temporary uploads on the configured disk `disk`.
    #[must_use]
    pub fn disk(mut self, disk: impl Into<String>) -> Self {
        self.disk = Some(disk.into());
        self
    }

    /// Accept uploads of a guest (D69 item 2: refused unless the application opts in).
    #[must_use]
    pub fn allow_guests(mut self) -> Self {
        self.guests = true;
        self
    }

    /// `POST {endpoint}/upload/{name}`: check, store and answer one file (D69 items 1–5,
    /// D128). `form` is the form built for this actor (fields the actor may not see are
    /// absent), `may_save` whether the actor holds the form's save ability. The `400` without
    /// `X-Xitekit` comes first ([`RequireXitekitHeader`](crate::RequireXitekitHeader)), then:
    ///
    /// - `404` when `name` is not an upload field of `form`;
    /// - `403` without `may_save`, when the field is `readonly` or `disabled`, or for a guest,
    ///   all after the `404`, and before the body is read or anything stored;
    /// - `422` under `name` when the body is not one part `file` holding one file, the type
    ///   detected from the content (or, for an `.ext` entry, the end of the client's name)
    ///   matches no entry of `accept`, the file is over `maxSize` (exactly `maxSize` passes),
    ///   or the actor already has [`max_pending`](Self::max_pending) pending uploads for the
    ///   field in this login session and form (a refused upload takes no place);
    /// - otherwise `201` with [`UploadResponse`] and `Cache-Control: no-store` exactly: the
    ///   token, the cleaned base name, the detected type, the size.
    ///
    /// ```no_run
    /// use laravel::http::{Request, Response};
    /// use laravel::routing::Params;
    /// use xitekit_core::{Field, Form};
    /// use xitekit_laravel_rust::Uploads;
    /// # async fn may_save_items(_: &Request) -> laravel::Result<bool> { Ok(false) }
    ///
    /// async fn upload(Params(name): Params<String>, request: Request)
    ///     -> laravel::Result<Response> {
    ///     let form = Form::new("item", "/_xk/form/item").field(Field::file("manual", [".pdf"]));
    ///     // The same gate as the save (`request.can(ItemPolicy::update, ())`), never `true`.
    ///     let may_save = may_save_items(&request).await?;
    ///     Uploads::new("7").receive(&request, &form, &name, may_save).await
    /// }
    /// ```
    ///
    /// # Errors
    ///
    /// The refusals above; a server error without the session or when the disk or cache
    /// cannot be written.
    pub async fn receive(
        &self,
        request: &Request,
        form: &Form,
        name: &str,
        may_save: bool,
    ) -> laravel::Result<Response> {
        let Some(field) = form.upload_field(name) else {
            return Err(crate::not_found());
        };
        if !may_save || field.readonly == Some(true) || field.disabled == Some(true) {
            return Err(crate::forbidden());
        }
        if self.actor.is_empty() && !self.guests {
            return Err(crate::forbidden());
        }
        let refuse = |message: &str| crate::invalid(&xitekit_core::validation_error(name, message));
        let file = match request.validate::<UploadPart>().await {
            Ok(UploadPart { file: Some(file) }) => file,
            Ok(UploadPart { file: None })
            | Err(laravel::validation::ValidationError::Invalid(_)) => {
                return Err(refuse(&crate::tr(UPLOAD_PARTS_MESSAGE)));
            }
            Err(laravel::validation::ValidationError::Failed(error)) => return Err(error),
        };
        if !accepts(field.accept.as_deref(), &file) {
            return Err(refuse(&crate::tr(UPLOAD_TYPE_MESSAGE)));
        }
        if field.max_size.is_some_and(|most| file.size() > most) {
            return Err(refuse(&crate::tr(UPLOAD_SIZE_MESSAGE)));
        }

        let session = request.session()?;
        let mut login = login(session, &self.actor).await;
        let now = now();
        let scope = scope(&form.id, name);
        login.pending.retain(|pending| pending.expires > now);
        // A place whose upload a save already took (its session write lost to this one's)
        // is free.
        let mut live = Vec::with_capacity(login.pending.len());
        for pending in std::mem::take(&mut login.pending) {
            let taken = pending.scope == scope
                && matches!(
                    laravel::cache::get::<Stored>(&cache_key(&pending.id)).await,
                    Ok(None)
                );
            if !taken {
                live.push(pending);
            }
        }
        login.pending = live;
        if login
            .pending
            .iter()
            .filter(|pending| pending.scope == scope)
            .count()
            >= self.max_pending
        {
            session.put(SESSION_KEY, &login);
            return Err(refuse(&crate::tr(UPLOAD_PENDING_MESSAGE)));
        }

        let store = file.store(UPLOAD_DIRECTORY);
        let path = match &self.disk {
            Some(disk) => store.disk(disk.clone()).await?,
            None => store.await?,
        };
        let id = laravel::str::random(ID_LENGTH);
        let secret = laravel::str::random(SECRET_LENGTH);
        let expires = now + UPLOAD_TTL;
        let stored = Stored {
            secret: digest(&secret),
            actor: self.actor.clone(),
            login: login.id.clone(),
            form: form.id.clone(),
            field: name.to_owned(),
            disk: self.disk.clone(),
            path,
            name: xitekit_core::upload_file_name(file.client_name()),
            mime: file.content_type().map(str::to_owned),
            size: file.size(),
            expires,
        };
        laravel::cache::put(&cache_key(&id), &stored, ttl(UPLOAD_TTL)).await?;
        login.pending.push(Pending {
            scope,
            id: id.clone(),
            expires,
        });
        session.put(SESSION_KEY, &login);

        let mut answer = UploadResponse::new(format!("{id}.{secret}")).size(stored.size);
        if let Some(name) = stored.name {
            answer = answer.name(name);
        }
        if let Some(mime) = stored
            .mime
            .filter(|mime| xitekit_core::is_upload_mime(mime))
        {
            answer = answer.mime(mime);
        }
        // The token is a credential of this login session: no cache keeps it (D128 item 2).
        Ok(crate::two_factor::no_store(Created(answer).into_response()))
    }

    /// Read what a save sent for the upload field `name` of `form` (the form built for this
    /// actor and record) out of `values`, and resolve its tokens without consuming them
    /// (D69 item 8). `None` when the value leaves the media untouched: the field is not an
    /// upload field sent to the actor, is absent from `values`, or is `readonly` or `disabled`.
    ///
    /// The items come back in the sent order: [`ResolvedFile::Kept`] ids stay attached,
    /// [`ResolvedFile::New`] uploads are attached once [`consume`](Self::consume)d, and every
    /// stored media of the field whose id is not listed is detached. A token that does not
    /// resolve is refused under its item's key with [`UPLOAD_REFUSED_MESSAGE`], every one
    /// looked up whatever the others give.
    ///
    /// # Errors
    ///
    /// The `422` body: the shape errors of [`xitekit_core::sent_files`] and the unresolved
    /// tokens; merge it with the other values' errors and answer it with
    /// [`invalid`](crate::invalid). A session or cache failure counts as an unresolved token.
    pub async fn sent(
        &self,
        request: &Request,
        form: &Form,
        name: &str,
        values: &serde_json::Map<String, serde_json::Value>,
    ) -> Result<Option<Vec<ResolvedFile>>, ValidationError> {
        let Some(field) = form.upload_field(name) else {
            return Ok(None);
        };
        let SentFiles::Items(items) = xitekit_core::sent_files(field, values)? else {
            return Ok(None);
        };
        self.resolve(request, &form.id, name, items).await.map(Some)
    }

    async fn resolve(
        &self,
        request: &Request,
        form: &str,
        field: &str,
        items: Vec<SentFile>,
    ) -> Result<Vec<ResolvedFile>, ValidationError> {
        let login = request
            .session()
            .ok()
            .and_then(|session| session.get::<Login>(SESSION_KEY))
            .filter(|login| login.actor == self.actor);
        let now = now();
        let mut error = ValidationError::new();
        let mut resolved = Vec::with_capacity(items.len());
        for SentFile { key, item } in items {
            match item {
                SentItem::Kept(id) => resolved.push(ResolvedFile::Kept(id)),
                SentItem::New(token) => {
                    let (id, secret) = token
                        .split_once('.')
                        .filter(|_| xitekit_core::is_upload_token(&token))
                        .unwrap_or(("-", ""));
                    let secret = digest(secret);
                    let stored = laravel::cache::get::<Stored>(&cache_key(id))
                        .await
                        .ok()
                        .flatten();
                    let found = stored.filter(|stored| {
                        let same = constant_time_eq(stored.secret.as_bytes(), secret.as_bytes());
                        let bound = login.as_ref().is_some_and(|login| login.id == stored.login)
                            & (stored.actor == self.actor)
                            & (stored.form == form)
                            & (stored.field == field)
                            & (stored.expires > now);
                        same & bound
                    });
                    match found {
                        Some(stored) => resolved.push(ResolvedFile::New(PendingUpload {
                            key,
                            id: id.to_owned(),
                            stored: Box::new(stored),
                        })),
                        None => error = error.error(key, crate::tr(UPLOAD_REFUSED_MESSAGE)),
                    }
                }
            }
        }
        if error.is_empty() {
            Ok(resolved)
        } else {
            Err(error)
        }
    }

    /// Take the uploads of `files`, once (D69 item 5): right before the save writes, after
    /// every check that can still refuse it, with the files of every upload field of the save
    /// in one call. If one of them is already gone (another save took it, or it expired since
    /// [`sent`](Self::sent)), the ones this call took are put back and the save is refused
    /// under that item's key: a failed save consumes nothing.
    ///
    /// # Errors
    ///
    /// The `422` above, or a server error when the cache cannot be reached (the uploads taken
    /// so far are put back first, as far as the cache allows).
    pub async fn consume<'f>(
        &self,
        request: &Request,
        files: impl IntoIterator<Item = &'f ResolvedFile>,
    ) -> laravel::Result<()> {
        let uploads: Vec<&PendingUpload> = files
            .into_iter()
            .filter_map(|file| match file {
                ResolvedFile::New(upload) => Some(upload),
                ResolvedFile::Kept(_) => None,
            })
            .collect();
        let mut taken = Vec::with_capacity(uploads.len());
        let mut error = ValidationError::new();
        let mut failure = None;
        for upload in &uploads {
            match laravel::cache::forget(&cache_key(&upload.id)).await {
                Ok(true) => taken.push(*upload),
                Ok(false) => {
                    error = error.error(upload.key.clone(), crate::tr(UPLOAD_REFUSED_MESSAGE))
                }
                Err(cache) => {
                    failure = Some(cache);
                    break;
                }
            }
        }
        if failure.is_some() || !error.is_empty() {
            let now = now();
            for upload in taken {
                let left = upload.stored.expires - now;
                if left > 0 {
                    let key = cache_key(&upload.id);
                    if let Err(cache) = laravel::cache::put(&key, &*upload.stored, ttl(left)).await
                    {
                        failure.get_or_insert(cache);
                    }
                }
            }
            return Err(failure.unwrap_or_else(|| crate::invalid(&error)));
        }
        if let Ok(session) = request.session()
            && let Some(mut login) = session.get::<Login>(SESSION_KEY)
        {
            login
                .pending
                .retain(|pending| !uploads.iter().any(|upload| upload.id == pending.id));
            session.put(SESSION_KEY, &login);
        }
        Ok(())
    }
}

/// Delete the temporary uploads older than [`UPLOAD_TTL`] from [`UPLOAD_DIRECTORY`] of `disk`
/// (the default disk with `None`), and answer how many went. Schedule it, hourly for example;
/// an upload consumed and not moved by the save is deleted too.
///
/// # Errors
///
/// A server error when the disk cannot be listed or written.
pub async fn prune_uploads(disk: Option<&str>) -> laravel::Result<usize> {
    use laravel::stream::TryStreamExt;

    let disk = match disk {
        Some(name) => laravel::storage::disk(name)?,
        None => laravel::storage::default_disk()?,
    };
    if !disk.directory_exists(UPLOAD_DIRECTORY).await? {
        return Ok(0);
    }
    // The application clock, so a test that travels in time prunes too.
    let horizon = laravel::now().timestamp().as_second() - UPLOAD_TTL;
    let paths: Vec<String> = disk.files(UPLOAD_DIRECTORY).try_collect().await?;
    let mut deleted = 0;
    for path in paths {
        let modified = disk.last_modified(&path).await?.and_then(|modified| {
            modified
                .duration_since(std::time::UNIX_EPOCH)
                .ok()
                .and_then(|since| i64::try_from(since.as_secs()).ok())
        });
        if modified.is_some_and(|modified| modified < horizon) {
            disk.delete(&path).await?;
            deleted += 1;
        }
    }
    Ok(deleted)
}

/// One item of a resolved file value ([`Uploads::sent`]).
#[derive(Debug, Clone)]
pub enum ResolvedFile {
    /// A stored media that stays attached.
    Kept(Key),
    /// A new upload, attached once consumed.
    New(PendingUpload),
}

/// A resolved upload: where its temporary file is and what it holds. `Debug` leaves the token
/// out.
#[derive(Clone)]
pub struct PendingUpload {
    key: String,
    id: String,
    stored: Box<Stored>,
}

impl PendingUpload {
    /// The error key of the item: `name.index` in a list, `name` for a single file.
    #[must_use]
    pub fn key(&self) -> &str {
        &self.key
    }

    /// The disk of the temporary file, `None` for the default disk.
    #[must_use]
    pub fn disk(&self) -> Option<&str> {
        self.stored.disk.as_deref()
    }

    /// The path of the temporary file on its disk; move it to the media storage once
    /// [`Uploads::consume`] succeeds.
    #[must_use]
    pub fn path(&self) -> &str {
        &self.stored.path
    }

    /// The cleaned base name of the client's file, for display.
    #[must_use]
    pub fn name(&self) -> Option<&str> {
        self.stored.name.as_deref()
    }

    /// The type detected from the content, `None` for formats without a signature (CSV, text).
    #[must_use]
    pub fn mime(&self) -> Option<&str> {
        self.stored.mime.as_deref()
    }

    /// Bytes.
    #[must_use]
    pub fn size(&self) -> u64 {
        self.stored.size
    }
}

impl std::fmt::Debug for PendingUpload {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PendingUpload")
            .field("key", &self.key)
            .field("disk", &self.stored.disk)
            .field("path", &self.stored.path)
            .field("name", &self.stored.name)
            .field("mime", &self.stored.mime)
            .field("size", &self.stored.size)
            .finish_non_exhaustive()
    }
}

#[derive(serde::Deserialize, laravel::validation::Validate)]
#[validate(anyone)]
#[serde(deny_unknown_fields)]
struct UploadPart {
    file: Option<UploadedFile>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Stored {
    secret: String,
    actor: String,
    login: String,
    form: String,
    field: String,
    disk: Option<String>,
    path: String,
    name: Option<String>,
    mime: Option<String>,
    size: u64,
    expires: i64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Login {
    actor: String,
    id: String,
    pending: Vec<Pending>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Pending {
    scope: String,
    id: String,
    expires: i64,
}

/// The login session of `actor`: the stored one, or a new one when the session holds another
/// actor's or none (which ends every upload of the old one). Requests of one session that
/// start a login session at the same moment agree on its id through `cache::add`, keyed by the
/// session, the actor and the login session they replace.
async fn login(session: &laravel::session::Session, actor: &str) -> Login {
    let previous = match session.get::<Login>(SESSION_KEY) {
        Some(login) if login.actor == actor => return login,
        Some(login) => login.id,
        None => "-".to_owned(),
    };
    let fresh = laravel::str::random(LOGIN_LENGTH);
    let key = format!(
        "{LOGIN_PREFIX}{}",
        digest(&format!("{}\n{actor}\n{previous}", session.id()))
    );
    let id = match laravel::cache::add(&key, &fresh, ttl(UPLOAD_TTL)).await {
        Ok(true) => fresh,
        _ => laravel::cache::get::<String>(&key)
            .await
            .ok()
            .flatten()
            .unwrap_or(fresh),
    };
    Login {
        actor: actor.to_owned(),
        id,
        pending: Vec::new(),
    }
}

/// End the login session of `session`'s uploads: the next call starts a new one.
pub(crate) fn end_login(session: &laravel::session::Session) {
    session.put(
        SESSION_KEY,
        Login {
            actor: ENDED.to_owned(),
            id: laravel::str::random(LOGIN_LENGTH),
            pending: Vec::new(),
        },
    );
}

/// Hex SHA-256 of `text`.
fn digest(text: &str) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(text.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn scope(form: &str, field: &str) -> String {
    format!("{}:{form}:{field}", form.len())
}

fn cache_key(id: &str) -> String {
    format!("{CACHE_PREFIX}{id}")
}

fn ttl(seconds: i64) -> Duration {
    Duration::from_secs(seconds.unsigned_abs())
}

fn now() -> i64 {
    laravel::now().timestamp().as_second()
}

/// D69 item 3: a `type/subtype` entry (`*` as the subtype) against the type detected from the
/// content, a `.ext` entry against the end of the client's name, case-insensitively.
fn accepts(accept: Option<&[String]>, file: &UploadedFile) -> bool {
    let Some(accept) = accept.filter(|accept| !accept.is_empty()) else {
        return true;
    };
    let detected = file.content_type();
    let name = file.client_name().to_ascii_lowercase();
    accept.iter().any(|entry| {
        if let Some(extension) = entry.strip_prefix('.') {
            return name.ends_with(&format!(".{}", extension.to_ascii_lowercase()));
        }
        let Some(detected) = detected else {
            return false;
        };
        match entry.split_once('/') {
            Some((kind, "*")) => detected
                .split_once('/')
                .is_some_and(|(detected_kind, _)| detected_kind == kind),
            _ => detected == entry,
        }
    })
}

fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    left.iter()
        .zip(right)
        .fold(0u8, |diff, (a, b)| diff | (a ^ b))
        == 0
}
