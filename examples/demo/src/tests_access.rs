//! The spec's SEC-1 resource access cases (D101 and later) against a test adapter built on
//! xitekit's own builders: the case's form is a xitekit `Form`, its `async_select` fields are
//! `ModelOptions` over the case resource inside the case scope, live validation reaches its
//! record through a `Scope` over the same rows, and the answers go through
//! `field_options_request`, `options_answer`, `validate_request` and `validate_answer` as in an
//! application.

use std::sync::Arc;

use laravel::Application;
use laravel::db::{self, Builder, Direction, Values, col};
use laravel::http::{IntoResponse, Json, Request, Response, StatusCode};
use laravel::routing::Params;
use laravel::testing::{MakesHttpRequests, TestResponse};
use serde_json::{Map, Value};
use xitekit_core::{
    Badge, Field, FieldType, Form, Key, LocalHref, Mask, Menu, MenuItem, Notification,
    NotificationsPage, OptionsResponse, PaletteModule, PaletteRequest, PaletteResponse,
    PaletteResult, PaletteSettings, ResolveDependent, ResolveResponse, SelectOption,
    ValidationError, unique_value,
};
use xitekit_laravel_rust::options::{ModelOptions, ValueType};
use xitekit_laravel_rust::testing::cases::{
    CaseActor, CaseField, CaseForm, CaseScope, ResourceCase, ResourceCaseBackend, run_resource_case,
};

use crate::tests::support;

mod change_log;
mod dashboard;
mod detail;
mod form;
mod media;
mod table;

const ACTOR_KEY: &str = "_case_actor";
/// The signed-in actor's key and name, for the shared `xk.user`.
const USER_KEY: &str = "_case_user";
const SIGN_IN: &str = "/_case/sign-in/{actor}";

/// The adapter, or one with a deliberate access bug, to show the runner catches it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Adapter {
    Sound,
    /// Options, badges, the palette, table rows and relation counters ignore the case scope.
    NoScope,
    /// D145: a single relation outside the scope sends a neutral cell instead of none.
    RelationNeutralCell,
    /// D145: related-table links ignore `link.list`.
    RelationLinkScalar,
    /// D145: related-table links ignore `link.blank`.
    RelationLinkNoBlank,
    /// D145: a many relation's `more` counts related rows outside the scope.
    RelationMoreUnscoped,
    /// D146: a generate call without its input slugs an empty text instead of a `422`.
    GeneratorBlankSlug,
    /// D146: the uniqueness suffix counts rows outside the actor's scope.
    GeneratorUniqueUnscoped,
    /// D146: the uniqueness suffix counts the edited record's own value.
    GeneratorUniqueSelf,
    /// D147: an owner-scoped form re-checks its owner on the load only, the ability elsewhere.
    OwnerLoadOnly,
    /// D147: an owner-scoped save stores the owner sent in its values.
    OwnerFromValues,
    /// D147: an owner id in a non-canonical form (`010`) names the owner.
    OwnerAnyForm,
    /// D148: palette modules ignore `pageSize` (50 results a page).
    PalettePageSizeIgnored,
    /// D148: a palette module tells whether more remain by rows outside the scope too.
    PaletteMoreUnscoped,
    /// D148: a palette cursor's next page is not scoped again.
    PaletteNextUnscoped,
    /// D148: a palette cursor's next page matches masked columns.
    PaletteNextUnmasked,
    /// D149: options ignore `search`.
    OptionsSearchIgnored,
    /// D149: options with `excludeSelf` keep the loaded record.
    OptionsKeepSelf,
    /// D149: options search a hidden column besides the label.
    OptionsSearchAnyColumn,
    /// D150: options ignore their dependency values.
    OptionsDependencyIgnored,
    /// D150: options take dependency values as sent (no readonly, unseen or select check).
    OptionsDependencySent,
    /// D150: options use the value of a dependency the actor may not see.
    OptionsDependencyUnseen,
    /// D152: engine-backed options answer the engine's candidates without the scope re-check.
    OptionsEngineUnchecked,
    /// D152: an engine-backed picker matches every indexed field, not its label.
    OptionsEngineAnyField,
    /// D153: the access decided at sign-in is kept for the session, never read again.
    AccessFromSignIn,
    /// D154: the field's pending cap is not configured (the library default applies).
    UploadsUncapped,
    /// D154: a kept `{id}` may name any stored media, of any record or field.
    KeptAnyMedia,
    /// D154: a kept `{id}` may name the record's stored media of any field.
    KeptAnyField,
    /// D154: a file field's `maxSize` is not declared.
    UploadsUnsized,
    /// D144: a detail widget's reorder moves rows of any record, not only the page's.
    DetailRowsAnyRecord,
    /// D144: a detail widget's reorder takes the record from the URL without reaching it.
    DetailRecordUnchecked,
    /// D144: a detail widget's reorder reaches the record's rows but moves among the scope's.
    DetailMovesAcrossRecords,
    /// Fields, palette modules and counter links are built without their `see` gate.
    NoSee,
    /// Sensitive fields and columns are never masked, so fields stay writable without
    /// `unmask`; the palette searches masked columns.
    Unmasked,
    /// A masked table column is revealable for every actor, `reveal` or not.
    RevealsToAll,
    /// A reveal answers its value without writing the audit entry.
    NoAudit,
    /// The engine query is not filtered by the actor's scope.
    EngineUnscoped,
    /// The indexer also indexes the declared search fields an engine must not (`see`,
    /// `sensitive`).
    EngineIndexesAll,
    /// The engine's candidates are answered without the SQL re-check.
    EngineTrusted,
    /// Cells of an engine search are rendered from the index.
    EngineCells,
    /// `meta.total` of an engine search counts the candidates before the re-check.
    EngineCountsEarly,
    /// A throttled page form counts a submit only after its input passed validation.
    ThrottlesLate,
    /// The table applies a sent `filter[..]` of a masked column to the raw values (its meta
    /// still reports it ignored).
    FiltersMasked,
    /// Live validation and the owner form check the ability before they reach the record or
    /// owner.
    AbilityFirst,
    /// Fields are editable without their `update` ability.
    NoUpdate,
    /// Live validation checks the save ability only when a key reached a record.
    AbilityOnRecord,
    /// Live validation answers a `422` with a top-level `message` (Laravel's own rendering).
    WithMessage,
    /// Resolve re-evaluates a dependent on every change, from the sent values.
    ResolvesAnything,
    /// Resolve lists a `visibleWhen` dependent without its visibility.
    NoVisibility,
    /// The inbox ignores the owner.
    EveryInbox,
    /// Badges ignore the menu's `see`.
    EveryBadge,
    /// Read-all marks every actor's rows (the answers stay the same).
    ReadAllEveryone,
    /// A refused read still stamps the row it names.
    RefusedReadStamps,
    /// A read stamps an already read row again.
    Restamps,
    /// A zero badge is sent as the text `0`.
    ZeroBadge,
    /// The inbox or palette answer may be stored.
    Cacheable,
    /// Another actor's id (or an owner out of reach) answers a different `404` from an unknown
    /// one.
    TellsOwners,
    /// The inbox reads `page` loosely (`02` is 2, `0` and `two` are 1) instead of a bare `400`.
    AnyPage,
    /// Later inbox pages start one row early.
    PageOffByOne,
    /// A refused read carries a per-request value in its body.
    TracedRefusal,
    /// A refused read of an existing row carries a header an unknown id does not.
    HeaderTellsOwners,
    /// A refused read of an existing row carries a request id of another shape (D159).
    RequestIdTellsOwners,
    /// The palette passes the term to `LIKE` unescaped.
    Wildcards,
    /// The palette is open to every signed-in actor.
    NoPaletteAbility,
    /// The palette reads the term itself, without `palette_request`'s checks.
    OwnTerm,
    /// Activity cursors are sealed for one record whatever the record.
    CursorAnyRecord,
    /// An activity cursor opens for any block of the record: every block is tried as its issuer
    /// (D157).
    CursorAnyBlock,
    /// The detail page and activity calls check the page ability after the record (D157).
    AbilityAfterRecord,
    /// Every activity block is shown and served, whatever its `see` (D157).
    EveryBlock,
    /// An activity call serves a known block whatever its `see` when the cursor opens for that
    /// block, trusting the cursor the page issued (D175).
    TrustsBlockCursor,
    /// A block the actor may not see answers a bare `404` that carries one header more than an
    /// unknown block's (D175).
    UnseenBlockTells,
    /// Detail refusals carry the framework's `{message}` body (D157).
    RefusalWithBody,
    /// An unknown activity block id answers the framework's `{message}` 404 (D157).
    UnknownBlockNotFound,
    /// The case sign-in mints no per-login secret.
    NoLoginSecret,
    /// Row and bulk actions check the ability but not the row policy.
    NoRowPolicy,
    /// Row and bulk actions check the row policy but not the ability.
    NoAbility,
    /// The global search term also reads columns the actor may not see.
    SearchesHidden,
    /// Run progress is kept by run id alone, not by actor and login session.
    GlobalRuns,
    /// The run channel is granted to whoever names a run that exists.
    GlobalRunChannels,
    /// A save writes every sent key that is a column, field or not.
    WritesSentKeys,
    /// A save never compares the lock.
    IgnoresLock,
    /// A page-form error message repeats the submitted current password.
    EchoesInput,
    /// A save writes a field hidden by its `visibleWhen` rule.
    SavesHidden,
    /// The upload call checks the save ability before the field name.
    UploadAbilityFirst,
    /// A save attaches its upload tokens without taking them, so they attach again.
    SkipsConsume,
    /// Media are served inline whatever their type.
    MediaInline,
    /// No `SecurityHeaders`: answers carry only the framework's own headers.
    NoSecurityHeaders,
    /// `SecurityHeaders` with a policy that allows inline scripts.
    LooseCsp,
    /// Every answer grants CORS to the `Origin` that asked, with credentials.
    CorsGrant,
    /// Signed media URLs are served without checking the signature.
    SignedUnchecked,
    /// D171: signed media URLs live as long as configured, past the 15-minute clamp.
    SignedLongLife,
    /// A signed media URL is served without `Referrer-Policy: no-referrer`.
    SignedReferrer,
    /// A refused signed media URL answers the application's error page.
    SignedJsonRefusal,
    /// D217: a range on a signed URL served without `Referrer-Policy: no-referrer`.
    SignedRangeNoReferrer,
    /// D217: a range on a redirect-mode signed URL served by the application, not redirected.
    SignedRangeServedLocally,
    /// D217: a range on a signed URL served without verifying the URL.
    SignedRangeSkipsChecks,
    /// D217: a range past the end answered `416` with the size before the signature check.
    SignedRangePastEndBeforeVerify,
    /// D219: a range running past the end served as a part before the signature check.
    SignedRangeTailBeforeVerify,
    /// D143: the fake storage gives its URL a minute whatever expiry it is asked for.
    RedirectLongLife,
    /// D143: the temporary URL points at the next media id.
    RedirectOtherFile,
    /// D143: the `302` goes out without `Cache-Control: no-store`.
    RedirectCacheable,
    /// D143: the fake storage drops the signed `Content-Disposition` override.
    RedirectNoDisposition,
    /// D143: the fake storage forwards the request's query (the signed URL's grant), which
    /// `MediaRedirect` refuses.
    RedirectGrantToStorage,
    /// D143: the request's query appended to the `Location` after `MediaRedirect`.
    RedirectForwardsGrant,
    /// D143: a refused signed media request redirects to the storage instead of the bare `404`.
    RedirectRefusals,
    /// The answer that carries signed URLs may be stored.
    SignedCacheable,
    /// D160: the answer that carries a created secret may be stored.
    SecretCacheable,
    /// D160: the key is stored in plain text and the next load sends the latest one back.
    SecretOnLoad,
    /// D213: the key is stored in plain text and a keyed load sends the latest one back.
    SecretOnKeyedLoad,
    /// D160: a create skips the save ability, so readonly gets a secret.
    SecretToReadonly,
    /// D161: activity and palette cursors open for a day, whatever the case declares.
    CursorNoExpiry,
    /// D161: no `IdleTimeout`: an idle session lives on.
    NoIdleTimeout,
    /// D161: the app counts every widget load as activity.
    WidgetsExtendIdle,
    /// D160: every create hands out the same key.
    SecretReused,
    /// D160: the key starts with the name the actor submitted.
    SecretFromName,
    /// D180: the key is a digest of the submitted body, so a replayed create gets it again.
    SecretFromBody,
    /// D160: the key is stored in plain text and a `422` names the latest one.
    SecretIn422,
    /// Only preflights grant CORS, to any origin (`null` included).
    PreflightGrant,
    /// `SecurityHeaders` and `DocumentHead` sit behind `RequireXitekitHeader`, so its `400`
    /// goes out bare.
    HeadersAfterGate,
    /// No `DocumentHead`: no `X-Robots-Tag`.
    NoDocumentHead,
    /// D169: laravel-rust's CSRF check runs before the session, so a cookieless call is `419`.
    CsrfBeforeSession,
    /// D169: credentialed `POST`s from the `null` origin get a CORS grant.
    NullOriginGrant,
    /// D168: a page visit with the signed-out session's cookies answers `401`, not the redirect.
    SignedOutPage401,
    /// D170: pages name another actor's notifications channel.
    ForeignPageChannel,
    /// The parent form offers the child `create` ref to every actor.
    ChildRefForAll,
    /// A child call reads the handle before checking the child form's ability.
    ChildHandleFirst,
    /// The parent offers one handle for both of a field's refs (D166 item 2).
    ChildSharedHandle,
    /// A sibling child form accepts the handle of another child form (D166 item 3).
    SiblingTakesHandle,
    /// The child's options, resolve, validate, generate and upload calls check the handle's
    /// seal but not the parent again (D179).
    ChildCallSkipsParent,
    /// The child's calls re-check the parent form's abilities but not the parent record's
    /// scope (D179).
    ChildCallSkipsScope,

    /// Media are served without checking the ability.
    MediaNoSee,
    /// D214: a `Range` served before the access decision.
    RangeSkipsAccess,
    /// D214: a refused `Range` with `Content-Range: bytes */<size>`.
    RangeTellsSize,
    /// D214: every `Range` answered with the whole file (conforms).
    RangeIgnored,
    /// D214: a served range whose `Content-Range` total is one byte too many.
    RangeWrongTotal,
    /// D214: a served range one byte later than asked, under the asked `Content-Range`.
    RangeWrongPart,
    /// D214: the whole file with a `Content-Range`.
    RangeWholeWithContentRange,
    /// D216: a served range past the end answered `416` with `Content-Range: bytes */<size>`
    /// (conforms).
    RangePastEnd416,
    /// D216: a range past the end answered `416` with the size before the access decision.
    RangePastEndBeforeAccess,
    /// D216: a served range past the end answered `416` without `Content-Range`.
    RangePastEndNoSize,
    /// D216: a served range past the end answered `416` with a size one byte too many.
    RangePastEndWrongSize,
    /// D216: a served range past the end answered `416` with the file as its body.
    RangePastEndWithBody,
    /// D216: a served range past the end answered `416` with `Cache-Control: max-age=3600`.
    RangePastEndCacheable,
    /// D216: a served range past the end answered `416` with `Access-Control-Allow-Origin: *`.
    RangePastEndCors,
    /// D216: a served range past the end answered `206` with the file's first ten bytes.
    RangePastEndPart,
    /// D218: a range running past the end answered with its unclamped end in `Content-Range`.
    RangeTailUnclamped,
    /// D218: a reversed range answered `416` with the size before the access decision.
    RangeReversedBeforeAccess,
    /// D218: a range running past the end answered `416`.
    RangeTail416,
    /// D218: a reversed range answered as a part.
    RangeReversedPart,
    /// D218: a range running past the end served before the access decision.
    RangeTailBeforeAccess,
    /// D220: a `Range` with `If-Range` answered as a part.
    RangeIfRangeHonoured,
    /// D220: a multi-range answered `206` with its first part.
    RangeMultiFirstPart,
    /// D220: a suffix `bytes=-<n>` answered with the file's first n bytes.
    RangeSuffixAsHead,
    /// D220: a suffix or open-ended range served before the access decision.
    RangeShapedBeforeAccess,
    /// D220: media answers carry an `ETag`.
    MediaEtag,
    /// D223: a child resolve or validate ignores the `key` in its body.
    ChildCallKeyIgnored,
    /// D224: a child generate ignores the `key` in its body.
    ChildGenerateKeyIgnored,
    /// D225: plain-JSON calls under `/_xk/` skip the CSRF check.
    XkWithoutCsrf,
    /// D230: the sign-out skips the CSRF check.
    SignOutWithoutCsrf,
    /// D221: a suffix or open-ended range on a signed URL served before the signature check.
    SignedShapedBeforeVerify,
    /// Widgets ignore the columns their figures read (D167).
    WidgetsIgnoreColumns,
    /// Detail blocks and media cells ignore `see`, masks and `media.see` (D165).
    BlocksUnfiltered,
    /// Detail fields blocks send formatted columns as plain text (D181, D182).
    DetailCellsPlain,
    /// The detail header status ignores its `see`, but not its column's `see` or mask (D183).
    HeaderUnfiltered,
    /// The detail header status ignores its column's mask (D185).
    HeaderMaskedStatus,
    /// Includes take the first 100 related rows before the relation's scope (D186).
    IncludeCapBeforeScope,
    /// Any Inertia visit, partial or full, reads `include=` as a plain-JSON call does (D188).
    InertiaReadsInclude,
    /// A full Inertia visit reads `include=` as a plain-JSON call does; a partial reload does not
    /// (D189).
    VisitReadsInclude,
    /// A document request reads `include=` as a plain-JSON call does (D190).
    DocumentReadsInclude,
    /// `include=` names trimmed of ASCII whitespace only, keeping U+00A0 (D192).
    AsciiTrimsInclude,
    /// `included` holds related rows for every parent in scope, not only the page's (D193).
    IncludeEveryParent,
    /// A to-one include read without the related resource's scope (D194).
    ToOneUnscoped,
    /// A list of the created rows that shows each stored secret (D195).
    SecretOnList,
    /// An Inertia submit of the secret form saves a key and redirects, showing nothing (D197).
    InertiaSavesSecret,
    /// The detail page of a created row titled with the stored plain key (D200).
    SecretOnDetail,
    /// The child's edit save resolves its handle as a save without a key (D201).
    ChildEditSaveAsCreate,
    /// The child's `edit` ref sent without the child's edit ability (D202).
    ChildEditRefWithoutAbility,
    /// The child's `edit` handle resolved without the child's edit ability (D202).
    ChildEditWithoutAbility,
    /// The child's options call answers with the parent record among the options (D204).
    ChildOptionsFromParent,
    /// An `edit` handle loads and saves any child row, outside the child's own scope (D205).
    ChildEditUnscoped,
    /// A percent detail item sent as a fraction of one, not in percent units (D198).
    PercentAsFraction,
    /// D206: an enum item sent with its stored value as its text, not its label.
    EnumValueAsLabel,
    /// D206: a masked enum item sent with its label beside the mask.
    EnumMaskedWithLabel,
    /// D207: a table enum cell sent with its stored value and no label.
    TableEnumWithoutLabel,
    /// D207: a masked table enum cell sent with its label beside the mask.
    TableEnumMaskedWithLabel,
    /// D208: a sort on a column the actor gets masked is applied by its raw values.
    SortsMasked,
    /// D209: the global search term is matched against the case's declared fields, masked ones too.
    SearchesMasked,
    /// D210: media cells of a signed case carry the plain endpoint URL, unsigned.
    CellsUnsigned,
    /// D211: media blocks of a signed case carry the plain endpoint URL, unsigned.
    BlocksUnsigned,
    /// D210: the rows answer of a signed media cells case sent without `no-store`.
    RowsStored,
    /// Refreshing stats are cached privately below their refresh (D110 before D167).
    FiguresCachedPrivately,
    /// The signed media field goes out with signed URLs on its own `see`, without `media.see`.
    MediaSeeAlone,
    /// An unknown media id gets the framework's error answer, unlike a refused one.
    MediaJsonRefusal,
    /// Invalid filter values get no errors: no `table_query_errors` renderer and no
    /// `Page::query_errors`.
    NoQueryErrors,
}

/// The signed-in case actor; `401` without one.
async fn actor<'c>(
    adapter: Adapter,
    request: &Request,
    case: &'c ResourceCase,
) -> laravel::Result<std::borrow::Cow<'c, CaseActor>> {
    let name = request
        .session()?
        .get::<String>(ACTOR_KEY)
        .ok_or_else(|| laravel::abort_with(401, "Unauthenticated."))?;
    let actor = case
        .actors
        .get(&name)
        .ok_or_else(|| laravel::abort_with(401, "Unauthenticated."))?;
    if adapter == Adapter::AccessFromSignIn {
        return Ok(std::borrow::Cow::Borrowed(actor));
    }
    // D153: the user store holds the actor's current access, read on every request.
    let changed = db::table(ACCESS_STORE)
        .filter(col("actor").eq(name.as_str()))
        .limit(1)
        .into_query()
        .select()
        .await?;
    let Some(row) = changed.first() else {
        return Ok(std::borrow::Cow::Borrowed(actor));
    };
    let profile = case
        .actors
        .get(&row.try_get::<String>("profile")?)
        .ok_or_else(|| laravel::Error::msg("an unknown access profile"))?;
    let mut current = actor.clone();
    current.roles.clone_from(&profile.roles);
    current.abilities.clone_from(&profile.abilities);
    current.attributes.clone_from(&profile.attributes);
    Ok(std::borrow::Cow::Owned(current))
}

/// The case application's user store of access changes (D153): actor name → the profile of
/// `actor.json` whose roles, abilities and attributes it now has. Sessions are not touched.
const ACCESS_STORE: &str = "xk_case_access";

/// The actor's notifications channel key: its case `id` as a string (D137).
fn channel_key(actor: &CaseActor) -> String {
    channel_key_of(&actor.id)
}

/// The channel key of an actor id, for the channel authorization and the page alike (D170).
fn channel_key_of(id: &Value) -> String {
    match id {
        Value::String(id) => id.clone(),
        id => id.to_string(),
    }
}

/// The case form on xitekit's builders, authorized for `actor`: a field with `see` is gated
/// with `.can(see)`, so it is not sent to an actor without it.
fn form(case: &CaseForm, actor: &CaseActor, adapter: Adapter) -> Form {
    let mut form = Form::new(case.id.clone(), case.endpoint.clone());
    if let Some(title) = &case.title {
        form = form.title(title.clone());
    }
    for field in &case.fields {
        let mut built = match field.field_type.as_str() {
            "async_select" => Field::async_select(field.name.clone(), field.name.clone()),
            "text" => Field::text(field.name.clone()),
            "textarea" => Field::textarea(field.name.clone()),
            "phone" => Field::phone(field.name.clone()),
            "file" => {
                let accept: Vec<String> = field
                    .rest
                    .get("accept")
                    .map(|accept| serde_json::from_value(accept.clone()).expect("file `accept`"))
                    .unwrap_or_default();
                let mut file = Field::file(field.name.clone(), accept);
                // D154: the size cap and a list of files.
                if let Some(bytes) = field
                    .rest
                    .get("maxSize")
                    .and_then(Value::as_u64)
                    .filter(|_| adapter != Adapter::UploadsUnsized)
                {
                    file = file.max_size(bytes);
                }
                if field.rest.get("multiple") == Some(&Value::Bool(true)) {
                    file.multiple = Some(true);
                }
                if let Some(most) = field.rest.get("maxFiles").and_then(Value::as_u64) {
                    file = file.max_files(u32::try_from(most).expect("maxFiles"));
                }
                file
            }
            "select" => {
                let options: Vec<SelectOption> =
                    serde_json::from_value(field.rest["options"].clone()).expect("select options");
                Field::select(field.name.clone(), options)
            }
            "media_gallery" => {
                Field::new(xitekit_core::FieldType::MediaGallery, field.name.clone())
            }
            "group" | "repeater" => nested(field, actor, adapter),
            other => panic!("the adapter does not build `{other}` fields yet"),
        };
        if let Some(label) = &field.label {
            built = built.label(label.clone());
        }
        if field.required {
            built = built.required();
        }
        if let Some(generator) = field.rest.get("generator") {
            assert_eq!(
                generator["kind"], "slug",
                "the adapter generates slugs only"
            );
            built = built.generator("slug");
        }
        if let Some(depends_on) = field.rest.get("dependsOn") {
            built.depends_on =
                Some(serde_json::from_value(depends_on.clone()).expect("`dependsOn` names"));
        }
        if let Some(see) = field.see.as_ref().filter(|_| adapter != Adapter::NoSee) {
            built = built.can(see.clone());
        }
        let writes = field
            .update
            .as_ref()
            .is_none_or(|update| actor.abilities.contains(update));
        if let Some(update) = field
            .update
            .as_ref()
            .filter(|_| adapter != Adapter::NoUpdate)
        {
            built = built.readonly_unless(actor.abilities.contains(update));
        }
        // D131: the `create` ref only for an actor who may write the field and open the child.
        if let Some(child) = field.rest.get("child")
            && (adapter == Adapter::ChildRefForAll
                || writes
                    && child["ability"]
                        .as_str()
                        .is_some_and(|ability| actor.abilities.iter().any(|held| held == ability)))
        {
            let mut child_ref =
                xitekit_core::FormRef::new(child["form"].as_str().expect("child form").to_owned());
            child_ref.mode = Some(xitekit_core::FormRefMode::Modal);
            // D166 item 2: the `edit` ref, with a handle of its own; D202: only with the
            // child's edit ability too.
            if child["edit"] == true
                && (adapter == Adapter::ChildEditRefWithoutAbility
                    || child["editAbility"]
                        .as_str()
                        .is_none_or(|ability| actor.abilities.iter().any(|held| held == ability)))
            {
                built = built.edit(child_ref.clone());
            }
            built = built.create(child_ref);
        }
        if let Some(sensitive) = field.rest.get("sensitive")
            && adapter != Adapter::Unmasked
            && !sensitive["unmask"]
                .as_str()
                .is_some_and(|unmask| actor.abilities.iter().any(|ability| ability == unmask))
        {
            let mask: Mask = serde_json::from_value(sensitive["mask"].clone()).expect("mask");
            built = built.masked(mask);
            if sensitive["reveal"]
                .as_str()
                .is_some_and(|reveal| actor.abilities.iter().any(|ability| ability == reveal))
            {
                built.revealable = Some(true);
            }
        }
        if field.rest.contains_key("sensitive") {
            built.sensitive = Some(true);
        }
        form = form.field(built);
    }
    form.authorize(&actor.abilities)
}

/// The children a case group or repeater declares.
fn case_children(field: &CaseField) -> Vec<CaseField> {
    serde_json::from_value(field.rest["fields"].clone()).expect("nested `fields`")
}

/// A case group or repeater (D121, D122, D142). A child with `see` is gated; a group child the
/// actor may not update is readonly. A repeater carries no readonly child: it goes readonly
/// whole unless the actor sees and updates every child, so a save never drops values the
/// actor cannot see or change.
fn nested(field: &CaseField, actor: &CaseActor, adapter: Adapter) -> Field {
    let repeater = field.field_type == "repeater";
    let held = |ability: &Option<String>| {
        ability
            .as_ref()
            .is_none_or(|ability| actor.abilities.contains(ability))
    };
    let declared = case_children(field);
    let children: Vec<Field> = declared
        .iter()
        .map(|child| {
            let mut built = match child.field_type.as_str() {
                "text" => Field::text(child.name.clone()),
                "textarea" => Field::textarea(child.name.clone()),
                other => panic!("the adapter does not build `{other}` children yet"),
            };
            if let Some(label) = &child.label {
                built = built.label(label.clone());
            }
            if child.required {
                built = built.required();
            }
            if let Some(see) = child.see.as_ref().filter(|_| adapter != Adapter::NoSee) {
                built = built.can(see.clone());
            }
            if !repeater && adapter != Adapter::NoUpdate && child.update.is_some() {
                built = built.readonly_unless(held(&child.update));
            }
            built
        })
        .collect();
    if !repeater {
        return Field::group(field.name.clone(), children);
    }
    let mut built = Field::repeater(field.name.clone(), children);
    if let Some(max) = field.rest.get("max").and_then(Value::as_u64) {
        built = built.max_rows(u32::try_from(max).expect("a repeater `max`"));
    }
    let edits_all = declared
        .iter()
        .all(|child| held(&child.see) && held(&child.update));
    // Core's `settle` already locks a repeater with a child the actor may not see; the check is
    // repeated so the rule reads whole here.
    if adapter != Adapter::NoUpdate && !edits_all {
        built = built.readonly_unless(false);
    }
    built
}

/// The case scope's conditions for `actor`: none when the actor bypasses the scope.
fn scope_conditions(
    case: &ResourceCase,
    actor: &CaseActor,
    adapter: Adapter,
) -> Vec<(String, Value)> {
    // A case without `scope` (a form over its whole table) has no conditions.
    case.scope
        .as_ref()
        .map_or_else(Vec::new, |scope| conditions(scope, actor, adapter))
}

/// `scope`'s conditions for `actor`: none when the actor bypasses it.
fn conditions(scope: &CaseScope, actor: &CaseActor, adapter: Adapter) -> Vec<(String, Value)> {
    let bypass = adapter == Adapter::NoScope
        || scope
            .bypass
            .as_ref()
            .is_some_and(|ability| actor.abilities.contains(ability));
    if bypass {
        Vec::new()
    } else {
        scope
            .conditions
            .iter()
            .map(|condition| {
                let value = actor
                    .attribute(&condition.actor)
                    .cloned()
                    .unwrap_or_else(|| panic!("actor without `{}`", condition.actor));
                assert!(
                    value.is_i64() || value.is_string(),
                    "scope value of `{}` is neither an integer nor a string",
                    condition.actor
                );
                (condition.column.clone(), value)
            })
            .collect()
    }
}

/// The rows of `table` that meet `conditions`.
fn scoped(table: &str, conditions: &[(String, Value)]) -> Builder {
    let mut query = db::table(table);
    for (column, value) in conditions {
        query = match value {
            Value::Number(number) => query.filter(col(column.as_str()).eq(number.as_i64())),
            Value::String(text) => query.filter(col(column.as_str()).eq(text.clone())),
            other => panic!("unsupported scope value {other}"),
        };
    }
    query
}

/// The case resource's rows in `actor`'s scope, by key, labelled by `label` (D101 item 1).
fn source(case: &ResourceCase, actor: &CaseActor, label: &str, adapter: Adapter) -> ModelOptions {
    let conditions = scope_conditions(case, actor, adapter);
    let table = case.resource.table.clone();
    ModelOptions::scoped(move || scoped(&table, &conditions))
        .value(case.resource.key.clone(), ValueType::Int)
        .label(label.to_owned())
        .order(case.resource.key.clone(), Direction::Asc)
}

/// `GET {form.endpoint}/options/{name}`: a sent `key` through the actor's scope (`404`, D94,
/// D102), the form ability (`403`) before any field lookup, then the field the actor is sent
/// (`404`), then options in the actor's scope.
async fn options(
    adapter: Adapter,
    case: &ResourceCase,
    request: &Request,
    name: &str,
) -> laravel::Result<Json<OptionsResponse>> {
    let access = actor(adapter, request, case).await?;
    let actor = &*access;
    let spec = case.form.as_ref().expect("a form case");
    let records = Records {
        case,
        conditions: scope_conditions(case, actor, adapter),
    };
    let may_save = spec
        .save
        .as_ref()
        .is_none_or(|save| actor.abilities.contains(save));
    if adapter == Adapter::AbilityFirst && !may_save {
        return Err(laravel::abort_with(403, "Forbidden"));
    }
    let options_request = xitekit_laravel_rust::field_options_request(request, &records).await?;
    if !may_save {
        return Err(laravel::abort_with(403, "Forbidden"));
    }
    let form = form(spec, actor, adapter);
    let field = options_request.field(&form, name)?;
    // Dependency values are untrusted (D150): only the field's own dependencies, each checked
    // as that field's value, a readonly one from the record, an unseen one never.
    // The `OptionsDependencyUnseen` control checks the values against a form built without
    // the `see` gates, so a hidden dependency reads as a writable one.
    let unseen_form = self::form(spec, actor, Adapter::NoSee);
    let checked = options_request.query().for_field(
        if adapter == Adapter::OptionsDependencyUnseen {
            &unseen_form
        } else {
            &form
        },
        field,
        options_request.record().map(xitekit_core::Reached::record),
    );
    let query = if adapter == Adapter::OptionsDependencySent {
        options_request.query()
    } else {
        &checked
    };
    let case_source = spec
        .fields
        .iter()
        .find(|case_field| case_field.name == field.name)
        .and_then(|case_field| case_field.source.as_ref())
        .ok_or_else(xitekit_laravel_rust::not_found)?;
    // The search matches the label only (D149); the excluded record comes from the scope's
    // reach, never from the request.
    let term = query.search.as_deref().map(str::trim).unwrap_or_default();
    let mut options =
        if adapter == Adapter::OptionsEngineUnchecked && case_source.engine && !term.is_empty() {
            source(case, actor, &case_source.label, Adapter::NoScope)
        } else {
            source(case, actor, &case_source.label, adapter)
        };
    if case_source.engine {
        // D152: the engine proposes keys for the label only, inside the actor's scope
        // attributes; `engine_hits` keeps those whose current row is in the scope, labelled
        // from the row. No or a blank term is the SQL list.
        if !term.is_empty() {
            let only =
                (adapter != Adapter::OptionsEngineAnyField).then_some(case_source.label.as_str());
            let hits = table::engine_query_in(
                adapter,
                &scope_conditions(case, actor, adapter),
                only,
                term,
                1000,
            )
            .await?;
            options = options.engine_hits(hits);
        }
    } else if adapter != Adapter::OptionsSearchIgnored {
        options = if adapter == Adapter::OptionsSearchAnyColumn {
            options.search([case_source.label.clone(), "internal_code".to_owned()])
        } else {
            options.search([case_source.label.clone()])
        };
    }
    if adapter != Adapter::OptionsDependencyIgnored {
        for (dependency, column) in &case_source.filter {
            let column = column.clone();
            options = options.depends_on(dependency.clone(), move |query, value| {
                value
                    .value()
                    .map(|value| query.filter(col(column.as_str()).eq(value.to_owned())))
            });
        }
    }
    if case_source.exclude_self
        && adapter != Adapter::OptionsKeepSelf
        && let Some(record) = options_request.record()
    {
        options = options.exclude([form::record_id(record.key())]);
    }
    xitekit_laravel_rust::options_answer(&options, query).await
}

/// The case resource's records in the actor's scope, with the stored values of the form's
/// fields (D70, D102). The key column is an integer one, as in the spec's dataset; a decimal
/// string key reads as that integer, as `PUT {endpoint}/{key}` would.
struct Records<'c> {
    case: &'c ResourceCase,
    conditions: Vec<(String, Value)>,
}

impl xitekit_core::Scope for Records<'_> {
    type Record = Map<String, Value>;
    type Error = laravel::Error;

    async fn reach(&self, key: &Key) -> laravel::Result<Option<Map<String, Value>>> {
        let id = match key {
            Key::Int(id) => id.get(),
            Key::Str(text) => match Key::from_url(text) {
                Some(Key::Int(id)) => id.get(),
                _ => return Ok(None),
            },
        };
        let fields: Vec<&CaseField> = self
            .case
            .form
            .iter()
            .flat_map(|form| &form.fields)
            .collect();
        let key_column = self.case.resource.key.as_str();
        let rows = scoped(&self.case.resource.table, &self.conditions)
            .filter(col(key_column).eq(id))
            .limit(1)
            .into_query()
            .select()
            .await?;
        let Some(row) = rows.first() else {
            return Ok(None);
        };
        let mut stored = Map::new();
        let columns = row.column_names();
        for field in fields {
            let name = field.name.as_str();
            // A group child is stored in column `<group>_<child>`.
            if field.field_type == "group" {
                let mut group = Map::new();
                for child in case_children(field) {
                    let column = format!("{name}_{}", child.name);
                    let value = row.try_get::<Option<String>>(column.as_str())?;
                    group.insert(child.name, value.map_or(Value::Null, Value::String));
                }
                stored.insert(field.name.clone(), Value::Object(group));
                continue;
            }
            if !columns.contains(&name) {
                continue;
            }
            let value = match field.field_type.as_str() {
                "async_select" => row.try_get::<Option<i64>>(name)?.map(Value::from),
                "repeater" => row
                    .try_get::<Option<String>>(name)?
                    .map(|text| serde_json::from_str(&text).unwrap_or(Value::Null)),
                "phone" => row
                    .try_get::<Option<String>>(name)?
                    .map(|number| serde_json::json!({"number": number})),
                _ => row.try_get::<Option<String>>(name)?.map(Value::String),
            };
            stored.insert(field.name.clone(), value.unwrap_or(Value::Null));
        }
        Ok(Some(stored))
    }
}

/// The adapter's rules (the case's DSL): `required`, a `select` value among its options, a
/// phone number that is E.164-shaped.
fn rule_errors(field: &Field, values: &Map<String, Value>) -> ValidationError {
    let label = field.label.clone().unwrap_or_else(|| field.name.clone());
    let value = values.get(&field.name).unwrap_or(&Value::Null);
    if field.is_nested() {
        return nested_errors(field, value, &field.name, ValidationError::new());
    }
    let blank = match value {
        Value::Null => true,
        Value::String(text) => text.trim().is_empty(),
        _ => false,
    };
    let errors = ValidationError::new();
    if blank {
        return if field.required == Some(true) {
            errors.error(field.name.clone(), format!("{label} is required."))
        } else {
            errors
        };
    }
    let valid = match field.field_type {
        FieldType::Select => field
            .options
            .iter()
            .flatten()
            .any(|option| option.value == *value),
        FieldType::Phone => value["number"].as_str().is_some_and(|number| {
            number.strip_prefix('+').is_some_and(|digits| {
                (8..=15).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit())
            })
        }),
        _ => true,
    };
    if valid {
        errors
    } else {
        errors.error(field.name.clone(), format!("{label} is invalid."))
    }
}

/// The rules of a group or repeater as saved (stored values stand in for the children it does
/// not write): each written child under its dotted path (`address.city`, `lines.0.sku`), a
/// repeater that is no list or has more than `max` rows under the field's own. The shape of the
/// value as sent is checked first ([`sent_shape_error`]): the saved value of a group is always
/// an object.
fn nested_errors(
    field: &Field,
    value: &Value,
    key: &str,
    mut errors: ValidationError,
) -> ValidationError {
    let label = field.label.clone().unwrap_or_else(|| field.name.clone());
    let rows: Vec<(String, &Map<String, Value>)> = match (field.field_type, value) {
        (FieldType::Group, Value::Null) => Vec::new(),
        (FieldType::Group, Value::Object(object)) => vec![(key.to_owned(), object)],
        (FieldType::Repeater, Value::Array(rows))
            if rows.len() <= field.row_bounds().1 as usize =>
        {
            let mut objects = Vec::new();
            for (index, row) in rows.iter().enumerate() {
                let Value::Object(object) = row else {
                    return errors.error(key.to_owned(), format!("{label} is invalid."));
                };
                objects.push((format!("{key}.{index}"), object));
            }
            objects
        }
        _ => return errors.error(key.to_owned(), format!("{label} is invalid.")),
    };
    for (row_key, object) in rows {
        for child in field.children().iter().filter(|child| child.is_written()) {
            let child_key = format!("{row_key}.{}", child.name);
            let child_label = child.label.clone().unwrap_or_else(|| child.name.clone());
            match object.get(&child.name).unwrap_or(&Value::Null) {
                Value::Null if child.required == Some(true) => {
                    errors = errors.error(child_key, format!("{child_label} is required."));
                }
                Value::String(text) if text.trim().is_empty() && child.required == Some(true) => {
                    errors = errors.error(child_key, format!("{child_label} is required."));
                }
                Value::Null | Value::String(_) => {}
                _ => errors = errors.error(child_key, format!("{child_label} is invalid.")),
            }
        }
    }
    errors
}

/// `field` as sent in a shape it cannot take: a group that is no object, a repeater that is no
/// list (`null` only for a group).
pub(super) fn sent_shape_error(field: &Field, sent: Option<&Value>) -> Option<ValidationError> {
    let fits = match (field.field_type, sent) {
        (_, None) | (FieldType::Group, Some(Value::Null | Value::Object(_))) => true,
        (FieldType::Repeater, Some(Value::Array(_))) => true,
        (FieldType::Group | FieldType::Repeater, Some(_)) => false,
        _ => true,
    };
    let label = field.label.clone().unwrap_or_else(|| field.name.clone());
    (!fits)
        .then(|| ValidationError::new().error(field.name.clone(), format!("{label} is invalid.")))
}

/// `POST {form.endpoint}/validate` (D70, D102): a sent key is reached through the actor's
/// scope (`404`) before the save ability (`403`), with or without a key; a field the actor's
/// save would not write answers `{errors: {}}` whatever was sent.
async fn validate(
    adapter: Adapter,
    case: &ResourceCase,
    mut request: Request,
) -> laravel::Result<Response> {
    let access = actor(adapter, &request, case).await?;
    let actor = &*access;
    let spec = case.form.as_ref().expect("a form case");
    let may_save = spec
        .save
        .as_ref()
        .is_none_or(|save| actor.abilities.contains(save));
    if adapter == Adapter::AbilityFirst && !may_save {
        return Err(laravel::abort_with(403, "Forbidden"));
    }
    let records = Records {
        case,
        conditions: scope_conditions(case, actor, adapter),
    };
    let live = xitekit_laravel_rust::validate_request(&mut request, &records).await?;
    let checked = adapter != Adapter::AbilityOnRecord || live.record().is_some();
    if checked && !may_save {
        return Err(laravel::abort_with(403, "Forbidden"));
    }
    let form = form(spec, actor, adapter);
    let Some(field) = live.request().target(&form) else {
        return xitekit_laravel_rust::validate_answer(
            &live.request().field,
            &ValidationError::new(),
        );
    };
    let stored = live
        .record()
        .map(|record| record.record().clone())
        .unwrap_or_default();
    let values = live.request().values_for_rules(&form, &stored);
    let errors = sent_shape_error(field, live.request().values.get(&field.name))
        .unwrap_or_else(|| rule_errors(field, &values));
    if adapter == Adapter::WithMessage && !errors.is_empty() {
        return Err(xitekit_laravel_rust::invalid(&errors));
    }
    xitekit_laravel_rust::validate_answer(&field.name, &errors)
}

/// `text` as a slug: lowercase ASCII letters and digits, other runs one `-`.
fn slug(text: &str) -> String {
    text.to_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

/// `POST {form.endpoint}/generate/{name}` (D81): the key reached through the actor's scope
/// (`404`) before the save ability (`403`), then only a field the save would write (`404`
/// otherwise); the slug comes from the values the save would use, so a name the actor may not
/// write comes from the stored record, and a missing or blank sent name is a `422` under it
/// (D146). A unique generator suffixes past values of rows inside the actor's scope only.
async fn generate(
    adapter: Adapter,
    case: &ResourceCase,
    mut request: Request,
    name: &str,
) -> laravel::Result<Response> {
    let access = actor(adapter, &request, case).await?;
    let actor = &*access;
    let spec = case.form.as_ref().expect("a form case");
    let records = Records {
        case,
        conditions: scope_conditions(case, actor, adapter),
    };
    let generation = xitekit_laravel_rust::generate_request(&mut request, &records).await?;
    if spec
        .save
        .as_ref()
        .is_some_and(|save| !actor.abilities.contains(save))
    {
        return Err(laravel::abort_with(403, "Forbidden"));
    }
    let form = form(spec, actor, adapter);
    let field = generation
        .request()
        .target(&form, name)
        .ok_or_else(xitekit_laravel_rust::not_found)?;
    let stored = generation
        .record()
        .map(|record| record.record().clone())
        .unwrap_or_default();
    let values = generation.request().values_for_generator(&form, &stored);
    let generator = &spec
        .fields
        .iter()
        .find(|case_field| case_field.name == name)
        .expect("a generator field")
        .rest["generator"];
    let from = generator["from"].as_str().expect("a generator input");
    let source = match generation.request().input(&form, &values, from) {
        Ok(source) => source,
        Err(_) if adapter == Adapter::GeneratorBlankSlug => "",
        Err(errors) => return xitekit_laravel_rust::generate_invalid(from, &errors),
    };
    let mut value = slug(source);
    if generator["unique"] == true {
        value = unique_value(
            &value,
            taken_values(
                case,
                actor,
                adapter,
                name,
                &value,
                generation.record().map(xitekit_core::Reached::key),
            )
            .await?,
        );
    }
    xitekit_laravel_rust::generate_answer(field, value)
}

/// The values of column `name` starting with `base` on rows inside the actor's scope, the
/// reached record left out by its key as the scope read it (D146 item 2).
async fn taken_values(
    case: &ResourceCase,
    actor: &CaseActor,
    adapter: Adapter,
    name: &str,
    base: &str,
    key: Option<&Key>,
) -> laravel::Result<Vec<String>> {
    let conditions = if adapter == Adapter::GeneratorUniqueUnscoped {
        Vec::new()
    } else {
        scope_conditions(case, actor, adapter)
    };
    let mut query = scoped(&case.resource.table, &conditions).filter(col(name).starts_with(base));
    let id = match key.filter(|_| adapter != Adapter::GeneratorUniqueSelf) {
        Some(Key::Int(id)) => Some(id.get()),
        Some(Key::Str(text)) => match Key::from_url(text) {
            Some(Key::Int(id)) => Some(id.get()),
            _ => None,
        },
        None => None,
    };
    if let Some(id) = id {
        query = query.filter(col(case.resource.key.as_str()).ne(id));
    }
    let mut taken = Vec::new();
    for row in query.into_query().select().await? {
        if let Some(value) = row.try_get::<Option<String>>(name)? {
            taken.push(value);
        }
    }
    Ok(taken)
}

/// A case field's `visibleWhen` (the case DSL's `displayIf`): the field it reads and the values
/// that show it.
fn visible_when(field: &CaseField) -> Option<(&str, &[Value])> {
    let rule = field.rest.get("visibleWhen")?;
    Some((
        rule["field"].as_str().expect("`visibleWhen.field`"),
        rule["in"].as_array().expect("`visibleWhen.in`"),
    ))
}

/// The inputs of a case field's rules: its `dependsOn` and its `visibleWhen` field.
fn inputs(field: &CaseField) -> Vec<&str> {
    let mut inputs: Vec<&str> = field
        .rest
        .get("dependsOn")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    if let Some((name, _)) = visible_when(field)
        && !inputs.contains(&name)
    {
        inputs.push(name);
    }
    inputs
}

/// `POST {form.endpoint}/resolve` (D94, D103): the key and ability order of live validation;
/// then nothing for a change the actor cannot write; else every dependent of the change the
/// actor is sent whose other inputs it sees unmasked (a readonly input reads the stored
/// value), a `visibleWhen` dependent of the change with the visibility the sent value gives
/// it, each cleared to `null`.
async fn resolve(
    adapter: Adapter,
    case: &ResourceCase,
    mut request: Request,
) -> laravel::Result<Json<ResolveResponse>> {
    let access = actor(adapter, &request, case).await?;
    let actor = &*access;
    let spec = case.form.as_ref().expect("a form case");
    let records = Records {
        case,
        conditions: scope_conditions(case, actor, adapter),
    };
    let may_save = spec
        .save
        .as_ref()
        .is_none_or(|save| actor.abilities.contains(save));
    if adapter == Adapter::AbilityFirst && !may_save {
        return Err(laravel::abort_with(403, "Forbidden"));
    }
    let live = xitekit_laravel_rust::resolve_request(&mut request, &records).await?;
    if !may_save {
        return Err(laravel::abort_with(403, "Forbidden"));
    }
    let mut form = form(spec, actor, adapter);
    let resolve = live.request();
    let stored = live
        .record()
        .map(|record| record.record().clone())
        .unwrap_or_default();
    let changed = resolve.changed.as_str();
    if let Some(field) = spec.fields.iter().find(|field| field.name == changed) {
        assert!(
            visible_when(field).is_none(),
            "a change of a field with its own `visibleWhen` is not modelled (D103)"
        );
    }
    if adapter != Adapter::ResolvesAnything && resolve.changed_field(&form).is_none() {
        return Ok(Json(ResolveResponse::empty()));
    }
    let values = if adapter == Adapter::ResolvesAnything {
        resolve.values.clone()
    } else {
        resolve.values_for_rules(&form, &stored)
    };
    let mut dependents = Vec::new();
    for dependent in &spec.fields {
        if dependent.name == changed || !inputs(dependent).contains(&changed) {
            continue;
        }
        let mut moved = ResolveDependent::new(dependent.name.clone()).patch(Value::Null);
        if let Some((name, shown)) = visible_when(dependent) {
            let visible = adapter == Adapter::NoVisibility
                || values.get(name).is_some_and(|value| shown.contains(value));
            moved = moved.display_if(name, visible);
        }
        dependents.push(moved);
    }
    if adapter == Adapter::ResolvesAnything {
        // Skips the request check: any change is treated as writable.
        for field in &mut form.fields {
            if field.name == changed {
                field.readonly = None;
                field.masked = None;
            }
        }
    }
    Ok(Json(resolve.answer(&form, dependents)))
}

/// A text or integer column as text.
fn text(row: &db::Row, column: &str) -> laravel::Result<Option<String>> {
    match row.try_get::<Option<String>>(column) {
        Ok(text) => Ok(text),
        Err(_) => Ok(row
            .try_get::<Option<i64>>(column)?
            .map(|int| int.to_string())),
    }
}

/// The actor's own notifications (D104): the owner column holds the actor's `id`.
fn own_notifications(case: &ResourceCase, actor: &CaseActor, adapter: Adapter) -> Builder {
    let inbox = case.notifications.as_ref().expect("a notifications case");
    if adapter == Adapter::EveryInbox {
        return db::table(inbox.table.as_str());
    }
    let id = actor.attribute("id").cloned().expect("an actor id");
    scoped(&inbox.table, &[(inbox.owner.clone(), id)])
}

/// The badges the actor's menu shows (`see`), each the count of the case resource's rows in
/// the actor's scope that meet its conditions; `0` is no badge.
async fn menu_badges(
    case: &ResourceCase,
    actor: &CaseActor,
    adapter: Adapter,
    mut page: NotificationsPage,
) -> laravel::Result<NotificationsPage> {
    let inbox = case.notifications.as_ref().expect("a notifications case");
    let mut menu = Menu::new();
    for badge in &inbox.badges {
        let mut item = MenuItem::new(badge.id.clone(), badge.id.clone(), "/items");
        if adapter != Adapter::EveryBadge {
            item = item.can(badge.see.clone());
        }
        menu = menu.item(item);
        let mut rows = scoped(
            &case.resource.table,
            &scope_conditions(case, actor, adapter),
        );
        for condition in &badge.conditions {
            let column = col(condition.column.as_str());
            assert!(
                condition.values.iter().all(Value::is_string)
                    || condition.values.iter().all(Value::is_i64),
                "a badge condition mixes texts and integers"
            );
            rows = if condition.values.iter().all(Value::is_string) {
                let values: Vec<String> = condition
                    .values
                    .iter()
                    .filter_map(|value| value.as_str().map(str::to_owned))
                    .collect();
                rows.filter(column.is_in(values))
            } else {
                let values: Vec<i64> = condition.values.iter().filter_map(Value::as_i64).collect();
                rows.filter(column.is_in(values))
            };
        }
        let count = rows.count().await?;
        page = page.menu_badge(
            badge.id.clone(),
            (count > 0 || adapter == Adapter::ZeroBadge).then(|| Badge::new(count.to_string())),
        );
    }
    Ok(page.for_menu(&menu.authorize(&actor.abilities)))
}

/// `GET /_xk/notifications?page=` (§8.9, D75, D104, D156): page `N` of the actor's own rows,
/// newest first, `perPage` rows each (all rows on page 1 without it), whether more follow, the
/// unread count of every own row and the badges of its menu on every page, `no-store`; a bare
/// `400` for a malformed page.
async fn notifications(
    adapter: Adapter,
    case: &ResourceCase,
    request: &Request,
) -> laravel::Result<Response> {
    let access = actor(adapter, request, case).await?;
    let actor = &*access;
    let inbox = case.notifications.as_ref().expect("a notifications case");
    let page_number = if adapter == Adapter::AnyPage {
        request
            .uri()
            .query()
            .and_then(|query| query.strip_prefix("page="))
            .and_then(|page| page.parse::<i64>().ok())
            .map_or(1, |page| u32::try_from(page.max(1)).unwrap_or(1))
    } else {
        xitekit_laravel_rust::notifications_page(request)?
    };
    let per_page = inbox.per_page.map(u64::from);
    let mut rows = own_notifications(case, actor, adapter)
        .select([
            col(inbox.key.as_str()),
            col(inbox.title.as_str()),
            col(inbox.message.as_deref().unwrap_or(inbox.title.as_str())),
            col(inbox.url.as_str()),
            col(inbox.read_at.as_str()),
            col(inbox.created_at.as_str()),
        ])
        .order_by(col(inbox.created_at.as_str()).order(Direction::Desc))
        .order_by(col(inbox.key.as_str()).order(Direction::Desc));
    if let Some(size) = per_page {
        let offset = (u64::from(page_number) - 1).saturating_mul(size);
        let offset = if adapter == Adapter::PageOffByOne {
            offset.saturating_sub(1)
        } else {
            offset
        };
        rows = rows.offset(offset).limit(size + 1);
    } else if page_number > 1 {
        rows = rows.limit(0);
    }
    let mut rows = rows.into_query().select().await?;
    let has_more = per_page.is_some_and(|size| rows.len() as u64 > size);
    if let Some(size) = per_page {
        rows.truncate(usize::try_from(size).expect("a page size"));
    }
    let mut items = Vec::new();
    for row in &rows {
        let id = text(row, &inbox.key)?.expect("a notification key");
        let title = text(row, &inbox.title)?.unwrap_or_default();
        let created_at = text(row, &inbox.created_at)?.unwrap_or_default();
        let mut item = Notification::new(id, title, created_at);
        if let Some(column) = &inbox.message
            && let Some(message) = text(row, column)?
        {
            item = item.message(message);
        }
        item.url = Some(
            text(row, &inbox.url)?
                .map(LocalHref::parse)
                .transpose()
                .map_err(|_| laravel::abort_with(500, "Server Error"))?,
        );
        if text(row, &inbox.read_at)?.is_some() {
            item = item.read();
        }
        items.push(item);
    }
    let unread = own_notifications(case, actor, adapter)
        .filter(col(inbox.read_at.as_str()).is_null())
        .count()
        .await?;
    let page = NotificationsPage::new(items, u32::try_from(unread).expect("an unread count"))
        .has_more(has_more);
    let page = menu_badges(case, actor, adapter, page).await?;
    if adapter == Adapter::Cacheable {
        return Ok(cacheable(Json(page).into_response()));
    }
    xitekit_laravel_rust::notifications_answer(&page)
}

/// `POST /_xk/notifications/{id}/read` (D104): `204` for the actor's own row, stamped once;
/// `404` for any other id, another actor's or unknown alike.
async fn read_notification(
    adapter: Adapter,
    case: &ResourceCase,
    request: &Request,
    id: String,
) -> laravel::Result<Response> {
    let access = actor(adapter, request, case).await?;
    let actor = &*access;
    let inbox = case.notifications.as_ref().expect("a notifications case");
    let own =
        own_notifications(case, actor, adapter).filter(col(inbox.key.as_str()).eq(id.clone()));
    if own.count().await? == 0 {
        if adapter == Adapter::RefusedReadStamps {
            db::table(inbox.table.as_str())
                .filter(col(inbox.key.as_str()).eq(id.clone()))
                .update(Values::new().set(inbox.read_at.as_str(), now()))
                .await?;
        }
        if adapter == Adapter::TellsOwners
            && db::table(inbox.table.as_str())
                .filter(col(inbox.key.as_str()).eq(id.clone()))
                .count()
                .await?
                > 0
        {
            return Err(laravel::abort_with(404, "Not yours."));
        }
        if adapter == Adapter::HeaderTellsOwners
            && db::table(inbox.table.as_str())
                .filter(col(inbox.key.as_str()).eq(id.clone()))
                .count()
                .await?
                > 0
        {
            let mut response = xitekit_laravel_rust::not_found().into_response();
            response
                .headers_mut()
                .insert("x-reason", laravel::http::HeaderValue::from_static("owned"));
            return Ok(response);
        }
        if adapter == Adapter::RequestIdTellsOwners
            && db::table(inbox.table.as_str())
                .filter(col(inbox.key.as_str()).eq(id.clone()))
                .count()
                .await?
                > 0
        {
            // Fresh, but its shape says the id exists.
            let id = format!("own-{}", laravel::str::random(8));
            let mut response = xitekit_laravel_rust::not_found().into_response();
            response.headers_mut().insert(
                "x-request-id",
                laravel::http::HeaderValue::from_str(&id).expect("an id"),
            );
            return Ok(response);
        }
        if adapter == Adapter::TracedRefusal {
            static TRACE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let trace = TRACE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            return Err(laravel::abort_with(
                404,
                format!("Not found (trace {trace})."),
            ));
        }
        return Err(xitekit_laravel_rust::not_found());
    }
    let own = if adapter == Adapter::Restamps {
        own
    } else {
        own.filter(col(inbox.read_at.as_str()).is_null())
    };
    own.update(Values::new().set(inbox.read_at.as_str(), now()))
        .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// `POST /_xk/notifications/read-all` (D104): stamps only the actor's own unread rows.
async fn read_all(
    adapter: Adapter,
    case: &ResourceCase,
    request: &Request,
) -> laravel::Result<StatusCode> {
    let access = actor(adapter, request, case).await?;
    let actor = &*access;
    let inbox = case.notifications.as_ref().expect("a notifications case");
    let rows = if adapter == Adapter::ReadAllEveryone {
        db::table(inbox.table.as_str())
    } else {
        own_notifications(case, actor, adapter)
    };
    rows.filter(col(inbox.read_at.as_str()).is_null())
        .update(Values::new().set(inbox.read_at.as_str(), now()))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /_xk/palette` (D79, D105, D148): after the header check (`400`,
/// `RequireXitekitHeader`), `403` without the palette ability, then for each module the actor
/// may see, the first `pageSize` rows in its scope where a column it may match contains the
/// term, by key. A module with more rows in scope gets a sealed cursor holding the last key (the
/// case key is an integer); a next-page call re-runs the same scoped, unmasked search after
/// that key.
async fn palette(
    adapter: Adapter,
    case: &ResourceCase,
    request: &Request,
) -> laravel::Result<Response> {
    let access = actor(adapter, request, case).await?;
    let actor = &*access;
    let spec = case.palette.as_ref().expect("a palette case");
    if adapter != Adapter::NoPaletteAbility && !actor.abilities.contains(&spec.ability) {
        return Err(laravel::abort_with(403, "Forbidden"));
    }
    let mut settings = PaletteSettings::search();
    if let Some(length) = spec.min_length {
        settings = settings.min_length(length);
    }
    let search = xitekit_laravel_rust::palette_request_within(
        request,
        &actor.name_in_case,
        &settings,
        cursor_lifetime(adapter, spec.cursor_minutes.map(u64::from)),
    )?;
    let own = (adapter == Adapter::OwnTerm)
        .then(|| PaletteRequest::parse(request.uri().query().unwrap_or_default(), 1))
        .flatten();
    let q = match (&search, &own) {
        (_, Some(own)) => own.q.clone(),
        (Some(search), None) => search.q().to_owned(),
        (None, None) => {
            return xitekit_laravel_rust::palette_answer(&PaletteResponse::empty());
        }
    };
    let key = case.resource.key.as_str();
    let page_size: u8 = match spec.page_size {
        Some(size) if adapter != Adapter::PalettePageSizeIgnored => size,
        _ => 50,
    };
    let mut answer = PaletteResponse::empty();
    for module in &spec.modules {
        let may_see = adapter == Adapter::NoSee || actor.abilities.contains(&module.see);
        let after = match search.as_ref().map(|search| search.wants(&module.id)) {
            None | Some(Some(None)) => None,
            Some(Some(Some(cursor))) => Some(
                cursor
                    .parse::<i64>()
                    .map_err(|_| laravel::abort_with(500, "Server Error"))?,
            ),
            Some(None) => continue,
        };
        if !may_see {
            continue;
        }
        let matches: Vec<db::Condition> = module
            .search
            .iter()
            .filter(|column| {
                adapter == Adapter::Unmasked
                    || (adapter == Adapter::PaletteNextUnmasked && after.is_some())
                    || column
                        .unmask
                        .as_ref()
                        .is_none_or(|ability| actor.abilities.contains(ability))
            })
            .map(|column| {
                let column = col(column.column.as_str());
                if adapter == Adapter::Wildcards {
                    column.like(format!("%{q}%"))
                } else {
                    column.contains(&q)
                }
            })
            .collect();
        let unscoped_page = adapter == Adapter::PaletteNextUnscoped && after.is_some();
        let conditions = if unscoped_page {
            Vec::new()
        } else {
            scope_conditions(case, actor, adapter)
        };
        let mut query = scoped(&case.resource.table, &conditions).filter(db::any(matches.clone()));
        if let Some(after) = after {
            query = query.filter(col(key).gt(after));
        }
        // One row past the page tells whether more remain inside the scope.
        let mut rows = query
            .order_by(col(key).order(Direction::Asc))
            .limit(u64::from(page_size) + 1)
            .into_query()
            .select()
            .await?;
        let mut more = rows.len() > usize::from(page_size);
        rows.truncate(usize::from(page_size));
        if adapter == Adapter::PaletteMoreUnscoped {
            let last: Option<i64> = match rows.last() {
                Some(row) => text(row, key)?.and_then(|id| id.parse().ok()),
                None => None,
            };
            if let Some(last) = last {
                more = db::table(case.resource.table.as_str())
                    .filter(db::any(matches))
                    .filter(col(key).gt(last))
                    .count()
                    .await?
                    > 0;
            }
        }
        let mut items = Vec::new();
        let mut last = None;
        for row in &rows {
            let id = text(row, key)?.expect("a row key");
            last = Some(id.clone());
            let url = LocalHref::parse(
                module.url.replace(
                    "{key}",
                    &xitekit_core::path_segment(&id)
                        .ok_or_else(|| laravel::abort_with(500, "Server Error"))?,
                ),
            )
            .map_err(|_| laravel::abort_with(500, "Server Error"))?;
            let title = text(row, &module.title_column)?.unwrap_or_default();
            let mut item = PaletteResult::link(id, title, url);
            if let Some(column) = &module.subtitle_column
                && let Some(subtitle) = text(row, column)?
            {
                item = item.subtitle(subtitle);
            }
            items.push(item);
        }
        if !items.is_empty() {
            let page = PaletteModule::new(module.id.clone(), module.title.clone(), items);
            answer = answer.module(match (&search, last) {
                (Some(search), Some(last)) if more => search.next_page(page, last)?,
                _ => page,
            });
        }
    }
    match search {
        _ if adapter == Adapter::Cacheable => Ok(cacheable(Json(answer).into_response())),
        Some(search) => search.answer(answer),
        None => Ok(Json(answer).into_response()),
    }
}

/// The `CorsGrant` adapters: the `Origin` that asked may read the answer (every one, or the
/// preflights only), cookies included.
struct CorsGrant {
    preflights_only: bool,
    null_only: bool,
}

impl laravel::http::Middleware for CorsGrant {
    async fn handle(
        &self,
        request: laravel::http::Request,
        next: laravel::http::Next,
    ) -> laravel::Result<Response> {
        let preflight = request.method() == laravel::http::Method::OPTIONS;
        let origin = request
            .headers()
            .get(laravel::http::header::ORIGIN)
            .cloned();
        let mut response = next.run(request).await;
        if let Some(origin) = origin
            .filter(|_| preflight || !self.preflights_only)
            .filter(|origin| !self.null_only || (!preflight && origin == "null"))
        {
            let headers = response.headers_mut();
            headers.insert(laravel::http::header::ACCESS_CONTROL_ALLOW_ORIGIN, origin);
            headers.insert(
                laravel::http::header::ACCESS_CONTROL_ALLOW_CREDENTIALS,
                laravel::http::HeaderValue::from_static("true"),
            );
        }
        Ok(response)
    }
}

/// The case's sign-in page (`signOut.redirect`, D162), when it declares one.
fn sign_in_page(case: &ResourceCase) -> Option<&'static str> {
    let page = case.input.pointer("/signOut/redirect")?.as_str()?;
    Some(page.to_owned().leak())
}

/// D168: an app page answered `401` (no actor in the session) becomes the bare `302` to the
/// sign-in page, as `Authenticate` sends a guest; `/_xk/` calls keep their `401`.
struct GuestPagesRedirect(&'static str);

impl laravel::http::Middleware for GuestPagesRedirect {
    async fn handle(
        &self,
        request: laravel::http::Request,
        next: laravel::http::Next,
    ) -> laravel::Result<Response> {
        let page = request.method() == laravel::http::Method::GET
            && !request.path().starts_with("/_xk/")
            && xitekit_laravel_rust::Client::of(&request) != xitekit_laravel_rust::Client::Json;
        let response = next.run(request).await;
        if !page || response.status() != laravel::http::StatusCode::UNAUTHORIZED {
            return Ok(response);
        }
        let mut redirect = Response::default();
        *redirect.status_mut() = laravel::http::StatusCode::FOUND;
        redirect.headers_mut().insert(
            laravel::http::header::LOCATION,
            laravel::http::HeaderValue::from_static(self.0),
        );
        Ok(redirect)
    }
}

/// A browser may keep it: `SecurityHeaders` keeps a `Cache-Control` the handler set.
fn cacheable(mut response: Response) -> Response {
    response.headers_mut().insert(
        laravel::http::header::CACHE_CONTROL,
        laravel::http::HeaderValue::from_static("private, max-age=60"),
    );
    response
}

/// The demo's audit log of the cases: one JSON entry per row, in the order written.
const AUDIT_LOG: &str = "xk_case_audit";

async fn write_audit(entry: &xitekit_core::AuditEntry) -> laravel::Result<()> {
    let seq = db::table(AUDIT_LOG).count().await?;
    db::table(AUDIT_LOG)
        .insert(
            Values::new()
                .set("seq", i64::try_from(seq).expect("a count") + 1)
                .set(
                    "entry",
                    serde_json::to_string(entry).expect("an audit entry"),
                ),
        )
        .await?;
    Ok(())
}

/// D161: the cursor lifetime a case declares (`detail.cursorMinutes`, `palette.cursorMinutes`),
/// else the default.
fn cursor_lifetime(adapter: Adapter, minutes: Option<u64>) -> xitekit_laravel_rust::CursorLifetime {
    if adapter == Adapter::CursorNoExpiry {
        return xitekit_laravel_rust::CursorLifetime::minutes(
            xitekit_laravel_rust::MAX_CURSOR_MINUTES,
        );
    }
    minutes
        .and_then(|minutes| u32::try_from(minutes).ok())
        .map_or_else(
            xitekit_laravel_rust::CursorLifetime::default,
            xitekit_laravel_rust::CursorLifetime::minutes,
        )
}

fn now() -> String {
    laravel::now()
        .timestamp()
        .strftime("%Y-%m-%dT%H:%M:%SZ")
        .to_string()
}

/// The case seed (written for SQLite) for `engine`. MySQL cannot key a `TEXT` column, so a
/// text primary key becomes `VARCHAR(191)`; an `INTEGER PRIMARY KEY` numbers new rows only
/// with `AUTO_INCREMENT` there (SQLite does it by itself); `lines` is a reserved word.
/// PostgreSQL numbers them through an identity column, moved past the seeded ids. The change
/// log's JSON columns are JSON there, as in the activitylog migrations (D249).
fn portable_seed(seed: &str, engine: xitekit_laravel_rust::testing::TestEngine) -> String {
    use xitekit_laravel_rust::testing::TestEngine;
    match engine {
        TestEngine::Mysql => seed
            .replace("TEXT PRIMARY KEY", "VARCHAR(191) PRIMARY KEY")
            .replace("INTEGER PRIMARY KEY", "INTEGER PRIMARY KEY AUTO_INCREMENT")
            .replace("  lines TEXT", "  `lines` TEXT")
            .replace(", lines,", ", `lines`,")
            .replace("attribute_changes TEXT", "attribute_changes JSON")
            .replace("properties TEXT", "properties JSON"),
        TestEngine::Postgres => {
            seed.replace(
                "INTEGER PRIMARY KEY",
                "INTEGER GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY",
            )
            .replace("attribute_changes TEXT", "attribute_changes JSONB")
            .replace("properties TEXT", "properties JSONB")
                + PAST_SEEDED_IDS
        }
        _ => seed.to_owned(),
    }
}

/// Moves every identity column of the schema past its largest seeded value.
const PAST_SEEDED_IDS: &str = "
DO $$
DECLARE r record;
BEGIN
  FOR r IN SELECT table_name, column_name FROM information_schema.columns
           WHERE is_identity = 'YES' AND table_schema = current_schema() LOOP
    EXECUTE format(
      'SELECT setval(pg_get_serial_sequence(%L, %L), COALESCE((SELECT max(%I) FROM %I), 0) + 1, false)',
      r.table_name, r.column_name, r.column_name, r.table_name);
  END LOOP;
END $$;
";

/// The case sign-in: a new session for the actor, with the per-login secret (cursors, D99).
fn sign_in(
    adapter: Adapter,
    case: &ResourceCase,
    request: &Request,
    name: &str,
) -> laravel::Result<&'static str> {
    let actor = case
        .actors
        .get(name)
        .ok_or_else(xitekit_laravel_rust::not_found)?;
    let session = request.session()?;
    session.regenerate()?;
    session.put(ACTOR_KEY, name);
    session.put(USER_KEY, (&actor.id, &actor.name));
    if case.input.get("idleSession").is_some() {
        // What `auth.login` stores, which `IdleTimeout` reads as signed in.
        session.put("_auth.web.id", &actor.id);
    }
    if adapter != Adapter::NoLoginSecret {
        xitekit_laravel_rust::revoke_locked_states(request)?;
    }
    Ok("ok")
}

/// D161: `IdleTimeout` for a case with `idleSession`, every refreshing widget URL passive.
fn idle_timeout(
    adapter: Adapter,
    case: &ResourceCase,
) -> Option<xitekit_laravel_rust::IdleTimeout> {
    let idle = case.input.get("idleSession")?;
    if adapter == Adapter::NoIdleTimeout {
        return None;
    }
    let minutes = idle["minutes"].as_u64().expect("idleSession.minutes");
    let refreshing = case.input["dashboard"]["widgets"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|widget| widget.get("refreshMs").is_some())
        .filter_map(|widget| widget["url"].as_str())
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let refreshing = if adapter == Adapter::WidgetsExtendIdle {
        Vec::new()
    } else {
        refreshing
    };
    Some(
        xitekit_laravel_rust::IdleTimeout::new(std::time::Duration::from_secs(minutes * 60))
            .login_page(idle["login"].as_str().expect("idleSession.login"))
            .passive_paths(refreshing),
    )
}

/// `WidgetsExtendIdle`: an activity tracker of its own that counts every widget load, after
/// `IdleTimeout` has passed it.
struct WidgetsExtendIdle;

impl laravel::http::Middleware for WidgetsExtendIdle {
    async fn handle(
        &self,
        request: Request,
        next: laravel::http::Next,
    ) -> laravel::Result<Response> {
        let session = request.session()?.clone();
        let widget = request.path().contains("/widgets/");
        let response = next.run(request).await;
        if widget && session.has(xitekit_laravel_rust::IDLE_SESSION_KEY) {
            session.put(
                xitekit_laravel_rust::IDLE_SESSION_KEY,
                laravel::now().timestamp().as_second(),
            );
        }
        Ok(response)
    }
}

/// The Inertia middleware of the case application: table pages render through it.
struct CasePages {
    /// D170: the case authorizes notifications channels, so pages name the actor's own.
    notifications: bool,
    adapter: Adapter,
}

impl laravel::inertia::Middleware for CasePages {
    async fn share(&self, request: &Request) -> laravel::Result<laravel::inertia::Props> {
        let signed_in = request.session()?.get::<(Value, String)>(USER_KEY);
        let channel = signed_in.as_ref().map(|(id, _)| channel_key_of(id));
        let user = signed_in.and_then(|(id, name)| {
            Some(xitekit_core::SharedUser::new(
                serde_json::from_value::<Key>(id).ok()?,
                name,
            ))
        });
        let shared = match (user, channel) {
            (Some(user), Some(mut key)) => {
                let mut shared =
                    xitekit_core::SharedProps::new("en").layout(xitekit_core::Layout::app());
                if self.notifications {
                    // D170: the key channel authorization compares (D137), for this actor.
                    if self.adapter == Adapter::ForeignPageChannel {
                        key.push('9');
                    }
                    shared.notifications = Some(xitekit_laravel_rust::notification_channel(
                        xitekit_core::NotificationSettings::default(),
                        &key,
                    )?);
                }
                shared.user = Some(Some(user));
                shared
            }
            _ => xitekit_core::SharedProps::guest("en"),
        };
        Ok(xitekit_laravel_rust::share(&shared))
    }

    fn root_view(
        &self,
        page: &laravel::inertia::RootPage<'_>,
    ) -> laravel::Result<laravel::view::Html> {
        Ok(laravel::view::Html::raw(page.body().into_string()))
    }
}

impl ResourceCaseBackend for Adapter {
    async fn application(&self, case: &ResourceCase) -> Application {
        let directory = tempfile::TempDir::new().unwrap().keep();
        let database = xitekit_laravel_rust::testing::TestDatabase::create(&directory).await;
        let case = Arc::new(case.clone());
        let routes = Arc::clone(&case);
        let idle_case = Arc::clone(&case);
        let adapter = *self;
        let app = database
            .configure(
                Application::configure()
                    .for_testing(env!("CARGO_MANIFEST_DIR"))
                    .with_envs([
                        ("APP_DEBUG", "false"),
                        ("BROADCAST_CONNECTION", "reverb"),
                        ("REVERB_APP_ID", "case"),
                        ("REVERB_APP_KEY", "case-key"),
                        ("REVERB_APP_SECRET", "case-secret"),
                        // D161: without `idleSession` a login session outlives the case's gaps.
                        ("SESSION_LIFETIME", "1440"),
                    ]),
            )
            .with_middleware(move |middleware, _| {
                // Before every other global: every child call is `no-store`, its `400` included
                // (D131).
                middleware.prepend(xitekit_laravel_rust::ChildCallNoStore);
                // D133 (§6): the security headers on every answer, the `400` below included,
                // and `X-Robots-Tag` on app pages and protocol answers.
                let headers_after_gate = adapter == Adapter::HeadersAfterGate;
                if headers_after_gate {
                    middleware.append(xitekit_laravel_rust::RequireXitekitHeader::under("/_xk/"));
                }
                match adapter {
                    Adapter::NoSecurityHeaders => {}
                    Adapter::LooseCsp => {
                        middleware.append(
                            xitekit_laravel_rust::SecurityHeaders::new()
                                .allow("script-src", "'unsafe-inline'"),
                        );
                    }
                    _ => {
                        middleware.append(xitekit_laravel_rust::SecurityHeaders::new());
                    }
                }
                match adapter {
                    Adapter::CorsGrant => {
                        middleware.append(CorsGrant {
                            preflights_only: false,
                            null_only: false,
                        });
                    }
                    Adapter::PreflightGrant => {
                        middleware.append(CorsGrant {
                            preflights_only: true,
                            null_only: false,
                        });
                    }
                    Adapter::NullOriginGrant => {
                        middleware.append(CorsGrant {
                            preflights_only: false,
                            null_only: true,
                        });
                    }
                    _ => {}
                }
                if adapter != Adapter::NoDocumentHead {
                    middleware.append(xitekit_laravel_rust::DocumentHead::default());
                }
                if !headers_after_gate {
                    middleware.append(xitekit_laravel_rust::RequireXitekitHeader::under("/_xk/"));
                }
                middleware.append(xitekit_laravel_rust::ChannelAuthNoStore::at(
                    "/broadcasting/auth",
                ));
                // D137: a channel name is authorized exactly as sent, never trimmed.
                middleware.replace(xitekit_laravel_rust::trim_strings());
                let idle = idle_timeout(adapter, &idle_case);
                let sign_in_page = sign_in_page(&idle_case);
                let page_channels = idle_case.input.pointer("/realtime/notifications").is_some();
                middleware.web(|web| {
                    // D169: a plain-JSON call that needs an actor finds none before its CSRF
                    // check. The case keeps its actor in the session, not in `auth`.
                    if adapter != Adapter::CsrfBeforeSession {
                        let mut ordered = xitekit_laravel_rust::SessionBeforeCsrf::under("/_xk/")
                            .session_key(ACTOR_KEY);
                        let except = match adapter {
                            Adapter::XkWithoutCsrf => Some("_xk/*"),
                            Adapter::SignOutWithoutCsrf => Some("logout"),
                            _ => None,
                        };
                        if let Some(path) = except {
                            ordered = ordered.forgery(
                                laravel::http::middleware::PreventRequestForgery::new()
                                    .except([path]),
                            );
                        }
                        ordered.install(web);
                    }
                    // D168: a page visit without an actor goes to the sign-in page.
                    if let Some(page) = sign_in_page.filter(|_| adapter != Adapter::SignedOutPage401)
                    {
                        web.append(GuestPagesRedirect(page));
                    }
                    web.append(xitekit_laravel_rust::DropHeadProp::default());
                    web.append(laravel::inertia::middleware(CasePages {
                        notifications: page_channels,
                        adapter,
                    }));
                    // D161: after Inertia's middleware, which answers its sign-out visits.
                    if let Some(idle) = idle {
                        web.append(idle);
                    }
                    if adapter == Adapter::WidgetsExtendIdle {
                        web.append(WidgetsExtendIdle);
                    }
                });
            })
            .with_errors(move |errors, _| {
                if adapter != Adapter::NoQueryErrors {
                    xitekit_laravel_rust::table_query_errors(errors);
                }
                xitekit_laravel_rust::page_form_errors(errors);
                xitekit_laravel_rust::csrf_errors(errors);
            })
            .with_routing(move |routing, _| {
                let case = Arc::clone(&routes);
                let runs = case.input.get("table").is_some();
                let notification_channels = case.input.pointer("/realtime/notifications").is_some();
                if runs || notification_channels {
                    let subscribing = Arc::clone(&case);
                    routing.channels(move |channel| {
                        if runs {
                            let subscribing = Arc::clone(&subscribing);
                            channel.private(
                                "xk.run.{run}",
                                move |Params(run): Params<String>, request: Request| {
                                    let case = Arc::clone(&subscribing);
                                    async move {
                                        table::run_channel(adapter, &case, &request, &run).await
                                    }
                                },
                            );
                        }
                        if notification_channels {
                            let subscribing = Arc::clone(&subscribing);
                            // D137: the channel of exactly the signed-in actor's key.
                            channel.private(
                                "xk.notifications.{id}",
                                move |Params(id): Params<String>, request: Request| {
                                    let case = Arc::clone(&subscribing);
                                    async move {
                                        let signed_in =
                                            actor(adapter, &request, &case).await.ok().map(|actor| channel_key(&actor));
                                        Ok::<_, laravel::Error>(
                                            xitekit_laravel_rust::authorize_notifications_channel(
                                                &id,
                                                signed_in.as_deref(),
                                            ),
                                        )
                                    }
                                },
                            );
                        }
                    });
                }
                routing.web(move |route| {
                    // D162: the host's sign-out route and the sign-in page it sends to.
                    if let Some(sign_out) = case.input.get("signOut") {
                        let endpoint: &'static str = sign_out["endpoint"]
                            .as_str()
                            .expect("signOut.endpoint")
                            .to_owned()
                            .leak();
                        let redirect: &'static str = sign_out["redirect"]
                            .as_str()
                            .expect("signOut.redirect")
                            .to_owned()
                            .leak();
                        route.post(endpoint, move |request: Request| async move {
                            request.session()?.invalidate()?;
                            xitekit_laravel_rust::signed_out(redirect)
                        });
                        route.get(redirect, || async {
                            xitekit_laravel_rust::render(xitekit_core::Page::form(
                                xitekit_core::auth::login(),
                            ))
                        });
                    }
                    let signing_in = Arc::clone(&case);
                    route.post(
                        SIGN_IN,
                        move |Params(name): Params<String>, request: Request| {
                            let case = Arc::clone(&signing_in);
                            async move { sign_in(adapter, &case, &request, &name) }
                        },
                    );
                    // D170: a signed-in app page, which names the actor's channel.
                    if let Some(page) = case.notifications.as_ref().and_then(|n| n.page.clone()) {
                        let showing = Arc::clone(&case);
                        route.get(page.leak(), move |request: Request| {
                            let case = Arc::clone(&showing);
                            async move {
                                actor(adapter, &request, &case).await?;
                                Ok::<_, laravel::Error>(xitekit_laravel_rust::render(
                                    xitekit_core::Page::dashboard(xitekit_core::Dashboard::new(
                                        "dashboard",
                                    )),
                                ))
                            }
                        });
                    }
                    if let Some(log) = case.change_log.as_ref() {
                        let url: &'static str = log.url.clone().leak();
                        let listing = Arc::clone(&case);
                        route.get(url, move |request: Request| {
                            let case = Arc::clone(&listing);
                            async move { change_log::index(adapter, &case, &request).await }
                        });
                        let showing = Arc::clone(&case);
                        route.get(
                            format!("{url}/{{id}}").leak(),
                            move |Params(id): Params<String>, request: Request| {
                                let case = Arc::clone(&showing);
                                async move { change_log::show(adapter, &case, &request, &id).await }
                            },
                        );
                    }
                    if case.notifications.is_some() {
                        let listing = Arc::clone(&case);
                        route.get("/_xk/notifications", move |request: Request| {
                            let case = Arc::clone(&listing);
                            async move { notifications(adapter, &case, &request).await }
                        });
                        let reading = Arc::clone(&case);
                        route.post(
                            "/_xk/notifications/{id}/read",
                            move |Params(id): Params<String>, request: Request| {
                                let case = Arc::clone(&reading);
                                async move { read_notification(adapter, &case, &request, id).await }
                            },
                        );
                        let reading_all = Arc::clone(&case);
                        route.post("/_xk/notifications/read-all", move |request: Request| {
                            let case = Arc::clone(&reading_all);
                            async move { read_all(adapter, &case, &request).await }
                        });
                    }
                    if let Some(url) = case.input["media"]["url"].as_str() {
                        let serving = Arc::clone(&case);
                        route.get(
                            url.to_owned().leak(),
                            move |Params(id): Params<String>, request: Request| {
                                let case = Arc::clone(&serving);
                                async move { media::show(adapter, &case, &request, &id).await }
                            },
                        );
                    }
                    if case.palette.is_some() {
                        let searching = Arc::clone(&case);
                        route.get("/_xk/palette", move |request: Request| {
                            let case = Arc::clone(&searching);
                            async move { palette(adapter, &case, &request).await }
                        });
                    }
                    if let Some(page) = case.input.get("detail") {
                        let showing = Arc::clone(&case);
                        route.get(
                            page["url"].as_str().expect("detail url").to_owned().leak(),
                            move |Params(key): Params<String>, request: Request| {
                                let case = Arc::clone(&showing);
                                async move { detail::page(adapter, &case, &request, &key).await }
                            },
                        );
                        // D157: one route for every block under the activity prefix, so an
                        // unknown block reaches the same checks. The prefix is read from
                        // `detail.activity`, which every case with `activities` declares.
                        if let Some(url) = page["activity"]["url"].as_str() {
                            let (prefix, _) = url.rsplit_once('/').expect("an activity url");
                            for block in page["activities"].as_array().into_iter().flatten() {
                                assert!(
                                    block["url"].as_str().and_then(|other| other.rsplit_once('/'))
                                        == Some((prefix, block["id"].as_str().unwrap_or_default())),
                                    "every activity url is the prefix and the block id"
                                );
                            }
                            assert!(url.ends_with(&format!(
                                "/{}",
                                page["activity"]["id"].as_str().unwrap_or_default()
                            )));
                            let paging = Arc::clone(&case);
                            route.get(
                                format!("{prefix}/{{block}}").leak(),
                                move |Params((key, block)): Params<(String, String)>,
                                      request: Request| {
                                    let case = Arc::clone(&paging);
                                    async move {
                                        detail::older(adapter, &case, &request, &key, &block)
                                            .await
                                    }
                                },
                            );
                        }
                        // D144: the reorder endpoint of each table widget scoped to the record.
                        for widget in page["widgets"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter(|widget| widget["features"]["reorder"] == true)
                        {
                            let reordering = Arc::clone(&case);
                            let id = widget["id"].as_str().expect("widget id").to_owned();
                            let endpoint = widget["endpoint"].as_str().expect("widget endpoint");
                            route.post(
                                format!("{endpoint}/reorder").leak(),
                                move |Params(key): Params<String>, request: Request| {
                                    let case = Arc::clone(&reordering);
                                    let id = id.clone();
                                    async move {
                                        detail::widget_reorder(adapter, &case, request, &id, &key)
                                            .await
                                    }
                                },
                            );
                        }
                    }
                    if let Some(page) = case.input.get("dashboard") {
                        let showing = Arc::clone(&case);
                        route.get(
                            page["url"]
                                .as_str()
                                .expect("dashboard url")
                                .to_owned()
                                .leak(),
                            move |request: Request| {
                                let case = Arc::clone(&showing);
                                async move { dashboard::page(adapter, &case, &request).await }
                            },
                        );
                        let loading = Arc::clone(&case);
                        route.get(
                            "/_xk/dashboard/{dashboard}/widgets/{id}",
                            move |Params((page, id)): Params<(String, String)>,
                                  request: Request| {
                                let case = Arc::clone(&loading);
                                async move {
                                    dashboard::widget(adapter, &case, request, &page, &id).await
                                }
                            },
                        );
                        let forms = Arc::clone(&case);
                        route.get(
                            "/_xk/form/{form}/{owner}",
                            move |Params((form, owner)): Params<(String, String)>,
                                  request: Request| {
                                let case = Arc::clone(&forms);
                                async move {
                                    dashboard::owner_form(adapter, &case, &request, &form, &owner)
                                        .await
                                }
                            },
                        );
                        let calls = Arc::clone(&case);
                        route.get(
                            "/_xk/form/{form}/{owner}/options/{field}",
                            move |Params((form, owner, field)): Params<(String, String, String)>,
                                  request: Request| {
                                let case = Arc::clone(&calls);
                                async move {
                                    dashboard::owner_options(
                                        adapter,
                                        &case,
                                        &request,
                                        (&form, &owner, &field),
                                    )
                                    .await
                                }
                            },
                        );
                        let calls = Arc::clone(&case);
                        route.post(
                            "/_xk/form/{form}/{owner}/resolve",
                            move |Params((form, owner)): Params<(String, String)>,
                                  request: Request| {
                                let case = Arc::clone(&calls);
                                async move {
                                    dashboard::owner_resolve(adapter, &case, request, (&form, &owner))
                                        .await
                                }
                            },
                        );
                        let calls = Arc::clone(&case);
                        route.post(
                            "/_xk/form/{form}/{owner}/validate",
                            move |Params((form, owner)): Params<(String, String)>,
                                  request: Request| {
                                let case = Arc::clone(&calls);
                                async move {
                                    dashboard::owner_validate(adapter, &case, request, (&form, &owner))
                                        .await
                                }
                            },
                        );
                        let calls = Arc::clone(&case);
                        route.post(
                            "/_xk/form/{form}/{owner}/generate/{field}",
                            move |Params((form, owner, field)): Params<(String, String, String)>,
                                  request: Request| {
                                let case = Arc::clone(&calls);
                                async move {
                                    dashboard::owner_generate(
                                        adapter,
                                        &case,
                                        request,
                                        (&form, &owner, &field),
                                    )
                                    .await
                                }
                            },
                        );
                        let calls = Arc::clone(&case);
                        route.post(
                            "/_xk/form/{form}/{owner}/upload/{field}",
                            move |Params((form, owner, field)): Params<(String, String, String)>,
                                  request: Request| {
                                let case = Arc::clone(&calls);
                                async move {
                                    dashboard::owner_upload(
                                        adapter,
                                        &case,
                                        request,
                                        (&form, &owner, &field),
                                    )
                                    .await
                                }
                            },
                        );
                        let calls = Arc::clone(&case);
                        route.post(
                            "/_xk/form/{form}/{owner}",
                            move |Params((form, owner)): Params<(String, String)>,
                                  request: Request| {
                                let case = Arc::clone(&calls);
                                async move {
                                    dashboard::owner_save(adapter, &case, request, (&form, &owner))
                                        .await
                                }
                            },
                        );
                        for endpoint in page["widgets"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter(|widget| widget["type"] == "table")
                            .filter_map(|widget| widget["endpoint"].as_str())
                        {
                            let reordering = Arc::clone(&case);
                            let endpoint = endpoint.to_owned();
                            route.post(
                                format!("{endpoint}/reorder").leak(),
                                move |request: Request| {
                                    let case = Arc::clone(&reordering);
                                    let endpoint = endpoint.clone();
                                    async move {
                                        dashboard::reorder(adapter, &case, request, &endpoint)
                                            .await
                                    }
                                },
                            );
                        }
                        // A form load without an owner, or of an undeclared form: no such form.
                        route.get("/_xk/form/{form}", async || -> laravel::Result<()> {
                            Err(xitekit_laravel_rust::not_found())
                        });
                    }
                    if let Some(table) = case.input.get("table") {
                        let listing = Arc::clone(&case);
                        route.get(
                            table["url"].as_str().expect("table url").to_owned().leak(),
                            move |request: Request| {
                                let case = Arc::clone(&listing);
                                async move { table::index(adapter, &case, &request).await }
                            },
                        );
                        let endpoint = table["endpoint"].as_str().expect("endpoint");
                        let pressing = Arc::clone(&case);
                        route.post(
                            format!("{endpoint}/buttons/{{key}}").leak(),
                            move |Params(key): Params<String>, request: Request| {
                                let case = Arc::clone(&pressing);
                                async move { table::button(adapter, &case, request, &key).await }
                            },
                        );
                        let exporting = Arc::clone(&case);
                        route.get(
                            format!("{endpoint}/export").leak(),
                            move |request: Request| {
                                let case = Arc::clone(&exporting);
                                async move { table::export(adapter, &case, request).await }
                            },
                        );
                        for method in ["GET", "POST"] {
                            let viewing = Arc::clone(&case);
                            let handler = move |request: Request| {
                                let case = Arc::clone(&viewing);
                                async move { table::views(adapter, &case, request, None).await }
                            };
                            let path = format!("{endpoint}/views").leak();
                            if method == "GET" {
                                route.get(path, handler);
                            } else {
                                route.post(path, handler);
                            }
                        }
                        for method in ["GET", "PUT", "DELETE"] {
                            let viewing = Arc::clone(&case);
                            let handler = move |Params(id): Params<String>, request: Request| {
                                let case = Arc::clone(&viewing);
                                async move {
                                    table::views(adapter, &case, request, Some(&id)).await
                                }
                            };
                            let path = format!("{endpoint}/views/{{id}}").leak();
                            match method {
                                "GET" => route.get(path, handler),
                                "PUT" => route.put(path, handler),
                                _ => route.delete(path, handler),
                            };
                        }
                        // Another table id: the application knows no such table (one bare 404).
                        for path in [
                            "/_xk/table/{table}/export",
                            "/_xk/table/{table}/views",
                            "/_xk/table/{table}/views/{id}",
                        ] {
                            route.get(path, async || {
                                xitekit_laravel_rust::bare_refusal(StatusCode::NOT_FOUND)
                            });
                        }
                        let selecting = Arc::clone(&case);
                        route.post(
                            format!("{endpoint}/selection").leak(),
                            move |request: Request| {
                                let case = Arc::clone(&selecting);
                                async move { table::select(adapter, &case, request).await }
                            },
                        );
                        let running = Arc::clone(&case);
                        route.post(
                            format!("{endpoint}/actions/{{key}}").leak(),
                            move |Params(key): Params<String>, request: Request| {
                                let case = Arc::clone(&running);
                                async move { table::run(adapter, &case, request, &key).await }
                            },
                        );
                        let polling = Arc::clone(&case);
                        route.get(
                            format!("{endpoint}/actions/runs/{{run}}").leak(),
                            move |Params(run): Params<String>, request: Request| {
                                let case = Arc::clone(&polling);
                                async move { table::run_poll(adapter, &case, request, &run).await }
                            },
                        );
                        let revealing = Arc::clone(&case);
                        route.post(
                            format!("{}/reveal", table["endpoint"].as_str().expect("endpoint"))
                                .leak(),
                            move |request: Request| {
                                let case = Arc::clone(&revealing);
                                async move { table::reveal(adapter, &case, request).await }
                            },
                        );
                        let reordering = Arc::clone(&case);
                        route.post(
                            format!("{}/reorder", table["endpoint"].as_str().expect("endpoint"))
                                .leak(),
                            move |request: Request| {
                                let case = Arc::clone(&reordering);
                                async move { table::reorder(adapter, &case, request).await }
                            },
                        );
                    }
                    if let Some(form) = &case.form {
                        let validating = Arc::clone(&case);
                        let resolving = Arc::clone(&case);
                        let generating = Arc::clone(&case);
                        route.post(
                            format!("{}/generate/{{name}}", form.endpoint).leak(),
                            move |Params(name): Params<String>, request: Request| {
                                let case = Arc::clone(&generating);
                                async move { generate(adapter, &case, request, &name).await }
                            },
                        );
                        if form.rest.get("secret").is_some_and(Value::is_object) {
                            let loading = Arc::clone(&case);
                            route.get(form.endpoint.clone().leak(), move |request: Request| {
                                let case = Arc::clone(&loading);
                                async move { form::secret_load(adapter, &case, &request).await }
                            });
                            let creating = Arc::clone(&case);
                            route.post(form.endpoint.clone().leak(), move |request: Request| {
                                let case = Arc::clone(&creating);
                                async move { form::secret_create(adapter, &case, request).await }
                            });
                        } else if form.rest.get("mode").and_then(Value::as_str) == Some("modal") {
                            let loading = Arc::clone(&case);
                            route.get(form.endpoint.clone().leak(), move |request: Request| {
                                let case = Arc::clone(&loading);
                                async move { form::load(adapter, &case, &request).await }
                            });
                            // D154: the twin form shares the fields under its own id and
                            // endpoint; its tokens are bound to it.
                            if let Some(twin) = form.rest.get("twin").and_then(Value::as_str) {
                                let uploading = Arc::clone(&case);
                                route.post(
                                    format!("{twin}/upload/{{name}}").leak(),
                                    move |Params(name): Params<String>, request: Request| {
                                        let case = Arc::clone(&uploading);
                                        async move {
                                            form::upload_twin(adapter, &case, request, &name).await
                                        }
                                    },
                                );
                            }
                            let uploading = Arc::clone(&case);
                            route.post(
                                format!("{}/upload/{{name}}", form.endpoint).leak(),
                                move |Params(name): Params<String>, request: Request| {
                                    let case = Arc::clone(&uploading);
                                    async move { form::upload(adapter, &case, request, &name).await }
                                },
                            );
                            let saving = Arc::clone(&case);
                            route.put(
                                format!("{}/{{key}}", form.endpoint).leak(),
                                move |request: Request| {
                                    let case = Arc::clone(&saving);
                                    async move { form::save(adapter, &case, request).await }
                                },
                            );
                            for field in &form.fields {
                                let Some(endpoint) =
                                    field.rest.get("child").and_then(|child| child["endpoint"].as_str())
                                else {
                                    continue;
                                };
                                let endpoint: &'static str = endpoint.to_owned().leak();
                                // A form that nests itself serves its child at its own endpoint.
                                if endpoint != form.endpoint {
                                    let loading = Arc::clone(&case);
                                    route.get(endpoint, move |request: Request| {
                                        let case = Arc::clone(&loading);
                                        async move {
                                            form::child_load(adapter, &case, &request, endpoint)
                                                .await
                                        }
                                    });
                                    // D166 item 1: the child's other calls (a form that
                                    // nests itself serves them as the parent).
                                let calling = Arc::clone(&case);
                                route.get(
                                    format!("{endpoint}/options/{{name}}").leak(),
                                    move |Params(name): Params<String>, request: Request| {
                                        let case = Arc::clone(&calling);
                                        async move {
                                            form::child_call(adapter, &case, request, endpoint, "options", &name).await
                                        }
                                    },
                                );
                                for call in ["resolve", "validate"] {
                                    let calling = Arc::clone(&case);
                                    route.post(
                                        format!("{endpoint}/{call}").leak(),
                                        move |request: Request| {
                                            let case = Arc::clone(&calling);
                                            async move {
                                                form::child_call(adapter, &case, request, endpoint, call, "").await
                                            }
                                        },
                                    );
                                }
                                for call in ["generate", "upload"] {
                                    let calling = Arc::clone(&case);
                                    route.post(
                                        format!("{endpoint}/{call}/{{name}}").leak(),
                                        move |Params(name): Params<String>, request: Request| {
                                            let case = Arc::clone(&calling);
                                            async move {
                                                form::child_call(adapter, &case, request, endpoint, call, &name).await
                                            }
                                        },
                                    );
                                }
                                }
                                // D166 item 3: another child form of the same parent.
                                let sibling = field
                                    .rest
                                    .get("child")
                                    .and_then(|child| child["sibling"].as_str());
                                if let Some(sibling) = sibling {
                                    let sibling: &'static str = sibling.to_owned().leak();
                                    let loading = Arc::clone(&case);
                                    route.get(sibling, move |request: Request| {
                                        let case = Arc::clone(&loading);
                                        async move {
                                            form::sibling_load(adapter, &case, &request, sibling).await
                                        }
                                    });
                                }
                                let saving = Arc::clone(&case);
                                route.post(endpoint, move |request: Request| {
                                    let case = Arc::clone(&saving);
                                    async move {
                                        form::child_save(adapter, &case, request, endpoint).await
                                    }
                                });
                                // A form that nests itself has its own edit save already.
                                if endpoint != form.endpoint {
                                    let editing = Arc::clone(&case);
                                    route.put(
                                        format!("{endpoint}/{{key}}").leak(),
                                        move |Params(key): Params<String>, request: Request| {
                                            let case = Arc::clone(&editing);
                                            async move {
                                                form::child_save_edit(adapter, &case, request, endpoint, &key)
                                                    .await
                                            }
                                        },
                                    );
                                }
                            }
                        }
                        if let Some(url) = form.rest.get("url").and_then(Value::as_str) {
                            let showing = Arc::clone(&case);
                            route.get(url.to_owned().leak(), move |request: Request| {
                                let case = Arc::clone(&showing);
                                async move { form::page(adapter, &case, &request).await }
                            });
                            let submitting = Arc::clone(&case);
                            let endpoint: &'static str = form.endpoint.clone().leak();
                            let mut page_form = xitekit_laravel_rust::PageForm::new(url);
                            if let Some(key) = form.rest.get("throttle").and_then(|throttle| throttle["key"].as_str()) {
                                page_form = page_form
                                    .on_throttle(key, xitekit_laravel_rust::throttle_message);
                            }
                            route
                                .middleware(page_form)
                                .group(move |route| {
                                    let submitting = Arc::clone(&submitting);
                                    route.post(endpoint, move |request: Request| {
                                        let case = Arc::clone(&submitting);
                                        async move { form::submit(adapter, &case, request).await }
                                    });
                                });
                        }
                        let case = Arc::clone(&case);
                        route.get(
                            format!("{}/options/{{name}}", form.endpoint).leak(),
                            move |Params(name): Params<String>, request: Request| {
                                let case = Arc::clone(&case);
                                async move { options(adapter, &case, &request, &name).await }
                            },
                        );
                        route.post(
                            format!("{}/validate", form.endpoint).leak(),
                            move |request: Request| {
                                let case = Arc::clone(&validating);
                                async move { validate(adapter, &case, request).await }
                            },
                        );
                        route.post(
                            format!("{}/resolve", form.endpoint).leak(),
                            move |request: Request| {
                                let case = Arc::clone(&resolving);
                                async move { resolve(adapter, &case, request).await }
                            },
                        );
                    }
                });
            })
            .create();
        if case.input["table"].get("views").is_some() {
            app.scope(async || {
                db::default_connection()?
                    .transaction(async |tx| xitekit_laravel_rust::views::schema::migrate(tx).await)
                    .await
            })
            .await
            .expect("the views table");
        }
        let seed = portable_seed(&case.seed, database.engine());
        app.scope(async || {
            db::default_connection()?
                .query(db::AssertSqlSafe(seed))
                .unprepared()
                .await
                .map(|_| ())
        })
        .await
        .expect("the case seed");
        app.scope(async || {
            db::default_connection()?
                .query(db::AssertSqlSafe(format!(
                    "CREATE TABLE {AUDIT_LOG} (seq INTEGER NOT NULL, entry TEXT NOT NULL)"
                )))
                .unprepared()
                .await
                .map(|_| ())
        })
        .await
        .expect("the audit log");
        app.scope(async || {
            db::default_connection()?
                .query(db::AssertSqlSafe(format!(
                    "CREATE TABLE {ACCESS_STORE} (actor VARCHAR(191) NOT NULL PRIMARY KEY, profile TEXT NOT NULL)"
                )))
                .unprepared()
                .await
                .map(|_| ())
        })
        .await
        .expect("the user store");
        let engine_picker = case
            .form
            .iter()
            .flat_map(|form| &form.fields)
            .any(|field| field.source.as_ref().is_some_and(|source| source.engine));
        if engine_picker
            || case.input.pointer("/table/search/driver") == Some(&Value::from("engine"))
        {
            app.scope(async || table::build_engine_index(&case, adapter).await)
                .await
                .expect("the engine index");
        }
        app
    }

    /// D153: the demo's path for an administrator's access change writes the user store
    /// only; every request reads it, so no session, signed URL, handle or cache is touched.
    async fn change_access(
        &self,
        app: &Application,
        _case: &ResourceCase,
        actor: &CaseActor,
        profile: &CaseActor,
    ) {
        let actor = actor.name_in_case.clone();
        let profile = profile.name_in_case.clone();
        app.scope(async || {
            db::table(ACCESS_STORE)
                .filter(col("actor").eq(actor.as_str()))
                .delete()
                .await?;
            db::table(ACCESS_STORE)
                .insert(
                    Values::new()
                        .set("actor", actor.as_str())
                        .set("profile", profile.as_str()),
                )
                .await
                .map(|_| ())
        })
        .await
        .expect("an access change");
    }

    async fn sign_in(
        &self,
        app: &Application,
        _case: &ResourceCase,
        actor: &CaseActor,
    ) -> Vec<TestResponse> {
        let response = app
            .post(SIGN_IN.replace("{actor}", &actor.name_in_case))
            .await;
        response.assert_ok();
        vec![response]
    }

    fn validate(&self, schema: &str, body: &Value) -> Result<(), String> {
        let (file, def) = schema.split_once("#/$defs/").unwrap_or((schema, ""));
        let short = file.strip_suffix(".schema.json").unwrap_or(file);
        let errors = support::errors(short, (!def.is_empty()).then_some(def), body);
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("; "))
        }
    }

    async fn audit_entries(&self, app: &Application) -> Vec<Value> {
        app.scope(async || {
            db::table(AUDIT_LOG)
                .order_by(col("seq").asc())
                .into_query()
                .select()
                .await?
                .iter()
                .map(|row| {
                    let entry: String = row.try_get("entry")?;
                    Ok(serde_json::from_str(&entry).expect("an audit entry"))
                })
                .collect::<laravel::Result<Vec<Value>>>()
        })
        .await
        .expect("the audit log")
    }

    async fn table_rows(&self, app: &Application, table: &str, columns: &[String]) -> Vec<Value> {
        app.scope(async || {
            let rows = db::table(table)
                .select(
                    columns
                        .iter()
                        .map(|column| col(column.as_str()))
                        .collect::<Vec<_>>(),
                )
                .into_query()
                .select()
                .await?;
            let mut out = Vec::new();
            for row in &rows {
                let mut object = Map::new();
                for column in columns {
                    let value = match row.try_get::<Option<String>>(column.as_str()) {
                        Ok(text) => text.map_or(Value::Null, Value::String),
                        Err(_) => row
                            .try_get::<Option<i64>>(column.as_str())?
                            .map_or(Value::Null, Value::from),
                    };
                    object.insert(column.clone(), value);
                }
                out.push(Value::Object(object));
            }
            Ok::<_, laravel::Error>(out)
        })
        .await
        .expect("the case table")
    }
}

fn case(name: &str) -> std::path::PathBuf {
    support::spec_dir().join("fixtures/access").join(name)
}

#[laravel::test]
async fn options_scope_d101() {
    run_resource_case(&Adapter::Sound, case("options-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: related: body")]
async fn options_outside_the_scope_fail_the_case() {
    run_resource_case(&Adapter::NoScope, case("options-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: search-hit: body")]
async fn options_ignoring_the_search_fail_the_case() {
    run_resource_case(&Adapter::OptionsSearchIgnored, case("options-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: search-hidden: body")]
async fn options_searching_a_hidden_column_fail_the_case() {
    run_resource_case(&Adapter::OptionsSearchAnyColumn, case("options-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "admin: dep-hit: body")]
async fn options_ignoring_their_dependencies_fail_the_case() {
    run_resource_case(&Adapter::OptionsDependencyIgnored, case("options-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: dep-readonly: body")]
async fn options_trusting_sent_dependency_values_fail_the_case() {
    run_resource_case(&Adapter::OptionsDependencySent, case("options-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: options-part: body")]
async fn engine_options_without_the_scope_recheck_fail_the_case() {
    run_resource_case(
        &Adapter::OptionsEngineUnchecked,
        case("search-engine-scope"),
    )
    .await;
}

#[laravel::test]
#[should_panic(expected = "admin: options-code: body")]
async fn engine_options_matching_other_fields_fail_the_case() {
    run_resource_case(&Adapter::OptionsEngineAnyField, case("search-engine-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: dep-hidden: body")]
async fn options_using_an_unseen_dependency_fail_the_case() {
    run_resource_case(&Adapter::OptionsDependencyUnseen, case("options-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: key-self: body")]
async fn options_offering_the_record_itself_fail_the_case() {
    run_resource_case(&Adapter::OptionsKeepSelf, case("options-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "viewer: key-unknown: status 403, expected 404")]
async fn options_checking_the_ability_before_the_key_fail_the_case() {
    run_resource_case(&Adapter::AbilityFirst, case("options-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: internal: status 200, expected 404")]
async fn options_of_a_hidden_field_fail_the_case() {
    run_resource_case(&Adapter::NoSee, case("options-scope")).await;
}

#[laravel::test]
async fn validate_scope_d102() {
    run_resource_case(&Adapter::Sound, case("validate-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: other-team: status 200, expected 404")]
async fn validation_outside_the_scope_fails_the_case() {
    run_resource_case(&Adapter::NoScope, case("validate-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: phone: status 422, expected 200")]
async fn validation_of_a_masked_field_fails_the_case() {
    run_resource_case(&Adapter::Unmasked, case("validate-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "readonly: other-team: status 403, expected 404")]
async fn validation_checking_the_ability_first_fails_the_case() {
    run_resource_case(&Adapter::AbilityFirst, case("validate-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: status-invalid: status 422, expected 200")]
async fn validation_of_a_readonly_field_fails_the_case() {
    run_resource_case(&Adapter::NoUpdate, case("validate-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "readonly: no-key: status 200, expected 403")]
async fn validation_without_a_key_and_the_ability_fails_the_case() {
    run_resource_case(&Adapter::AbilityOnRecord, case("validate-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "admin: status-invalid: body")]
async fn a_validation_422_with_a_message_fails_the_case() {
    run_resource_case(&Adapter::WithMessage, case("validate-scope")).await;
}

#[laravel::test]
async fn resolve_scope_d103() {
    run_resource_case(&Adapter::Sound, case("resolve-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: other-team: status 200, expected 404")]
async fn resolve_outside_the_scope_fails_the_case() {
    run_resource_case(&Adapter::NoScope, case("resolve-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: status-published: body")]
async fn resolve_of_a_readonly_change_fails_the_case() {
    run_resource_case(&Adapter::ResolvesAnything, case("resolve-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "admin: status-draft: body")]
async fn resolve_without_visibility_fails_the_case() {
    run_resource_case(&Adapter::NoVisibility, case("resolve-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "readonly: other-team: status 403, expected 404")]
async fn resolve_checking_the_ability_first_fails_the_case() {
    run_resource_case(&Adapter::AbilityFirst, case("resolve-scope")).await;
}

/// D103 item 2, which the case has no dependent for: a dependent with a second input moves
/// only for an actor who sees that input unmasked.
#[laravel::test]
async fn a_dependent_with_a_hidden_input_never_moves() {
    let mut case = ResourceCase::load(case("resolve-scope"));
    let form = case.form.as_mut().unwrap();
    let audit: CaseField = serde_json::from_value(serde_json::json!({
        "name": "review_note", "type": "text", "label": "Audit",
        "dependsOn": ["name", "internal_code"], "update": "items.update"
    }))
    .unwrap();
    form.fields.retain(|field| field.name != "review_note");
    form.fields.push(audit);
    for (actor, listed) in [("admin", true), ("manager", false)] {
        let app = Adapter::Sound.application(&case).await;
        let session = Adapter::Sound
            .sign_in(&app, &case, &case.actors[actor])
            .await
            .remove(0);
        let body = app
            .post("/_xk/form/items.edit/resolve")
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .with_cookies_from(&session)
            .json(serde_json::json!({
                "changed": "name", "key": 1,
                "values": {"name": "Alpha Prime", "internal_code": "AC-001"}
            }))
            .await
            .assert_ok()
            .json();
        if listed {
            assert_eq!(body["fields"][0]["name"], "review_note", "{body}");
            assert_eq!(body["values"], serde_json::json!({"review_note": null}));
        } else {
            assert_eq!(body, serde_json::json!({"fields": [], "values": {}}));
        }
    }
}

#[laravel::test]
async fn notifications_scope_d104() {
    run_resource_case(&Adapter::Sound, case("notifications-scope")).await;
}

/// D170: a page naming another channel than the one authorized fails the case.
#[laravel::test]
#[should_panic(
    expected = "admin: page: /props/xk/notifications/channel is Some(String(\"private-xk.notifications.19\"))"
)]
async fn a_page_naming_another_channel_fails_the_case_d170() {
    run_resource_case(&Adapter::ForeignPageChannel, case("notifications-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "admin: list: body")]
async fn an_inbox_of_every_actor_fails_the_case() {
    run_resource_case(&Adapter::EveryInbox, case("notifications-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: list: body")]
async fn badges_outside_the_scope_fail_the_case() {
    run_resource_case(&Adapter::NoScope, case("notifications-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "internal-review")]
async fn a_badge_the_menu_lacks_fails_the_case() {
    run_resource_case(&Adapter::EveryBadge, case("notifications-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: effects: notifications")]
async fn read_all_of_another_inbox_fails_the_case() {
    run_resource_case(&Adapter::ReadAllEveryone, case("notifications-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "admin: effects: notifications row \"n3\": read_at")]
async fn a_refused_read_that_stamps_fails_the_case() {
    run_resource_case(&Adapter::RefusedReadStamps, case("notifications-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "admin: effects: notifications row \"n2\": read_at")]
async fn restamping_a_read_row_fails_the_case() {
    run_resource_case(&Adapter::Restamps, case("notifications-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: list: body")]
async fn a_zero_badge_as_text_fails_the_case() {
    run_resource_case(&Adapter::ZeroBadge, case("notifications-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "list: header Cache-Control")]
async fn a_cacheable_inbox_fails_the_case() {
    run_resource_case(&Adapter::Cacheable, case("notifications-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "admin: read-unknown: answers")]
async fn telling_another_inbox_from_an_unknown_id_fails_the_case() {
    run_resource_case(&Adapter::TellsOwners, case("notifications-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "admin: read-unknown: answers unlike its twin read-n5")]
async fn a_per_request_value_in_a_refused_read_fails_the_case_d156() {
    run_resource_case(&Adapter::TracedRefusal, case("notifications-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "admin: read-unknown: answers unlike its twin read-n5: header x-reason")]
async fn a_header_only_on_another_actors_read_fails_the_case_d156() {
    run_resource_case(&Adapter::HeaderTellsOwners, case("notifications-scope")).await;
}

#[laravel::test]
#[should_panic(
    expected = "admin: read-unknown: answers unlike its twin read-n5: header x-request-id"
)]
async fn a_request_id_of_another_shape_fails_the_case_d159() {
    run_resource_case(&Adapter::RequestIdTellsOwners, case("notifications-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "admin: list-page-zero: status 200")]
async fn a_loosely_read_page_fails_the_case_d156() {
    run_resource_case(&Adapter::AnyPage, case("notifications-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "admin: list-page-2: body")]
async fn a_page_off_by_one_fails_the_case_d156() {
    run_resource_case(&Adapter::PageOffByOne, case("notifications-scope")).await;
}

/// D104 security note: another actor's id answers the same bytes as an unknown one.
#[laravel::test]
async fn another_inbox_answers_like_an_unknown_id() {
    let case = ResourceCase::load(case("notifications-scope"));
    let app = Adapter::Sound.application(&case).await;
    let session = Adapter::Sound
        .sign_in(&app, &case, &case.actors["admin"])
        .await
        .remove(0);
    let mut answers = Vec::new();
    for id in ["n3", "n5", "n9"] {
        let response = app
            .post(format!("/_xk/notifications/{id}/read"))
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .with_cookies_from(&session)
            .await;
        response.assert_status(404);
        answers.push((
            response.header("content-type").map(str::to_owned),
            response.text(),
        ));
    }
    assert_eq!(answers[0], answers[1]);
    assert_eq!(answers[0], answers[2]);
}

/// The case cannot tell a hidden text field without rules from a shown one (both answer
/// `{errors: {}}`), so the `see` gate of live validation is checked here: the field the
/// manager is not sent is never a target.
#[test]
fn a_hidden_field_is_never_a_validation_target() {
    let case = ResourceCase::load(case("validate-scope"));
    let spec = case.form.as_ref().unwrap();
    let request = |field: &str| {
        xitekit_core::ValidateRequest::read(
            format!(r#"{{"field": "{field}", "values": {{}}, "key": 1}}"#).as_bytes(),
        )
        .unwrap()
    };
    let manager = form(spec, &case.actors["manager"], Adapter::Sound);
    assert!(request("internal_code").target(&manager).is_none());
    assert!(request("name").target(&manager).is_some());
    let admin = form(spec, &case.actors["admin"], Adapter::Sound);
    assert!(request("internal_code").target(&admin).is_some());
    let leaky = form(spec, &case.actors["manager"], Adapter::NoSee);
    assert!(request("internal_code").target(&leaky).is_some());
}

/// A sent options `key` is reached through the scope (D102): another team's record is `404`
/// for the manager, a record in scope answers.
#[laravel::test]
async fn options_with_a_key_outside_the_scope_are_not_found() {
    let case = ResourceCase::load(case("options-scope"));
    let manager = case.actors["manager"].clone();
    let app = Adapter::Sound.application(&case).await;
    let session = Adapter::Sound
        .sign_in(&app, &case, &manager)
        .await
        .remove(0);
    for (key, status) in [("1", 200), ("3", 404), ("999", 404), ("..", 404)] {
        app.get(format!("/_xk/form/items.edit/options/related_id?key={key}"))
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .with_cookies_from(&session)
            .await
            .assert_status(status);
    }
}

/// D94 order, which the case has no actor for: without the form ability every name is `403`
/// before any field lookup.
#[laravel::test]
async fn options_without_the_form_ability_are_forbidden_first() {
    let mut case = ResourceCase::load(case("options-scope"));
    let manager = case.actors.get_mut("manager").unwrap();
    manager
        .abilities
        .retain(|ability| ability != "items.update");
    let manager = manager.clone();
    let app = Adapter::Sound.application(&case).await;
    let session = Adapter::Sound
        .sign_in(&app, &case, &manager)
        .await
        .remove(0);
    for name in ["related_id", "internal_ref_id", "team_id"] {
        app.get(format!("/_xk/form/items.edit/options/{name}"))
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .with_cookies_from(&session)
            .await
            .assert_status(403);
    }
}

/// Every resource case of the pinned spec loads, so later SEC-1 cases only need an adapter.
#[test]
fn every_resource_case_loads() {
    let mut loaded = 0;
    for entry in std::fs::read_dir(support::spec_dir().join("fixtures/access")).unwrap() {
        let dir = entry.unwrap().path();
        let case: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join("case.json")).unwrap()).unwrap();
        if case["subject"] != "auth" {
            let _ = ResourceCase::load(&dir);
            loaded += 1;
        }
    }
    assert!(loaded >= 10, "{loaded}");
}

#[laravel::test]
async fn generate_scope_d81() {
    run_resource_case(&Adapter::Sound, case("generate-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "gen-code")]
async fn a_generator_from_a_name_the_actor_may_not_write_fails_the_case() {
    run_resource_case(&Adapter::NoUpdate, case("generate-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "gen-note")]
async fn a_generator_on_a_hidden_field_fails_the_case() {
    run_resource_case(&Adapter::NoSee, case("generate-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "gen-out-of-scope")]
async fn a_generator_outside_the_scope_fails_the_case() {
    run_resource_case(&Adapter::NoScope, case("generate-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "admin: gen-code-blank: status 200, expected 422")]
async fn a_generator_without_its_input_answering_200_fails_the_case() {
    run_resource_case(&Adapter::GeneratorBlankSlug, case("generate-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "forged-name-3")]
async fn a_uniqueness_suffix_over_hidden_rows_fails_the_case() {
    run_resource_case(&Adapter::GeneratorUniqueUnscoped, case("generate-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "epsilon-kit-2")]
async fn a_uniqueness_suffix_counting_the_record_fails_the_case() {
    run_resource_case(&Adapter::GeneratorUniqueSelf, case("generate-scope")).await;
}

/// D105 and the real cursors of D148.
#[laravel::test]
async fn palette_scope_d105() {
    run_resource_case(&Adapter::Sound, case("palette-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: gamma: leak: the body leaks `Gamma Tool`")]
async fn a_palette_outside_the_scope_fails_the_case() {
    run_resource_case(&Adapter::NoScope, case("palette-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: internal: leak: the body leaks `internal-codes`")]
async fn a_palette_module_the_actor_may_not_see_fails_the_case() {
    run_resource_case(&Adapter::NoSee, case("palette-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: phone: leak: the body leaks `Alpha Widget`")]
async fn a_palette_matching_masked_values_fails_the_case() {
    run_resource_case(&Adapter::Unmasked, case("palette-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "admin: underscore: body")]
async fn a_palette_term_as_a_like_pattern_fails_the_case() {
    run_resource_case(&Adapter::Wildcards, case("palette-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "readonly: alpha: status 200, expected 403")]
async fn a_palette_without_its_ability_fails_the_case() {
    run_resource_case(&Adapter::NoPaletteAbility, case("palette-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "admin: bolt: /modules/0/cursor is missing")]
async fn palette_pages_ignoring_their_size_fail_the_case() {
    run_resource_case(&Adapter::PalettePageSizeIgnored, case("palette-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: bolt-page3: body")]
async fn a_palette_cursor_after_the_last_page_in_scope_fails_the_case() {
    run_resource_case(&Adapter::PaletteMoreUnscoped, case("palette-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: pin-next: body")]
async fn a_palette_page_matching_masked_values_fails_the_case() {
    run_resource_case(&Adapter::PaletteNextUnmasked, case("palette-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: bolt-next: leak: the body leaks `Bolt Ten`")]
async fn a_palette_page_not_scoped_again_fails_the_case() {
    run_resource_case(&Adapter::PaletteNextUnscoped, case("palette-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "admin: alpha: header Cache-Control Some(\"private, max-age=60\")")]
async fn a_cacheable_palette_fails_the_case() {
    run_resource_case(&Adapter::Cacheable, case("palette-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: short: body")]
async fn a_palette_reading_its_own_term_fails_the_case() {
    run_resource_case(&Adapter::OwnTerm, case("palette-scope")).await;
}

/// A copy of `access/options-scope` with the D126 steps added: `request` and the expected
/// steps of both actors are rewritten by `edit`.
fn d126_case(edit: impl Fn(&mut Value, &mut Value, &mut Value)) -> tempfile::TempDir {
    let directory = tempfile::TempDir::new().expect("a case directory");
    let source = case("options-scope");
    for entry in std::fs::read_dir(&source).expect("the case").flatten() {
        std::fs::copy(entry.path(), directory.path().join(entry.file_name())).expect("a copy");
    }
    let read = |name: &str| -> Value {
        serde_json::from_slice(&std::fs::read(directory.path().join(name)).expect(name))
            .expect(name)
    };
    // Only the admin and the manager play the D101 steps these tests grow: the viewer and the
    // search and key steps of D149 are left out.
    let mut described = read("case.json");
    described["actors"]
        .as_array_mut()
        .expect("actors")
        .retain(|actor| actor != "viewer");
    std::fs::write(directory.path().join("case.json"), described.to_string()).expect("case.json");
    std::fs::remove_file(directory.path().join("expected.viewer.protocol.json"))
        .expect("the viewer's answers");
    let d101 = |mut steps: Value| {
        steps["steps"]
            .as_array_mut()
            .expect("steps")
            .retain(|step| {
                ["related", "internal", "unknown"]
                    .contains(&step["id"].as_str().unwrap_or_default())
            });
        steps
    };
    let mut request = d101(read("request.json"));
    let mut admin = d101(read("expected.admin.protocol.json"));
    let mut manager = d101(read("expected.manager.protocol.json"));
    edit(&mut request, &mut admin, &mut manager);
    for (name, value) in [
        ("request.json", &request),
        ("expected.admin.protocol.json", &admin),
        ("expected.manager.protocol.json", &manager),
    ] {
        std::fs::write(directory.path().join(name), value.to_string()).expect(name);
    }
    directory
}

fn push(list: &mut Value, item: Value) {
    list["steps"].as_array_mut().expect("steps").push(item);
}

/// D126: a captured value feeds a later step, `restart` signs the same actor in again (a
/// signed-out call would answer 401), a preflight carries no cookie and gets no CORS grant
/// (`RequireXitekitHeader` refuses it before routing), and a multipart body is sent.
fn d126_steps(request: &mut Value, admin: &mut Value, manager: &mut Value) {
    request["vars"] = serde_json::json!({"field": "team_id", "first": "Nobody Item"});
    for expected in [&mut *admin, &mut *manager] {
        expected["steps"][0]["capture"] = serde_json::json!({"first": "/items/0/label"});
    }
    push(
        request,
        serde_json::json!({"id": "restarted", "method": "GET", "restart": true,
            "url": "/_xk/form/items.edit/options/{{field}}?search={{first}}"}),
    );
    push(
        request,
        serde_json::json!({"id": "preflight", "method": "OPTIONS",
            "url": "/_xk/form/items.edit/options/related_id",
            "headers": {"Origin": "https://evil.example", "Access-Control-Request-Method": "GET"}}),
    );
    push(
        request,
        serde_json::json!({"id": "upload", "method": "POST",
            "url": "/_xk/form/items.edit/options/related_id",
            "multipart": {"fields": {"note": "{{first}}"},
                "parts": [{"name": "file", "filename": "a.png", "mime": "image/png", "kind": "svg-script"}]}}),
    );
    for expected in [admin, manager] {
        push(
            expected,
            serde_json::json!({"id": "restarted", "status": 404}),
        );
        push(
            expected,
            serde_json::json!({"id": "preflight", "status": 400,
                "headers": {"Access-Control-Allow-Origin": null}}),
        );
        push(expected, serde_json::json!({"id": "upload", "status": 405}));
    }
}

#[laravel::test]
async fn the_runner_reads_the_d126_steps() {
    let case = d126_case(d126_steps);
    run_resource_case(&Adapter::Sound, case.path()).await;
}

#[laravel::test]
#[should_panic(expected = "related: nothing to capture as first at /items/99/label")]
async fn a_missing_capture_fails_the_case() {
    let case = d126_case(|request, admin, manager| {
        d126_steps(request, admin, manager);
        for expected in [admin, manager] {
            expected["steps"][0]["capture"] = serde_json::json!({"first": "/items/99/label"});
        }
    });
    run_resource_case(&Adapter::Sound, case.path()).await;
}

/// A captured key feeds a later URL: the fallback (`999999`) reaches no record and would
/// answer 404, the captured one is reachable and answers the options again (on
/// `replacement_id`, whose options keep the record itself, D149).
#[laravel::test]
async fn a_captured_value_fills_a_later_step() {
    let case = d126_case(|request, admin, manager| {
        request["vars"] = serde_json::json!({"firstKey": "999999"});
        push(
            request,
            serde_json::json!({"id": "keyed", "method": "GET",
                "url": "/_xk/form/items.edit/options/replacement_id?key={{firstKey}}"}),
        );
        for expected in [admin, manager] {
            expected["steps"][0]["capture"] = serde_json::json!({"firstKey": "/items/0/value"});
            let mut keyed = expected["steps"][0].clone();
            keyed["id"] = Value::from("keyed");
            keyed.as_object_mut().expect("a step").remove("capture");
            push(expected, keyed);
        }
    });
    run_resource_case(&Adapter::Sound, case.path()).await;
}

/// A captured value of four or more characters is a leak value of every later answer.
#[laravel::test]
#[should_panic(expected = "again: leak")]
async fn a_captured_value_in_a_later_answer_fails_the_case() {
    let case = d126_case(|request, admin, manager| {
        request["vars"] = serde_json::json!({"first": "Nobody Item"});
        push(
            request,
            serde_json::json!({"id": "again", "method": "GET",
                "url": "/_xk/form/items.edit/options/related_id"}),
        );
        for expected in [admin, manager] {
            expected["steps"][0]["capture"] = serde_json::json!({"first": "/items/0/label"});
            let mut again = expected["steps"][0].clone();
            again["id"] = Value::from("again");
            again.as_object_mut().expect("a step").remove("capture");
            push(expected, again);
        }
    });
    run_resource_case(&Adapter::Sound, case.path()).await;
}

#[laravel::test]
#[should_panic(expected = "upload: {{first}} is no page link outside /_xk/")]
async fn a_whole_url_placeholder_into_xk_fails_the_case() {
    let case = d126_case(|request, admin, manager| {
        d126_steps(request, admin, manager);
        request["steps"][5]["url"] = Value::from("{{first}}");
        request["vars"]["first"] = Value::from("/_xk/form/items.edit/options/related_id");
        for expected in [admin, manager] {
            expected["steps"][0]
                .as_object_mut()
                .expect("a step")
                .remove("capture");
        }
    });
    run_resource_case(&Adapter::Sound, case.path()).await;
}

/// D151: a copy of the D126 case run by the admin alone, where `manager` and `viewer` steps
/// go `as` those actors. `capture` is the pointer of the manager's answer kept as `peerKey`.
fn d151_case(capture: &'static str) -> tempfile::TempDir {
    let manager_answer = |id: &str| -> Value {
        let answers: Value = serde_json::from_slice(
            &std::fs::read(case("options-scope").join("expected.manager.protocol.json"))
                .expect("the manager's answers"),
        )
        .expect("JSON");
        answers["steps"]
            .as_array()
            .expect("steps")
            .iter()
            .find(|step| step["id"] == id)
            .expect("a step")
            .clone()
    };
    let related = manager_answer("related");
    let directory = d126_case(move |request, admin, _| {
        request["vars"] = serde_json::json!({"peerKey": "999999"});
        // The viewer may not use the form: its 403 shows the step went in its own session.
        push(
            request,
            serde_json::json!({"id": "as-viewer", "as": "viewer", "method": "GET",
                "url": "/_xk/form/items.edit/options/related_id"}),
        );
        // The manager's answer (fewer items than the admin's) shows its session too.
        push(
            request,
            serde_json::json!({"id": "as-manager", "as": "manager", "method": "GET",
                "url": "/_xk/form/items.edit/options/related_id"}),
        );
        // The fallback (`999999`) reaches no record and would answer 404.
        push(
            request,
            serde_json::json!({"id": "keyed", "method": "GET",
                "url": "/_xk/form/items.edit/options/replacement_id?key={{peerKey}}"}),
        );
        push(admin, serde_json::json!({"id": "as-viewer", "status": 403}));
        let mut peer = related.clone();
        peer["id"] = Value::from("as-manager");
        peer["capture"] = serde_json::json!({ "peerKey": capture });
        push(admin, peer);
        push(admin, serde_json::json!({"id": "keyed", "status": 200}));
    });
    let path = directory.path();
    let mut described: Value =
        serde_json::from_slice(&std::fs::read(path.join("case.json")).expect("case.json"))
            .expect("JSON");
    described["actors"] = serde_json::json!(["admin"]);
    std::fs::write(path.join("case.json"), described.to_string()).expect("case.json");
    std::fs::remove_file(path.join("expected.manager.protocol.json")).expect("the manager's");
    directory
}

/// D151: `as` steps go in the other actor's own login session, and the running actor sends the
/// value such a step captured.
#[laravel::test]
async fn the_runner_sends_what_an_as_step_captured_d151() {
    let case = d151_case("/items/2/value");
    run_resource_case(&Adapter::Sound, case.path()).await;
}

/// D151: a name an `as` step failed to capture never falls back to `vars`.
#[laravel::test]
#[should_panic(expected = "keyed: {{peerKey}} has no value from its `as` step")]
async fn a_name_an_as_step_did_not_capture_never_falls_back_d151() {
    let case = d151_case("/items/9/value");
    run_resource_case(&Adapter::Sound, case.path()).await;
}

/// D153: the admin's access becomes the manager's (fewer options) and then the viewer's
/// (`403`) in the same login session: a lost session would answer `401`.
fn d153_case() -> tempfile::TempDir {
    let manager_related = {
        let answers: Value = serde_json::from_slice(
            &std::fs::read(case("options-scope").join("expected.manager.protocol.json"))
                .expect("the manager's answers"),
        )
        .expect("JSON");
        answers["steps"]
            .as_array()
            .expect("steps")
            .iter()
            .find(|step| step["id"] == "related")
            .expect("a step")
            .clone()
    };
    let directory = d126_case(move |request, admin, _| {
        for (id, profile) in [("as-manager", "manager"), ("as-viewer", "viewer")] {
            push(
                request,
                serde_json::json!({"id": id, "becomes": profile, "method": "GET",
                    "url": "/_xk/form/items.edit/options/related_id"}),
            );
        }
        let mut managed = manager_related.clone();
        managed["id"] = Value::from("as-manager");
        push(admin, managed);
        push(admin, serde_json::json!({"id": "as-viewer", "status": 403}));
    });
    let path = directory.path();
    let mut described: Value =
        serde_json::from_slice(&std::fs::read(path.join("case.json")).expect("case.json"))
            .expect("JSON");
    described["actors"] = serde_json::json!(["admin"]);
    std::fs::write(path.join("case.json"), described.to_string()).expect("case.json");
    std::fs::remove_file(path.join("expected.manager.protocol.json")).expect("the manager's");
    directory
}

/// D153: `becomes` changes the access before its step and keeps the login session.
#[laravel::test]
async fn the_runner_changes_access_and_keeps_the_session_d153() {
    let case = d153_case();
    run_resource_case(&Adapter::Sound, case.path()).await;
}

/// D153: the runner's case sees a backend that does not apply the change.
#[laravel::test]
#[should_panic(expected = "as-manager: body")]
async fn an_access_change_left_unapplied_fails_d153() {
    let case = d153_case();
    run_resource_case(&IgnoresAccessChanges, case.path()).await;
}

/// [`Adapter::Sound`] whose access change writes nothing.
struct IgnoresAccessChanges;

impl ResourceCaseBackend for IgnoresAccessChanges {
    async fn application(&self, case: &ResourceCase) -> Application {
        Adapter::Sound.application(case).await
    }

    async fn sign_in(
        &self,
        app: &Application,
        case: &ResourceCase,
        actor: &CaseActor,
    ) -> Vec<TestResponse> {
        Adapter::Sound.sign_in(app, case, actor).await
    }

    async fn change_access(
        &self,
        app: &Application,
        case: &ResourceCase,
        actor: &CaseActor,
        profile: &CaseActor,
    ) {
        let _ = (app, case, actor, profile);
    }

    fn validate(&self, schema: &str, body: &Value) -> Result<(), String> {
        Adapter::Sound.validate(schema, body)
    }
}

#[laravel::test]
#[should_panic(expected = "manager: signed-moved: status 200, expected 404")]
async fn access_kept_from_sign_in_fails_the_signed_media_case_d153() {
    run_resource_case(&Adapter::AccessFromSignIn, case("signed-media")).await;
}

#[laravel::test]
#[should_panic(expected = "admin: chart-moved: body")]
async fn access_kept_from_sign_in_fails_the_dashboard_case_d153() {
    run_resource_case(&Adapter::AccessFromSignIn, case("dashboard-widgets")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: signed-moved: status 302, expected 404")]
async fn access_kept_from_sign_in_fails_the_signed_media_redirect_case_d153() {
    run_resource_case(&Adapter::AccessFromSignIn, case("signed-media-redirect")).await;
}

#[laravel::test]
#[should_panic(expected = "admin: child-load-demoted: status 200, expected 404")]
async fn access_kept_from_sign_in_fails_the_child_handle_case_d153() {
    run_resource_case(&Adapter::AccessFromSignIn, case("child-handle")).await;
}

#[laravel::test]
#[should_panic(expected = "admin: match-moved: body")]
async fn access_kept_from_sign_in_fails_the_search_engine_case_d153() {
    run_resource_case(&Adapter::AccessFromSignIn, case("search-engine-scope")).await;
}

/// D153: `becomes` names a profile the case does not run, without `as` or `restart`.
#[laravel::test]
#[should_panic(expected = "`becomes` names an actor the case runs")]
async fn becomes_a_running_actor_breaks_the_case_d153() {
    let case = d153_case();
    let path = case.path().join("request.json");
    let mut request: Value =
        serde_json::from_slice(&std::fs::read(&path).expect("request")).expect("JSON");
    let steps = request["steps"].as_array_mut().expect("steps");
    let last = steps.len() - 1;
    steps[last]["becomes"] = Value::from("admin");
    std::fs::write(&path, request.to_string()).expect("request");
    run_resource_case(&Adapter::Sound, case.path()).await;
}

#[laravel::test]
#[should_panic(expected = "as-viewer: no `restart` after a `becomes`")]
async fn a_restart_after_becomes_breaks_the_case_d153() {
    let case = d153_case();
    let path = case.path().join("request.json");
    let mut request: Value =
        serde_json::from_slice(&std::fs::read(&path).expect("request")).expect("JSON");
    let steps = request["steps"].as_array_mut().expect("steps");
    let last = steps.len() - 1;
    steps[last]["restart"] = Value::Bool(true);
    std::fs::write(&path, request.to_string()).expect("request");
    run_resource_case(&Adapter::Sound, case.path()).await;
}

/// [`Adapter::Sound`] that signs each actor in only once: a restart then leaves a guest.
struct SignsInOnce(std::cell::RefCell<std::collections::BTreeSet<String>>);

impl ResourceCaseBackend for SignsInOnce {
    async fn application(&self, case: &ResourceCase) -> Application {
        Adapter::Sound.application(case).await
    }

    async fn sign_in(
        &self,
        app: &Application,
        case: &ResourceCase,
        actor: &CaseActor,
    ) -> Vec<TestResponse> {
        if !self.0.borrow_mut().insert(actor.name_in_case.clone()) {
            return Vec::new();
        }
        Adapter::Sound.sign_in(app, case, actor).await
    }

    fn validate(&self, schema: &str, body: &Value) -> Result<(), String> {
        Adapter::Sound.validate(schema, body)
    }
}

#[laravel::test]
#[should_panic(expected = "restarted: status 401, expected 404")]
async fn a_restart_drops_the_session_and_needs_a_new_sign_in() {
    let case = d126_case(d126_steps);
    run_resource_case(&SignsInOnce(std::cell::RefCell::default()), case.path()).await;
}

#[laravel::test]
async fn table_export_d245() {
    run_resource_case(&Adapter::Sound, case("table-export")).await;
}

#[laravel::test]
async fn table_views_d246() {
    run_resource_case(&Adapter::Sound, case("table-views")).await;
}

#[laravel::test]
async fn locked_selection_d66() {
    run_resource_case(&Adapter::Sound, case("locked-selection")).await;
}

#[laravel::test]
async fn reveal_audit() {
    run_resource_case(&Adapter::Sound, case("reveal-audit")).await;
}

#[laravel::test]
#[should_panic(expected = "effects: the audit log holds []")]
async fn a_reveal_without_its_audit_entry_fails_the_case() {
    run_resource_case(&Adapter::NoAudit, case("reveal-audit")).await;
}

#[laravel::test]
#[should_panic(expected = "member: after-throttled: /props/errors/current_password is missing")]
async fn a_throttle_counted_after_validation_fails_the_case() {
    run_resource_case(&Adapter::ThrottlesLate, case("rate-limited-submit")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: order-forged")]
async fn a_page_table_reorder_outside_the_scope_fails_the_case() {
    run_resource_case(&Adapter::NoScope, case("reorder-policy")).await;
}

#[laravel::test]
async fn reorder_policy_d34() {
    run_resource_case(&Adapter::Sound, case("reorder-policy")).await;
}

#[laravel::test]
async fn reorder_invalid_d52() {
    run_resource_case(&Adapter::Sound, case("reorder-invalid")).await;
}

#[laravel::test]
async fn rate_limited_submit_d47() {
    run_resource_case(&Adapter::Sound, case("rate-limited-submit")).await;
}

/// D139: the demo claims it runs the cases, so a sound backend runs every case under
/// `fixtures/access` through the runner, every actor included; a case the spec adds fails here
/// until a test runs it. It searches the sources, so keep each sound run a plain passing test.
#[test]
fn every_access_case_runs_d139() {
    let sources = [
        include_str!("tests_access.rs"),
        include_str!("tests_access/table.rs"),
        include_str!("tests_access/form.rs"),
        include_str!("tests_access/dashboard.rs"),
        include_str!("tests_access/detail.rs"),
        include_str!("tests_access/media.rs"),
        include_str!("tests_access/change_log.rs"),
        include_str!("tests_cases.rs"),
    ];
    let mut missing = Vec::new();
    for entry in std::fs::read_dir(support::spec_dir().join("fixtures/access")).unwrap() {
        let name = entry.unwrap().file_name().to_string_lossy().into_owned();
        let runs = [
            format!("run_resource_case(&Adapter::Sound, case(\"{name}\"))"),
            format!("run_auth_case(&Demo, case(\"{name}\"))"),
            // D158: the mail case runs on the demo with its mail recorded.
            format!("run_auth_case(&Mailing::new(None), case(\"{name}\"))"),
        ];
        if !sources
            .iter()
            .any(|source| runs.iter().any(|run| source.contains(run.as_str())))
        {
            missing.push(name);
        }
    }
    assert!(missing.is_empty(), "cases no sound test runs: {missing:?}");
}

/// D139: the schemas the runner validates every case file with are closed, so the spec's
/// `unknown-*` negative controls are refused and its valid case files accepted.
#[test]
fn the_runner_refuses_invalid_case_files_d139() {
    let fixtures = support::spec_dir().join("fixtures");
    let mut checked_unknown = 0;
    for kind in [
        "case",
        "case-input",
        "case-actors",
        "case-request",
        "case-protocol",
    ] {
        let schema = format!("{kind}.schema.json");
        for (folder, valid) in [("valid", true), ("invalid", false)] {
            let Ok(files) = std::fs::read_dir(fixtures.join(kind).join(folder)) else {
                continue;
            };
            for file in files {
                let path = file.unwrap().path();
                let value = support::read_json(&path);
                let answer = ResourceCaseBackend::validate(&Adapter::Sound, &schema, &value);
                let unknown = path
                    .file_name()
                    .is_some_and(|name| name.to_string_lossy().starts_with("unknown-"));
                // Other invalid files break rules beyond the schema, which `check:cases` gates.
                if valid || unknown {
                    assert_eq!(answer.is_ok(), valid, "{}: {answer:?}", path.display());
                }
                checked_unknown += usize::from(unknown);
            }
        }
    }
    assert!(
        checked_unknown >= 5,
        "the unknown-* controls were not found"
    );
}

/// D139: a case file with a key the DSL does not define fails the case before any request,
/// instead of running with the key ignored.
#[laravel::test]
#[should_panic(expected = "input.json is not valid against case-input.schema.json")]
async fn a_case_file_with_an_unknown_key_fails_d139() {
    let copy = tempfile::TempDir::new().unwrap();
    let source = case("scoping");
    for entry in std::fs::read_dir(&source).unwrap() {
        let path = entry.unwrap().path();
        std::fs::copy(&path, copy.path().join(path.file_name().unwrap())).unwrap();
    }
    let mut input = support::read_json(&source.join("input.json"));
    input["table"]["unknownOption"] = Value::Bool(true);
    std::fs::write(copy.path().join("input.json"), input.to_string()).unwrap();
    run_resource_case(&Adapter::Sound, copy.path()).await;
}

#[laravel::test]
async fn search_engine_scope_d140() {
    run_resource_case(&Adapter::Sound, case("search-engine-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: stale-in: body")]
async fn an_unscoped_engine_query_fails_the_case() {
    run_resource_case(&Adapter::EngineUnscoped, case("search-engine-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "admin: see-only: body")]
async fn an_engine_indexing_hidden_columns_fails_the_case() {
    run_resource_case(&Adapter::EngineIndexesAll, case("search-engine-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: stale-scope: body")]
async fn trusting_the_engine_candidates_fails_the_case() {
    run_resource_case(&Adapter::EngineTrusted, case("search-engine-scope")).await;
}

#[laravel::test]
async fn include_scope_d141() {
    run_resource_case(&Adapter::Sound, case("include-scope")).await;
}

/// D186: a backend that caps the related rows before their scope fails the case.
#[laravel::test]
#[should_panic(expected = "manager: include: body")]
async fn include_cap_before_scope_fails_the_case_d186() {
    run_resource_case(&Adapter::IncludeCapBeforeScope, case("include-scope")).await;
}

/// D190: a backend that reads `include=` on a document request fails the case.
#[laravel::test]
#[should_panic(expected = "admin: document: leak")]
async fn a_document_reading_include_fails_d190() {
    run_resource_case(&Adapter::DocumentReadsInclude, case("include-scope")).await;
}

/// D194: a backend that reads a to-one include without the related scope fails the case.
#[laravel::test]
#[should_panic(expected = "manager: to-one: body")]
async fn an_unscoped_to_one_include_fails_d194() {
    run_resource_case(&Adapter::ToOneUnscoped, case("include-scope")).await;
}

/// D193: a backend that includes related rows for parents on other pages fails the case.
#[laravel::test]
#[should_panic(expected = "admin: paged: body")]
async fn including_parents_of_other_pages_fails_d193() {
    run_resource_case(&Adapter::IncludeEveryParent, case("include-scope")).await;
}

/// D192: a backend that trims `include=` names of ASCII whitespace only fails the case.
#[laravel::test]
#[should_panic(expected = "admin: whitespace: body")]
async fn an_ascii_trim_of_include_names_fails_d192() {
    run_resource_case(&Adapter::AsciiTrimsInclude, case("include-scope")).await;
}

/// D189: a backend that reads `include=` on a full Inertia visit fails the case.
#[laravel::test]
#[should_panic(expected = "admin: visit: body")]
async fn a_full_visit_reading_include_fails_d189() {
    run_resource_case(&Adapter::VisitReadsInclude, case("include-scope")).await;
}

/// D188: a backend that reads `include=` on an Inertia partial reload fails the case.
#[laravel::test]
#[should_panic(expected = "admin: inertia: body")]
async fn an_inertia_visit_reading_include_fails_d188() {
    run_resource_case(&Adapter::InertiaReadsInclude, case("include-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: include: body")]
async fn included_rows_outside_the_relation_scope_fail_the_case() {
    run_resource_case(&Adapter::NoScope, case("include-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "readonly: include: body")]
async fn an_ungated_include_fails_the_case() {
    run_resource_case(&Adapter::NoSee, case("include-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "admin: stale-value: body")]
async fn engine_cells_from_the_index_fail_the_case() {
    run_resource_case(&Adapter::EngineCells, case("search-engine-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "admin: deleted: body")]
async fn an_engine_total_before_the_recheck_fails_the_case() {
    run_resource_case(&Adapter::EngineCountsEarly, case("search-engine-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: include: leak")]
async fn unmasked_included_cells_fail_the_case() {
    run_resource_case(&Adapter::Unmasked, case("include-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "admin: bolt-expired: body")]
async fn a_palette_cursor_that_never_expires_fails_the_case_d161() {
    run_resource_case(&Adapter::CursorNoExpiry, case("palette-scope")).await;
}
