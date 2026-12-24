//! Child forms (D73): the `parent` handle that binds a child form to the form that opened it.
//!
//! A form whose `async_select` fields offer `create` / `edit` refs gets one handle per ref from
//! [`issue_parent_handles`]. The renderer sends it back only in the `X-Xitekit-Parent` header
//! on every call to the child form's own endpoints, and the child's handlers read it with
//! [`resolve_parent`].
//!
//! A handle is self-contained, so nothing is stored per handle and none is ever evicted: it is
//! the binding (parent form id, field, `create` or `edit`, child form id, parent record or one
//! load of a parent that creates, depth) sealed with AES-256-GCM under a key derived from the
//! application key, the actor and a per-login secret kept in the session. It carries no
//! identifier in clear, cannot be changed without failing, and stops resolving when the login
//! session ends: [`revoke_locked_states`](crate::revoke_locked_states) (call it after every
//! sign-in and impersonation change) and sign-out drop the per-login secret.
//!
//! Order of checks in a child handler (D73 item 5): `400` without `X-Xitekit`, session and
//! CSRF, the throttle (count a refused handle toward it), the child form's ability (`403`),
//! then [`resolve_parent`] (the handle, then the parent through the closure you give it), then
//! the child record by `key` through the actor's scope (`404`), then validation and side
//! effects. A handle that does not resolve gets one answer whatever the cause:
//! [`refuse_parent_load`] for the load, options, resolve, validate, generate and upload calls,
//! [`refuse_parent_save`] for the save; never a `409`, never a retry without the header.
//!
//! Use a server-side session driver (`database`, `redis`): with the `cookie` driver a replayed
//! older cookie brings a revoked per-login secret back.
//!
//! A handle holds at most 256 characters, which leaves about 140 bytes for the parent form id,
//! the field name, the child form id and a string record key together; a binding that does not
//! fit fails when the form is built. A parent that creates is bound to one load: two loads
//! never share a handle, but [`ParentOf::Load`] does not tell which load it was.
//!
//! The handle is not a credential: it tells the child where it was opened from and narrows what
//! it may do, never widens it. Values of the parent's unsaved state come only through `fill`,
//! which stays untrusted. Answers to calls that carry the header get `Cache-Control: no-store`
//! exactly (D73 item 5, D131), refusals included, from [`ChildCallNoStore`] (global
//! middleware) or [`SecurityHeaders`](crate::SecurityHeaders). Never log the header; put
//! `x-xitekit-parent` on the redaction lists of error reporters and tracing.

use aes_gcm::Aes256Gcm;
use aes_gcm::aead::{AeadInOut, KeyInit, Nonce, Tag};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hmac::{Hmac, Mac};
use laravel::http::Request;
use sha2::Sha256;
use xitekit_core::{Form, Key, ParentHandle};

/// The request header that carries a child form's handle.
pub const PARENT_HEADER: &str = "x-xitekit-parent";

/// Global middleware: every answer to a call that carries `X-Xitekit-Parent` is
/// `Cache-Control: no-store` exactly (D73 item 5, D131), the `400`, `403`, `404` and `422`
/// refusals included. [`SecurityHeaders`](crate::SecurityHeaders) does the same; install this
/// one when the application has no `SecurityHeaders`. `prepend` it, so it wraps every other
/// global middleware (the framework's defaults and `RequireXitekitHeader`, whose `400` it then
/// covers).
///
/// ```no_run
/// use laravel::prelude::*;
///
/// Application::configure().with_middleware(|middleware, _| {
///     middleware.prepend(xitekit_laravel_rust::ChildCallNoStore);
/// });
/// ```
#[derive(Debug, Clone, Copy, Default)]
pub struct ChildCallNoStore;

impl laravel::http::Middleware for ChildCallNoStore {
    async fn handle(
        &self,
        request: Request,
        next: laravel::http::Next,
    ) -> laravel::Result<laravel::http::Response> {
        let child_call = request.headers().contains_key(PARENT_HEADER);
        let response = next.run(request).await;
        Ok(if child_call {
            crate::two_factor::no_store(response)
        } else {
            response
        })
    }
}

/// The deepest child level (D73 item 2): a form loaded at this depth offers no `create` /
/// `edit` ref.
pub const MAX_CHILD_DEPTH: u8 = 3;

/// The message of a refused child save (D73 item 7).
pub const PARENT_REFUSED_MESSAGE: &str =
    "This form is out of date. Close it and open it again from its parent.";

const SESSION_KEY: &str = "_xk_parent";
/// Stands in for a missing per-login secret on resolve; no handle is ever sealed with it,
/// because a sealing call always has a random secret.
const NO_SECRET: &str = "-";
const VERSION: u8 = 1;
const NONCE_LEN: usize = 12;
const TAG_LEN: usize = 16;
const AAD: &[u8] = b"xitekit parent handle v1";

/// Which ref of the field opened the child.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChildRef {
    /// `create`: the child creates a record; its calls carry no `key`.
    Create,
    /// `edit`: the child edits the field's current value; its calls carry `key`.
    Edit,
}

/// What a resolved handle names besides the child form: the parent record, or one load of a
/// parent form that creates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParentOf {
    /// The parent form edits this record (its `model.key`).
    Record(Key),
    /// The parent form creates: the handle belongs to one load of it.
    Load,
}

/// The binding of a resolved handle (D73 item 4).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ParentContext {
    /// The id of the form that opened the child.
    pub parent_form: String,
    /// The `async_select` field whose ref opened it.
    pub field: String,
    /// `create` or `edit`.
    pub child_ref: ChildRef,
    /// The child form's id (the ref's `form`).
    pub child_form: String,
    /// The parent record, or a load of a parent that creates.
    pub parent: ParentOf,
    /// The child's depth: 1 below a root form, at most [`MAX_CHILD_DEPTH`].
    pub depth: u8,
}

impl ParentContext {
    /// Whether a child call may carry a record `key` under this handle (D73 item 7, D223, D224):
    /// only an `edit` handle names a child record. When this is `false`, answer
    /// [`refuse_parent_load`]; when `true`, still reach the key through the child's own scope.
    #[must_use]
    pub fn allows_key(&self, has_key: bool) -> bool {
        !has_key || self.child_ref == ChildRef::Edit
    }
}

/// What [`resolve_parent`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
#[must_use]
pub enum ParentCheck {
    /// No header: the child form works standalone, as before D73.
    Absent,
    /// The handle resolves and the parent is still reachable.
    Resolved(ParentContext),
    /// Answer [`refuse_parent_load`] or [`refuse_parent_save`] and change nothing.
    Refused,
}

/// The per-login secret, one per session whatever the actor (the actor is bound through the
/// sealing key, so several guards in one session do not disturb each other). With `create`, a
/// session without one gets one; `revoke_locked_states` mints it eagerly at sign-in, so the
/// lazy path is a fallback only (sessions are written whole, last write wins).
pub(crate) fn login_secret(request: &Request, create: bool) -> laravel::Result<Option<String>> {
    let session = request.session()?;
    match session.get::<String>(SESSION_KEY) {
        Some(secret) => Ok(Some(secret)),
        None if create => {
            let secret = laravel::str::random(43);
            session.put(SESSION_KEY, &secret);
            Ok(Some(secret))
        }
        None => Ok(None),
    }
}

/// Replace the per-login secret: every handle issued in the previous login session stops
/// resolving, and the new login session has its secret before any concurrent request.
pub(crate) fn end_login(session: &laravel::session::Session) {
    session.put(SESSION_KEY, laravel::str::random(43));
}

/// The sealing key: HMAC-SHA256 of the actor and the per-login secret under the application
/// key, so a handle resolves only for that actor in that login session.
fn sealing_key(actor: &str, secret: &str) -> laravel::Result<[u8; 32]> {
    sealing_key_for(AAD, actor, secret)
}

/// [`sealing_key`] for another kind of sealed value: `domain` keeps keys of different kinds
/// apart, so a value sealed as one kind never opens as another.
pub(crate) fn sealing_key_for(
    domain: &[u8],
    actor: &str,
    secret: &str,
) -> laravel::Result<[u8; 32]> {
    let encrypter = laravel::crypt::Encrypter::from_config(&laravel::config().app)
        .map_err(|error| laravel::Error::msg(format!("sealed handles need APP_KEY: {error}")))?;
    let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(encrypter.key())
        .map_err(|_| laravel::Error::msg("sealed handles: unusable APP_KEY"))?;
    for part in [domain, actor.as_bytes(), secret.as_bytes()] {
        mac.update(&u32::try_from(part.len()).unwrap_or(u32::MAX).to_be_bytes());
        mac.update(part);
    }
    Ok(mac.finalize().into_bytes().into())
}

fn push_text(out: &mut Vec<u8>, text: &str) -> laravel::Result<()> {
    let len = u8::try_from(text.len())
        .map_err(|_| laravel::Error::msg("parent handle: an id or name is over 255 bytes"))?;
    out.push(len);
    out.extend_from_slice(text.as_bytes());
    Ok(())
}

fn encode(context: &ParentContext, load: &[u8; 16]) -> laravel::Result<Vec<u8>> {
    let mut out = vec![
        VERSION,
        context.depth,
        match context.child_ref {
            ChildRef::Create => 0,
            ChildRef::Edit => 1,
        },
    ];
    push_text(&mut out, &context.parent_form)?;
    push_text(&mut out, &context.field)?;
    push_text(&mut out, &context.child_form)?;
    match &context.parent {
        ParentOf::Load => {
            out.push(0);
            out.extend_from_slice(load);
        }
        ParentOf::Record(Key::Int(int)) => {
            out.push(1);
            out.extend_from_slice(&int.get().to_be_bytes());
        }
        ParentOf::Record(Key::Str(key)) => {
            out.push(2);
            push_text(&mut out, key)?;
        }
    }
    Ok(out)
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Option<&[u8]> {
        let (head, tail) = self.0.split_at_checked(n)?;
        self.0 = tail;
        Some(head)
    }

    fn byte(&mut self) -> Option<u8> {
        self.take(1)?.first().copied()
    }

    fn text(&mut self) -> Option<String> {
        let len = usize::from(self.byte()?);
        String::from_utf8(self.take(len)?.to_vec()).ok()
    }
}

fn decode(bytes: &[u8]) -> Option<ParentContext> {
    let mut reader = Reader(bytes);
    if reader.byte()? != VERSION {
        return None;
    }
    let depth = reader.byte()?;
    let child_ref = match reader.byte()? {
        0 => ChildRef::Create,
        1 => ChildRef::Edit,
        _ => return None,
    };
    let parent_form = reader.text()?;
    let field = reader.text()?;
    let child_form = reader.text()?;
    let parent = match reader.byte()? {
        0 => reader.take(16).map(|_| ParentOf::Load)?,
        1 => {
            let int = i64::from_be_bytes(reader.take(8)?.try_into().ok()?);
            ParentOf::Record(Key::Int(int.try_into().ok()?))
        }
        2 => ParentOf::Record(Key::Str(reader.text()?)),
        _ => return None,
    };
    reader.0.is_empty().then_some(ParentContext {
        parent_form,
        field,
        child_ref,
        child_form,
        parent,
        depth,
    })
}

fn seal(key: &[u8; 32], plaintext: &[u8]) -> laravel::Result<String> {
    let handle = seal_with(key, AAD, plaintext)?;
    if xitekit_core::is_parent_handle(&handle) {
        Ok(handle)
    } else {
        Err(laravel::Error::msg(
            "parent handle: longer than 256 characters; shorten the form ids, field name or key",
        ))
    }
}

/// AES-256-GCM under `key` with `aad`, a random nonce, as unpadded URL-safe base64 of
/// nonce, ciphertext and tag.
pub(crate) fn seal_with(key: &[u8; 32], aad: &[u8], plaintext: &[u8]) -> laravel::Result<String> {
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| laravel::Error::msg("seal key"))?;
    let mut nonce = [0u8; NONCE_LEN];
    getrandom::fill(&mut nonce).map_err(|_| laravel::Error::msg("no random bytes"))?;
    let mut buffer = plaintext.to_vec();
    let tag = cipher
        .encrypt_inout_detached(
            &Nonce::<Aes256Gcm>::from(nonce),
            aad,
            buffer.as_mut_slice().into(),
        )
        .map_err(|_| laravel::Error::msg("sealing failed"))?;
    let mut sealed = nonce.to_vec();
    sealed.extend_from_slice(&buffer);
    sealed.extend_from_slice(&tag);
    Ok(URL_SAFE_NO_PAD.encode(sealed))
}

fn open(key: &[u8; 32], handle: &str) -> Option<Vec<u8>> {
    open_with(key, AAD, handle, xitekit_core::is_parent_handle(handle))
}

/// The plaintext of `sealed` ([`seal_with`]), or `None`. Every malformed value (including one
/// the caller found not `well_formed`) still runs one AES-GCM decryption, so a format failure
/// does not answer measurably faster than a MAC failure.
pub(crate) fn open_with(
    key: &[u8; 32],
    aad: &[u8],
    sealed: &str,
    well_formed: bool,
) -> Option<Vec<u8>> {
    const DUMMY: [u8; NONCE_LEN + TAG_LEN + 32] = [0; NONCE_LEN + TAG_LEN + 32];
    let decoded = well_formed
        .then(|| URL_SAFE_NO_PAD.decode(sealed).ok())
        .flatten()
        .filter(|bytes| bytes.len() > NONCE_LEN + TAG_LEN);
    let well_formed = decoded.is_some();
    let sealed = decoded.unwrap_or_else(|| DUMMY.to_vec());
    let cipher = Aes256Gcm::new_from_slice(key).ok()?;
    let (nonce, rest) = sealed.split_at(NONCE_LEN);
    let (ciphertext, tag) = rest.split_at(rest.len() - TAG_LEN);
    let nonce = Nonce::<Aes256Gcm>::try_from(nonce).ok()?;
    let tag = Tag::<Aes256Gcm>::try_from(tag).ok()?;
    let mut buffer = ciphertext.to_vec();
    let opened = cipher
        .decrypt_inout_detached(&nonce, aad, buffer.as_mut_slice().into(), &tag)
        .is_ok();
    (well_formed && opened).then_some(buffer)
}

/// Give every `create` / `edit` ref of `form`'s `async_select` fields a `parent` handle bound
/// to `actor` (the authenticated user's id, `"admin:7"` with several guards), this login
/// session, the form, the field, the ref, the child form, and `form.model.key` (or, for a form
/// that creates, this one load). `opened_by` is the context of the handle `form` itself was
/// loaded with (from [`resolve_parent`]), `None` for a root form: it sets the depth, and a form
/// at [`MAX_CHILD_DEPTH`] loses its `create` / `edit` refs instead.
///
/// Call it on every build of a form that offers child refs, after the actor's abilities have
/// trimmed the refs it may not use (a ref the actor may not open is absent, not handled). On a
/// call that carries `X-Xitekit-Parent`, `opened_by` must be the resolved context.
///
/// ```no_run
/// use laravel::prelude::*;
/// use xitekit_core::{Field, Form, FormRef};
/// use xitekit_laravel_rust::issue_parent_handles;
///
/// async fn create(request: Request) -> laravel::Result<laravel::inertia::Page> {
///     let mut form = Form::new("orders", "/_xk/form/orders").field(
///         Field::async_select("customer_id", "customers")
///             .create(FormRef::new("customers").fill_from("region", "region")),
///     );
///     issue_parent_handles(&request, "7", &mut form, None)?;
///     # unimplemented!()
/// }
/// ```
///
/// # Errors
///
/// A server error without the session or `APP_KEY`, or when the binding does not fit a
/// handle (see the module documentation), or `opened_by` is `None` on a call that carries
/// `X-Xitekit-Parent`.
pub fn issue_parent_handles(
    request: &Request,
    actor: &str,
    form: &mut Form,
    opened_by: Option<&ParentContext>,
) -> laravel::Result<()> {
    if opened_by.is_none() && request.headers().contains_key(PARENT_HEADER) {
        // A child form built as a root would reset the depth: pass what `resolve_parent` found.
        return Err(laravel::Error::msg(
            "issue_parent_handles: this call carries X-Xitekit-Parent; pass the resolved context",
        ));
    }
    let depth = opened_by.map_or(0, |context| context.depth);
    let has_refs = form
        .fields
        .iter()
        .any(|field| field.create.is_some() || field.edit.is_some());
    if !has_refs {
        return Ok(());
    }
    if depth >= MAX_CHILD_DEPTH {
        for field in &mut form.fields {
            field.create = None;
            field.edit = None;
        }
        return Ok(());
    }
    let secret = login_secret(request, true)?.unwrap_or_default();
    let key = sealing_key(actor, &secret)?;
    let mut load = [0u8; 16];
    getrandom::fill(&mut load).map_err(|_| laravel::Error::msg("no random bytes"))?;
    let parent = form
        .model
        .as_ref()
        .map_or(ParentOf::Load, |model| ParentOf::Record(model.key.clone()));
    let parent_form = form.id.clone();
    for field in &mut form.fields {
        let refs = [
            (ChildRef::Create, &mut field.create),
            (ChildRef::Edit, &mut field.edit),
        ];
        for (child_ref, form_ref) in refs {
            let Some(Some(form_ref)) = form_ref.as_mut() else {
                continue;
            };
            let context = ParentContext {
                parent_form: parent_form.clone(),
                field: field.name.clone(),
                child_ref,
                child_form: form_ref.form.clone(),
                parent: parent.clone(),
                depth: depth + 1,
            };
            let handle = seal(&key, &encode(&context, &load)?)?;
            form_ref.parent = ParentHandle::parse(&handle);
        }
    }
    Ok(())
}

/// Read the `X-Xitekit-Parent` header of a call to child form `child_form`'s endpoints and
/// check it (D73 items 5 and 7): sealed for `actor` in this login session, naming
/// `child_form`, a `create` handle on a call without `key` (`has_key: false`: the load without
/// `key`, `POST {endpoint}`), an `edit` handle on a call with one, a depth within
/// [`MAX_CHILD_DEPTH`], and a single header. Then `reach` re-checks the parent on every call:
/// the actor's ability for the parent form and, for [`ParentOf::Record`], that record through
/// the actor's scope. A parent `reach` cannot see makes the handle [`ParentCheck::Refused`],
/// like every other failure.
///
/// ```no_run
/// use laravel::prelude::*;
/// use xitekit_laravel_rust::{ParentCheck, ParentOf, refuse_parent_load, resolve_parent};
///
/// async fn load(request: Request) -> laravel::Result<Json<xitekit_core::Form>> {
///     // session, CSRF, throttle and the child form's ability come first
///     let check = resolve_parent(&request, "7", "customers", false, |parent| {
///         let parent = parent.clone();
///         async move {
///             // may the actor still open `parent.parent_form`, and see `parent.parent`?
///             Ok(parent.parent_form == "orders" && matches!(parent.parent, ParentOf::Load))
///         }
///     })
///     .await?;
///     let opened_by = match check {
///         ParentCheck::Refused => return Err(refuse_parent_load()),
///         ParentCheck::Resolved(context) => Some(context),
///         ParentCheck::Absent => None,
///     };
///     # unimplemented!()
/// }
/// ```
///
/// # Errors
///
/// A server error without the session or `APP_KEY`, or the error `reach` returns.
pub async fn resolve_parent<F, Fut>(
    request: &Request,
    actor: &str,
    child_form: &str,
    has_key: bool,
    reach: F,
) -> laravel::Result<ParentCheck>
where
    F: FnOnce(&ParentContext) -> Fut,
    Fut: Future<Output = laravel::Result<bool>>,
{
    resolve(request, actor, child_form, Some(has_key), reach).await
}

/// [`resolve_parent`] for the child form's other calls (D166 item 1): `GET
/// {endpoint}/options/{field}` and `POST {endpoint}/resolve`, `/validate`,
/// `/generate/{field}` and `/upload/{field}`. A live `create` or `edit` handle is accepted
/// alike (both name the same actor, parent and field); every other check is
/// [`resolve_parent`]'s. Answer a refused handle with [`refuse_parent_load`].
///
/// The handle authorizes the parent side only: it says the actor may open this child form from
/// that parent field. A resolve, validate or generate that carries a child `key` needs an
/// `edit` handle ([`ParentContext::allows_key`]; a `create` handle with a key is refused like a
/// keyed load, D73 item 7) and still reaches that record through the child form's own scope, as a
/// standalone call would: a key outside it is the same refusal (D223, D224).
///
/// # Errors
///
/// As [`resolve_parent`].
pub async fn resolve_parent_call<F, Fut>(
    request: &Request,
    actor: &str,
    child_form: &str,
    reach: F,
) -> laravel::Result<ParentCheck>
where
    F: FnOnce(&ParentContext) -> Fut,
    Fut: Future<Output = laravel::Result<bool>>,
{
    resolve(request, actor, child_form, None, reach).await
}

async fn resolve<F, Fut>(
    request: &Request,
    actor: &str,
    child_form: &str,
    has_key: Option<bool>,
    reach: F,
) -> laravel::Result<ParentCheck>
where
    F: FnOnce(&ParentContext) -> Fut,
    Fut: Future<Output = laravel::Result<bool>>,
{
    let mut headers = request.headers().get_all(PARENT_HEADER).iter();
    let Some(first) = headers.next() else {
        return Ok(ParentCheck::Absent);
    };
    let single = headers.next().is_none();
    let sent = first.to_str().unwrap_or_default();
    // A session without a secret writes nothing: a key no handle was sealed with does the same
    // work as any other refusal.
    let secret = login_secret(request, false)?;
    let key = sealing_key(actor, secret.as_deref().unwrap_or(NO_SECRET))?;
    let context = open(&key, sent).as_deref().and_then(decode);
    let Some(context) = context.filter(|context| {
        single
            && context.child_form == child_form
            && (1..=MAX_CHILD_DEPTH).contains(&context.depth)
            && has_key.is_none_or(|has_key| (context.child_ref == ChildRef::Edit) == has_key)
    }) else {
        return Ok(ParentCheck::Refused);
    };
    Ok(if reach(&context).await? {
        ParentCheck::Resolved(context)
    } else {
        ParentCheck::Refused
    })
}

/// The answer to a child load, options, resolve, validate, generate or upload call whose handle
/// does not resolve: `404` with `{message}`, the same for every reason (D73 item 7). With
/// [`ChildCallNoStore`] or [`SecurityHeaders`](crate::SecurityHeaders) it is `no-store`.
pub fn refuse_parent_load() -> laravel::Error {
    crate::not_found()
}

/// The answer to a child save whose handle does not resolve: `422` with
/// [`PARENT_REFUSED_MESSAGE`] under `key` (the form alert key of D27), never a `409`.
pub fn refuse_parent_save(key: impl Into<String>) -> laravel::Error {
    crate::invalid(&xitekit_core::validation_error(
        key.into(),
        crate::tr(PARENT_REFUSED_MESSAGE),
    ))
}

/// The answer of a child save (one that carried a resolved handle): D73 item 8 requires
/// `model` with `key` and `label`, so the parent field can take the record back.
///
/// # Errors
///
/// A server error when `save` has no `model`.
pub fn child_saved(
    save: xitekit_core::SaveResponse,
) -> laravel::Result<xitekit_core::SaveResponse> {
    if save.model.is_some() {
        Ok(save)
    } else {
        Err(laravel::Error::msg(
            "a child form save answers `model` with `key` and `label` (D73)",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context(parent: ParentOf) -> ParentContext {
        ParentContext {
            parent_form: "orders".into(),
            field: "customer_id".into(),
            child_ref: ChildRef::Create,
            child_form: "customers".into(),
            parent,
            depth: 1,
        }
    }

    #[test]
    fn only_an_edit_handle_carries_a_child_key() {
        let create = context(ParentOf::Load);
        assert!(create.allows_key(false) && !create.allows_key(true));
        let edit = ParentContext {
            child_ref: ChildRef::Edit,
            ..context(ParentOf::Load)
        };
        assert!(edit.allows_key(false) && edit.allows_key(true));
    }

    #[test]
    fn a_handle_round_trips_and_hides_its_binding() {
        let key = [7u8; 32];
        for parent in [
            ParentOf::Load,
            ParentOf::Record(Key::Int(12.into())),
            ParentOf::Record(Key::Str("ord-9".into())),
        ] {
            let context = context(parent);
            let handle = seal(&key, &encode(&context, &[1; 16]).unwrap()).unwrap();
            assert!(xitekit_core::is_parent_handle(&handle), "{handle}");
            assert!(!handle.contains("orders") && !handle.contains("customer"));
            let opened = open(&key, &handle).unwrap();
            assert_eq!(decode(&opened), Some(context));
        }
    }

    #[test]
    fn a_changed_or_foreign_handle_does_not_open() {
        let key = [7u8; 32];
        let handle = seal(&key, &encode(&context(ParentOf::Load), &[1; 16]).unwrap()).unwrap();
        assert!(open(&[8u8; 32], &handle).is_none());
        let mut bytes = handle.into_bytes();
        let last = bytes.len() - 5;
        bytes[last] = if bytes[last] == b'A' { b'B' } else { b'A' };
        assert!(open(&key, &String::from_utf8(bytes).unwrap()).is_none());
        for junk in [
            "",
            "short",
            &"a".repeat(300),
            "a/b/c/d/e/f/g/h/i/j/k/l",
            &"A".repeat(40),
        ] {
            assert!(open(&key, junk).is_none(), "{junk}");
        }
    }

    #[test]
    fn two_loads_of_a_create_form_get_different_handles() {
        let key = [7u8; 32];
        let a = seal(&key, &encode(&context(ParentOf::Load), &[1; 16]).unwrap()).unwrap();
        let b = seal(&key, &encode(&context(ParentOf::Load), &[2; 16]).unwrap()).unwrap();
        assert_ne!(a, b);
    }

    #[test]
    fn decode_refuses_trailing_or_short_input() {
        let mut bytes = encode(&context(ParentOf::Load), &[1; 16]).unwrap();
        assert!(decode(&bytes[..bytes.len() - 1]).is_none());
        bytes.push(0);
        assert!(decode(&bytes).is_none());
    }
}
