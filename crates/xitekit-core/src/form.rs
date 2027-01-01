//! Forms (`form.schema.json`, `auth.schema.json`).

use crate::ColumnRef;
use serde::{Deserialize, Serialize, Serializer};

use crate::access::{Permissions, visible};
use crate::common::{
    Back, Breadcrumb, Can, Key, LockedState, ModalOptions, SchemaVersion, is_endpoint,
};
use crate::field::{Field, HiddenFields};
use crate::number::checked;
use crate::serde_util::{present, wire_enum};

thread_local! {
    /// Set while a page is read or written: the page checks the D29 labels of its form itself,
    /// with its own `xk.i18n` rows (D112 item 3), so the form leaves them out.
    static IN_PAGE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Run `f` as part of a page, whose own check covers the labels of its form's preset fields.
pub(crate) fn in_page<R>(f: impl FnOnce() -> R) -> R {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            IN_PAGE.set(self.0);
        }
    }
    let _restore = Restore(IN_PAGE.replace(true));
    f()
}

wire_enum! {
    /// The form `kind`, always `form` (auth pages included, decision Q1).
    pub enum FormKind {
        /// `form`.
        Form = "form",
    }
}

wire_enum! {
    /// Form presentation.
    pub enum FormMode {
        /// Modal or drawer.
        Modal = "modal",
        /// Full page.
        Page = "page",
    }
}

wire_enum! {
    /// Server-side preset of an auth or profile page (§8.6).
    pub enum FormPreset {
        /// Sign in.
        Login = "auth.login",
        /// Create account (builder deferred).
        Register = "auth.register",
        /// Forgot password.
        Forgot = "auth.forgot",
        /// Reset password.
        Reset = "auth.reset",
        /// Verify email (builder deferred).
        Verify = "auth.verify",
        /// Two-factor sign-in challenge (D76, [`crate::auth::two_factor`]).
        Twofactor = "auth.twofactor",
        /// One-time-code page of a phone sign-in or sign-up (D109, [`crate::auth::otp`]).
        Otp = "auth.otp",
        /// Edit profile.
        ProfileEdit = "profile.edit",
        /// Change password.
        ProfilePassword = "profile.password",
        /// Two-factor settings of the signed-in actor (D76,
        /// [`crate::auth::profile_two_factor`]). Send it only to renderers on 0.6.0-alpha.7 or
        /// later.
        ProfileTwoFactor = "profile.twofactor",
        /// Sign-in providers of the signed-in actor (D215, [`crate::auth::profile_social`]).
        /// Send it only to renderers on a spec release with D215.
        ProfileSocial = "profile.social",
        /// An AI agent asks to connect to the MCP server (D241, [`crate::auth::consent`]).
        /// Send it only to renderers on a spec release with D241.
        AuthConsent = "auth.consent",
        /// The actor's MCP tokens and connected agents (D242, [`crate::auth::profile_mcp`]).
        /// Send it only to renderers on a spec release with D242.
        ProfileMcp = "profile.mcp",
        /// Where the actor is signed in now (D254, [`crate::auth::profile_sessions`]). Send it
        /// only to renderers on a spec release with D254.
        ProfileSessions = "profile.sessions",
        /// The password confirmation page before a protected call (D253,
        /// [`crate::auth::confirm_password`]). Send it only to renderers on a spec release with
        /// D253; an older one gets the same form without a preset.
        Confirm = "auth.confirm",
        /// The mailed code of a sign-in from a browser the actor has not confirmed (D256,
        /// [`crate::auth::new_browser`]). Send it only to renderers on a spec release with D256.
        Browser = "auth.browser",
    }
}

wire_enum! {
    /// Submit method.
    pub enum SubmitMethod {
        /// POST.
        Post = "post",
        /// PUT.
        Put = "put",
    }
}

/// The edited model `{key, label?, updatedAt?, version?}`. Preset forms have none.
///
/// The lock of an update is `version` when the model has one, else `updatedAt` (D67): see
/// [`SaveRequest::conflicts`]. Send `version` only to clients on 0.5.0-alpha.10 or later.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct FormModel {
    /// Key.
    pub key: Key,
    /// Label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Optimistic-lock token (UTC instant).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
    /// Opaque optimistic-lock token (D67), the lock instead of `updatedAt` when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

impl FormModel {
    /// The model with `key`. The update target is `endpoint + "/" +
    /// encodeURIComponent(String(key))` (D25), so a string key never contains `/` or `\\`.
    pub fn new(key: impl Into<Key>) -> Self {
        Self {
            key: key.into(),
            label: None,
            updated_at: None,
            version: None,
        }
    }

    /// Label.
    #[must_use]
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// The stored `updatedAt`, a UTC instant such as `2026-01-31T12:00:00Z`.
    #[must_use]
    pub fn updated_at(mut self, instant: impl Into<String>) -> Self {
        self.updated_at = Some(instant.into());
        self
    }

    /// The stored lock version (D67): 1 to 128 characters of `[A-Za-z0-9._~-]`. A per-write
    /// counter or random value is recommended; a value derived from the record's content must
    /// be a keyed MAC under a server-only secret whenever any input is hidden or masked.
    #[must_use]
    pub fn version(mut self, version: impl Into<String>) -> Self {
        self.version = Some(version.into());
        self
    }
}

/// Whether `value` is a `form.schema.json#/$defs/lockVersion`: 1 to 128 characters of
/// `[A-Za-z0-9._~-]` (D67).
#[must_use]
pub fn is_lock_version(value: &str) -> bool {
    (1..=128).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'~' | b'-'))
}

fn version_problem(what: &str, version: Option<&String>) -> Option<String> {
    version
        .filter(|version| !is_lock_version(version))
        .map(|version| {
            format!(
                "{what} `version` `{}` is not 1 to 128 characters of [A-Za-z0-9._~-]",
                version.escape_debug()
            )
        })
}

/// Page options of a `mode: page` form.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct FormPage {
    /// Where to go after saving.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub redirect_after_save: Option<crate::LocalHref>,
    /// Breadcrumbs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub breadcrumbs: Option<Vec<Breadcrumb>>,
    /// Back link; `Some(None)` is an explicit `null` (no back link).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub back: Option<Option<Back>>,
    /// D73: ask before leaving the page while the form (or a modal stacked on it) is dirty.
    /// The renderer defaults it to `true`; an `auth.*` preset is never guarded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirm_dirty_leave: Option<bool>,
}

impl FormPage {
    /// Page options without breadcrumbs or back link.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Where to go after saving (a same-origin `localHref`).
    #[must_use]
    pub fn redirect_after_save(mut self, target: impl Into<crate::LocalHref>) -> Self {
        self.redirect_after_save = Some(target.into());
        self
    }

    /// Breadcrumbs.
    #[must_use]
    pub fn breadcrumbs(mut self, breadcrumbs: impl IntoIterator<Item = Breadcrumb>) -> Self {
        self.breadcrumbs = Some(breadcrumbs.into_iter().collect());
        self
    }

    /// The back link (`back: {href}`).
    #[must_use]
    pub fn back(mut self, back: Back) -> Self {
        self.back = Some(Some(back));
        self
    }

    /// No back link: an explicit `back: null`.
    #[must_use]
    pub fn no_back(mut self) -> Self {
        self.back = Some(None);
        self
    }
    /// D73: whether to ask before leaving the page with unsaved changes (the renderer's
    /// default is `true`).
    #[must_use]
    pub fn confirm_dirty_leave(mut self, confirm: bool) -> Self {
        self.confirm_dirty_leave = Some(confirm);
        self
    }
}

/// Submit button.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct Submit {
    /// Label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Icon token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Method.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<SubmitMethod>,
}

/// A form schema (§4, §8.6, §8.15).
///
/// A field hidden with `visible_if(false)` or an unheld `.can(..)` is left out of `fields` and
/// its value is left out of `values` (§6a.6).
///
/// `Debug` output shows `"[redacted]"` for the value of every password input, so a form that
/// (wrongly) carries one never puts it in a log line.
///
/// The form rules are checked when a form is read as well as when it is serialized: `links`
/// only on `auth.*` presets, a plain endpoint path, no password value (D20), and unique input
/// names.
#[derive(Clone, PartialEq, Deserialize)]
// `remote = "Self"`: the derived `Deserialize` becomes an inherent function, wrapped by the
// checked impl.
#[serde(remote = "Self", rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct Form {
    /// `$v`.
    #[serde(rename = "$v")]
    pub v: SchemaVersion,
    /// Always `form`.
    pub kind: FormKind,
    /// Auth / profile preset.
    #[serde(default)]
    pub preset: Option<FormPreset>,
    /// Stable identifier.
    pub id: String,
    /// Modal or page.
    pub mode: FormMode,
    /// Title.
    #[serde(default)]
    pub title: Option<String>,
    /// Description (restricted inline markup).
    #[serde(default)]
    pub description: Option<String>,
    /// Endpoint path.
    pub endpoint: String,
    /// Edited model.
    #[serde(default)]
    pub model: Option<FormModel>,
    /// Modal options.
    #[serde(default)]
    pub modal: Option<ModalOptions>,
    /// Page options.
    #[serde(default)]
    pub page: Option<FormPage>,
    /// Initial values by field name.
    pub values: serde_json::Map<String, serde_json::Value>,
    /// Fields.
    pub fields: Vec<Field>,
    /// Client rule hints by field.
    #[serde(default)]
    pub rules_client: Option<std::collections::BTreeMap<String, Vec<String>>>,
    /// Submit button.
    #[serde(default)]
    pub submit: Option<Submit>,
    /// Policy hints.
    #[serde(default)]
    pub can: Option<Can>,
    /// Locked state handle.
    #[serde(default)]
    pub locked: Option<LockedState>,
    /// i18n namespace.
    #[serde(default)]
    pub i18n: Option<String>,
    /// Links of an `auth.*` preset page (`forgot`, `register`); only on `auth.*` presets, never
    /// empty. An absent link is not rendered.
    #[serde(default)]
    pub links: Option<crate::auth::AuthLinks>,
    /// D76: the actor's two-factor state, only on (and always on) a `profile.twofactor` form.
    #[serde(default)]
    pub two_factor: Option<crate::auth::TwoFactorState>,
    /// D215: external sign-in buttons, only on an `auth.login` form.
    #[serde(default)]
    pub providers: Option<Vec<crate::auth::AuthProvider>>,
    /// D215: the actor's sign-in providers, only on (and always on) a `profile.social` form.
    #[serde(default)]
    pub social: Option<crate::auth::SocialState>,
    /// D241: the authorization request, only on (and always on) an `auth.consent` form.
    #[serde(default)]
    pub consent: Option<crate::auth::ConsentState>,
    /// D242: the actor's MCP access, only on (and always on) a `profile.mcp` form.
    #[serde(default)]
    pub mcp: Option<crate::auth::McpState>,
    /// D254: the actor's sign-ins, only on (and always on) a `profile.sessions` form.
    #[serde(default)]
    pub sessions: Option<crate::auth::SessionsState>,
    /// D123: wizard steps ([`Form::step`]), in order.
    #[serde(default)]
    pub steps: Option<Vec<FormStep>>,
}

/// Most steps of a wizard form (D123).
pub const MAX_FORM_STEPS: usize = 10;

/// One step of a wizard form (`form.schema.json#/$defs/step`, D123): an identifier, a title
/// (1 to 100 characters), an optional description (1 to 300) and the top-level fields it shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct FormStep {
    /// Identifier.
    pub id: String,
    /// Title.
    pub title: String,
    /// Description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Names of top-level fields, in order.
    pub fields: Vec<String>,
}

impl FormStep {
    /// Step `id` titled `title`, showing `fields`.
    pub fn new(
        id: impl Into<String>,
        title: impl Into<String>,
        fields: impl IntoIterator<Item = impl ColumnRef>,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            description: None,
            fields: fields
                .into_iter()
                .map(ColumnRef::into_column_name)
                .collect(),
        }
    }

    /// Description.
    #[must_use]
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    fn problem(&self) -> Option<String> {
        let chars = |text: &str| text.chars().count();
        if !crate::common::is_identifier(&self.id) {
            return Some(format!(
                "step id `{}` is not an identifier",
                self.id.escape_debug()
            ));
        }
        if !(1..=100).contains(&chars(&self.title)) {
            return Some(format!(
                "step `{}`: the title has 1 to 100 characters",
                self.id
            ));
        }
        if self
            .description
            .as_deref()
            .is_some_and(|text| !(1..=300).contains(&chars(text)))
        {
            return Some(format!(
                "step `{}`: the description has 1 to 300 characters",
                self.id
            ));
        }
        if self.fields.is_empty() {
            return Some(format!("step `{}` lists no field", self.id));
        }
        if let Some(name) = self.fields.iter().find(|name| !crate::is_name(name)) {
            return Some(format!(
                "step `{}`: `{}` is not a field name",
                self.id,
                name.escape_debug()
            ));
        }
        None
    }
}

impl Form {
    /// A page form posting to `endpoint`, without fields.
    pub fn new(id: impl Into<String>, endpoint: impl Into<String>) -> Self {
        Self {
            v: SchemaVersion,
            kind: FormKind::Form,
            preset: None,
            id: id.into(),
            mode: FormMode::Page,
            title: None,
            description: None,
            endpoint: endpoint.into(),
            model: None,
            modal: None,
            page: None,
            values: serde_json::Map::new(),
            fields: Vec::new(),
            rules_client: None,
            submit: None,
            can: None,
            locked: None,
            i18n: None,
            links: None,
            two_factor: None,
            providers: None,
            social: None,
            consent: None,
            mcp: None,
            sessions: None,
            steps: None,
        }
    }

    /// D123: add a wizard step. Steps (2 to 10) together name every top-level field exactly
    /// once; the renderer keeps every value in memory and saves them with one submit, so the
    /// server validates the whole form on save as always. Not on `auth.*` and `profile.*`
    /// presets. A field the actor is not sent leaves its step, and a step left without fields
    /// is not sent; fewer than two steps left send no steps.
    #[must_use]
    pub fn step(mut self, step: FormStep) -> Self {
        self.steps.get_or_insert_with(Vec::new).push(step);
        self
    }

    /// A preset page form (`mode: page`, no model). Prefer the builders in [`crate::auth`].
    pub fn preset(preset: FormPreset, id: impl Into<String>, endpoint: impl Into<String>) -> Self {
        let mut form = Self::new(id, endpoint);
        form.preset = Some(preset);
        form
    }

    /// Title.
    #[must_use]
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Description.
    #[must_use]
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Show as a modal.
    #[must_use]
    pub fn modal(mut self, options: ModalOptions) -> Self {
        self.mode = FormMode::Modal;
        self.modal = Some(options);
        self
    }

    /// The edited model.
    #[must_use]
    pub fn model(mut self, model: FormModel) -> Self {
        self.model = Some(model);
        self
    }

    /// Page options (breadcrumbs, back link).
    #[must_use]
    pub fn page(mut self, page: FormPage) -> Self {
        self.page = Some(page);
        self
    }

    /// The back link of the form page (`page.back`), keeping the other page options.
    #[must_use]
    pub fn back(mut self, back: Back) -> Self {
        self.page.get_or_insert_with(FormPage::default).back = Some(Some(back));
        self
    }

    /// No back link (`page.back: null`), keeping the other page options.
    #[must_use]
    pub fn no_back(mut self) -> Self {
        self.page.get_or_insert_with(FormPage::default).back = Some(None);
        self
    }

    /// Add a field. Its initial value is the field's empty value (`""`, `false`, `[]` or
    /// `null`) unless [`value`](Self::value) sets one. A `file` or `media_gallery` field gets
    /// none: without a value the client keeps its `existing` media (D69 item 7), where `[]`
    /// would remove them all.
    #[must_use]
    pub fn field(mut self, field: Field) -> Self {
        let upload = matches!(
            field.field_type,
            crate::FieldType::File | crate::FieldType::MediaGallery
        );
        if !upload && !self.values.contains_key(&field.name) {
            // D113: a masked field starts without a value, so without a mask string.
            let empty = if field.masked == Some(true) {
                serde_json::Value::Null
            } else {
                field.empty_value()
            };
            self.values.insert(field.name.clone(), empty);
        }
        self.fields.push(field);
        self
    }

    /// Remove the field named `name` and its initial value (and, for a text input with
    /// `confirmation: true`, the value of its `<name>_confirmation` input). A preset's own field,
    /// such as the remember-me checkbox of `auth.login`, can be left out this way; nothing
    /// happens when there is no such field.
    #[must_use]
    pub fn without_field(mut self, name: &str) -> Self {
        let confirmations: Vec<String> = self
            .fields
            .iter()
            .filter(|field| field.name == name && field.confirmation == Some(true))
            .map(|field| format!("{}_confirmation", field.name))
            .collect();
        self.fields.retain(|field| field.name != name);
        self.values.remove(name);
        for confirmation in confirmations {
            self.values.remove(&confirmation);
        }
        self
    }

    /// Add a field without an initial value in `values`.
    #[must_use]
    pub fn field_without_value(mut self, field: Field) -> Self {
        self.fields.push(field);
        self
    }

    /// Set an initial value.
    #[must_use]
    pub fn value(mut self, name: impl ColumnRef, value: impl Into<serde_json::Value>) -> Self {
        self.values.insert(name.into_column_name(), value.into());
        self
    }

    /// Submit button label and method.
    #[must_use]
    pub fn submit(mut self, label: impl Into<String>, method: SubmitMethod) -> Self {
        self.submit = Some(Submit {
            label: Some(label.into()),
            icon: None,
            method: Some(method),
        });
        self
    }

    /// Submit with `method` and no label: preset forms then take the label from the
    /// dictionaries (`auth.<preset>.submit`, D15).
    #[must_use]
    pub fn submit_method(mut self, method: SubmitMethod) -> Self {
        self.submit = Some(Submit {
            label: None,
            icon: None,
            method: Some(method),
        });
        self
    }

    /// A `can` hint.
    #[must_use]
    pub fn can(mut self, ability: impl Into<String>, allowed: bool) -> Self {
        self.can
            .get_or_insert_with(Can::new)
            .insert(ability.into(), allowed);
        self
    }

    /// Resolve the `.can(..)` permissions of the fields.
    #[must_use]
    pub fn authorize<P: Permissions + ?Sized>(mut self, permissions: &P) -> Self {
        for field in &mut self.fields {
            field.authorize(permissions);
        }
        self
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FormWire<'a> {
    #[serde(rename = "$v")]
    v: SchemaVersion,
    kind: FormKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    preset: Option<FormPreset>,
    id: &'a str,
    mode: FormMode,
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<&'a String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<&'a String>,
    endpoint: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    model: Option<&'a FormModel>,
    #[serde(skip_serializing_if = "Option::is_none")]
    modal: Option<&'a ModalOptions>,
    #[serde(skip_serializing_if = "Option::is_none")]
    page: Option<&'a FormPage>,
    #[serde(serialize_with = "checked")]
    values: serde_json::Map<String, serde_json::Value>,
    #[serde(serialize_with = "visible")]
    fields: &'a [Field],
    #[serde(skip_serializing_if = "Option::is_none")]
    rules_client: Option<&'a std::collections::BTreeMap<String, Vec<String>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    submit: Option<&'a Submit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    can: Option<&'a Can>,
    #[serde(skip_serializing_if = "Option::is_none")]
    locked: Option<&'a LockedState>,
    #[serde(skip_serializing_if = "Option::is_none")]
    i18n: Option<&'a String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    links: Option<&'a crate::auth::AuthLinks>,
    #[serde(skip_serializing_if = "Option::is_none")]
    two_factor: Option<&'a crate::auth::TwoFactorState>,
    #[serde(skip_serializing_if = "Option::is_none")]
    providers: Option<&'a Vec<crate::auth::AuthProvider>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    social: Option<&'a crate::auth::SocialState>,
    #[serde(skip_serializing_if = "Option::is_none")]
    consent: Option<&'a crate::auth::ConsentState>,
    #[serde(skip_serializing_if = "Option::is_none")]
    mcp: Option<&'a crate::auth::McpState>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sessions: Option<&'a crate::auth::SessionsState>,
    #[serde(skip_serializing_if = "Option::is_none")]
    steps: Option<Vec<FormStep>>,
}

impl Form {
    /// The form rules JSON Schema states across keys that the types check themselves: `links`
    /// only on `auth.*` presets and never empty, `autocomplete` on the email and password inputs
    /// of a preset form (`presetRules`), a plain endpoint path, the mask string as the value of
    /// a masked field, and no password value (D20). Rules the spec states but JSON Schema cannot
    /// express: input names (the field names and the `_confirmation` inputs) are unique (D28),
    /// and on a preset form every rendered field without a dictionary label carries `label`
    /// (D29).
    /// D29, D112 item 3: on a preset form, every rendered field that no dictionary row labels
    /// (an application field such as `first_name`) carries a non-blank `label`. Not rendered: a
    /// field that is not sent, a hidden input and a field with `visible: false` (D27). On a page,
    /// a non-blank `auth.field.<name>` row of the page's own `xk.i18n` (`page_rows`) labels the
    /// field too; a bare form has none.
    pub(crate) fn label_problem(
        &self,
        page_rows: Option<&std::collections::BTreeMap<String, String>>,
    ) -> Option<String> {
        let row = |name: &str| {
            page_rows
                .and_then(|rows| rows.get(&format!("auth.field.{name}")))
                .is_some_and(|text| !text.trim().is_empty())
        };
        let field = self.fields.iter().find(|field| {
            field.is_visible()
                && field.visible != Some(false)
                && field.input_type != Some(crate::InputType::Hidden)
                && !crate::auth::dictionary_labels(field)
                && !row(&field.name)
                && field
                    .label
                    .as_deref()
                    .is_none_or(|label| label.trim().is_empty())
        });
        (self.preset.is_some() && field.is_some()).then(|| {
            format!(
                "form `{}`: field `{}` of a preset form has no dictionary label and needs a \
                 `label` (D29)",
                self.id,
                field
                    .map(|field| field.name.escape_debug().to_string())
                    .unwrap_or_default()
            )
        })
    }

    fn problem(&self) -> Option<String> {
        if !crate::common::is_identifier(&self.id) {
            return Some(format!(
                "form id `{}` is not an identifier (`^[a-z0-9][a-z0-9_.-]*$`)",
                self.id.escape_debug()
            ));
        }
        // D28: values, errors and old input are keyed by name, so two inputs of one name (two
        // fields, or a field and the `_confirmation` input of another) would share them. Every
        // field counts, sent or not: the names are the form's.
        let mut names: Vec<String> = Vec::new();
        for field in &self.fields {
            let confirmation = (field.field_type == crate::FieldType::Text
                && field.confirmation == Some(true))
            .then(|| format!("{}_confirmation", field.name));
            for name in std::iter::once(field.name.clone()).chain(confirmation) {
                if names.contains(&name) {
                    return Some(format!(
                        "form `{}`: two inputs are named `{}` (input names are unique, D28)",
                        self.id,
                        name.escape_debug()
                    ));
                }
                names.push(name);
            }
        }
        // D69 item 7: an upload field's value is kept media only: `{id}` of its `existing`.
        if let Some((field, problem)) = self.fields.iter().find_map(|field| {
            crate::upload::value_problem(field, &self.values).map(|problem| (field, problem))
        }) {
            return Some(format!(
                "form `{}`: the value of upload field `{}` {problem} (D69)",
                self.id,
                field.name.escape_debug()
            ));
        }
        // `presetRules`: on a preset form, every email or password text input that is sent
        // declares `autocomplete`, the preset's own inputs and the application's alike.
        if self.preset.is_some()
            && let Some(field) = self.fields.iter().find(|field| {
                field.is_visible()
                    && field.field_type == crate::FieldType::Text
                    && matches!(
                        field.input_type,
                        Some(crate::InputType::Email | crate::InputType::Password)
                    )
                    && field.autocomplete.is_none()
            })
        {
            return Some(format!(
                "form `{}`: email or password input `{}` of a preset form needs `autocomplete` \
                 (presetRules)",
                self.id,
                field.name.escape_debug()
            ));
        }
        if let Some(problem) = crate::field::current_password_problem(&self.fields) {
            return Some(format!("form `{}`: {problem}", self.id));
        }
        // D112 item 5: on `auth.twofactor`, `code` is a one-time code for the browser and
        // `recovery_code` is never filled in by it.
        if self.preset == Some(FormPreset::Twofactor)
            && let Some(field) = self.fields.iter().find(|field| {
                field.is_visible()
                    && match field.name.as_str() {
                        "code" => field.autocomplete.as_deref() != Some("one-time-code"),
                        "recovery_code" => field.autocomplete.as_deref() != Some("off"),
                        _ => false,
                    }
            })
        {
            return Some(format!(
                "form `{}`: on `auth.twofactor`, `code` sends `autocomplete: \"one-time-code\"` \
                 and `recovery_code` `\"off\"`; `{}` does not (D112)",
                self.id,
                field.name.escape_debug()
            ));
        }
        if !IN_PAGE.get()
            && let Some(problem) = self.label_problem(None)
        {
            return Some(problem);
        }
        if let Some(links) = &self.links {
            if !self.is_auth_preset() {
                return Some(format!(
                    "form `{}`: `links` are only allowed on `auth.*` presets",
                    self.id
                ));
            }
            if links.is_empty() {
                return Some(format!("form `{}`: `links` is empty", self.id));
            }
        }
        if !is_endpoint(&self.endpoint) {
            return Some(format!(
                "form `{}`: endpoint `{}` is not a plain path",
                self.id,
                self.endpoint.escape_debug()
            ));
        }
        if let Some(instant) = self
            .model
            .as_ref()
            .and_then(|model| model.updated_at.as_ref())
            .filter(|instant| !is_instant(instant))
        {
            return Some(format!(
                "form `{}`: model `updatedAt` `{}` is not a UTC instant (YYYY-MM-DDTHH:MM:SSZ)",
                self.id,
                instant.escape_debug()
            ));
        }
        if let Some(problem) = version_problem(
            &format!("form `{}`: model", self.id),
            self.model.as_ref().and_then(|model| model.version.as_ref()),
        ) {
            return Some(problem);
        }
        // D25: the targets the client computes from the endpoint are same-origin targets: the
        // update target `endpoint + "/" + encodeURIComponent(String(model.key))`, `validate`
        // (live validation needs no flag) and `resolve` when a field has dependents.
        let model_target = self.model.as_ref().map(|model| match &model.key {
            Key::Int(int) => int.to_string(),
            Key::Str(key) => crate::common::encode_uri_component(key),
        });
        let resolves = self.fields.iter().any(|field| field.depends_on.is_some());
        if let Some(problem) = model_target
            .iter()
            .map(String::as_str)
            .chain(std::iter::once("validate"))
            .chain(resolves.then_some("resolve"))
            .find_map(|suffix| crate::common::target_problem(&self.endpoint, suffix))
        {
            return Some(format!("form `{}`: {problem}", self.id));
        }
        // D114: a non-geographic number only in a field that accepts one, and never on an
        // `auth.*` or `profile.*` form, where a phone input names an account.
        if (self.is_auth_preset() || self.is_profile_preset())
            && let Some(field) = self
                .fields
                .iter()
                .find(|field| field.any_accepts_non_geographic())
        {
            return Some(format!(
                "form `{}`: phone input `{}` accepts non-geographic numbers; `auth.*` and \
                 `profile.*` forms never do (D114)",
                self.id, field.name
            ));
        }
        // D114 item 2: send a stored value the field no longer accepts through
        // `Field::sendable_phone_value` (it becomes `null`).
        if let Some(field) = self.fields.iter().find(|field| {
            self.values
                .get(&field.name)
                .is_some_and(|value| field.stray_non_geographic(value))
        }) {
            return Some(format!(
                "form `{}`: phone input `{}` carries a non-geographic value without \
                 `nonGeographic` (D114)",
                self.id, field.name
            ));
        }
        // A masked field carries the mask string its mask can produce, never a structured raw
        // value (§6a.6, D113).
        if let Some(field) = self.fields.iter().find(|field| {
            field.masked == Some(true)
                && !match self.values.get(&field.name) {
                    None | Some(serde_json::Value::Null) => true,
                    Some(serde_json::Value::String(masked)) => {
                        field.mask.as_ref().is_some_and(|mask| mask.fits(masked))
                    }
                    Some(_) => false,
                }
        }) {
            return Some(format!(
                "form `{}`: the value of masked field `{}` must be a mask string of its mask",
                self.id, field.name
            ));
        }
        // D20: a password input is never pre-filled, also when the form is shown again after a
        // failed submit. The value's text is not quoted in the error.
        if let Some(name) = self.password_inputs().find(|name| {
            !matches!(
                self.values.get(name.as_str()),
                None | Some(serde_json::Value::Null)
            ) && self.values.get(name.as_str()) != Some(&serde_json::Value::from(""))
        }) {
            return Some(format!(
                "form `{}`: password input `{name}` must not carry a value (D20)",
                self.id
            ));
        }
        if let Some(problem) = self.social_problem() {
            return Some(problem);
        }
        if let Some(problem) = self.mcp_problem() {
            return Some(format!("form `{}`: {problem}", self.id));
        }
        if let Some(problem) = self.sessions_problem() {
            return Some(format!("form `{}`: {problem}", self.id));
        }
        if let Some(problem) = self.two_factor_problem() {
            return Some(format!("form `{}`: {problem}", self.id));
        }
        if let Some(problem) = self.identifier_problem() {
            return Some(format!("form `{}`: {problem}", self.id));
        }
        if let Some(problem) = self.nested_problem() {
            return Some(format!("form `{}`: {problem}", self.id));
        }
        self.child_ref_problem(false)
            .map(|problem| format!("form `{}`: {problem}", self.id))
    }

    /// D121–D123: group and repeater values of the right shape, and wizard steps that name
    /// every top-level field once.
    fn nested_problem(&self) -> Option<String> {
        if let Some(problem) = self.fields.iter().find_map(|field| {
            self.values
                .get(&field.name)
                .and_then(|value| crate::nested::value_problem(field, value))
        }) {
            return Some(format!("{problem} (D121)"));
        }
        let Some(steps) = &self.steps else {
            return None;
        };
        if self.is_auth_preset() || self.is_profile_preset() {
            return Some("`auth.*` and `profile.*` forms have no steps (D123)".to_owned());
        }
        if !(2..=MAX_FORM_STEPS).contains(&steps.len()) {
            return Some(format!(
                "a wizard has 2 to {MAX_FORM_STEPS} steps, not {} (D123)",
                steps.len()
            ));
        }
        if let Some(problem) = steps.iter().find_map(FormStep::problem) {
            return Some(format!("{problem} (D123)"));
        }
        let ids: Vec<String> = steps.iter().map(|step| step.id.clone()).collect();
        if let Some(problem) = crate::serde_util::duplicate("step ids", &ids) {
            return Some(format!("{problem} (D123)"));
        }
        let named: Vec<&String> = steps.iter().flat_map(|step| &step.fields).collect();
        for field in &self.fields {
            let times = named.iter().filter(|name| ***name == field.name).count();
            if times != 1 {
                return Some(format!(
                    "the steps name field `{}` {times} times, not once (D123)",
                    field.name
                ));
            }
        }
        if let Some(name) = named
            .iter()
            .find(|name| !self.fields.iter().any(|field| field.name == ***name))
        {
            return Some(format!(
                "a step names `{}`, which is no top-level field (D123)",
                name.escape_debug()
            ));
        }
        None
    }

    /// D76: `twoFactor` only on, and always on, a `profile.twofactor` form, whose endpoint is
    /// under `/_xk/profile/` and which re-authenticates with a current-password input or a
    /// `code` field (a current-password input while two-factor is disabled); the one-time
    /// inputs of a two-factor preset (`code`, `recovery_code`, every `one-time-code` input)
    /// never carry a value; nor, by D109, any other one-time input
    /// ([`is_one_time_input`](Self::is_one_time_input)).
    fn two_factor_problem(&self) -> Option<String> {
        let settings = self.preset == Some(FormPreset::ProfileTwoFactor);
        match (&self.two_factor, settings) {
            (Some(_), false) => {
                return Some(
                    "`twoFactor` is only allowed on a `profile.twofactor` form (D76)".into(),
                );
            }
            (None, true) => {
                return Some("a `profile.twofactor` form needs `twoFactor` (D76)".into());
            }
            (Some(state), true) => {
                if let Some(problem) = state.problem() {
                    return Some(problem);
                }
                if !is_profile_endpoint(&self.endpoint) {
                    return Some(format!(
                        "the endpoint `{}` of a `profile.twofactor` form is not under \
                         `/_xk/profile/` (D76)",
                        self.endpoint.escape_debug()
                    ));
                }
                let sent = || self.fields.iter().filter(|field| field.is_visible());
                let current_password = sent().any(|field| {
                    field.input_type == Some(crate::InputType::Password)
                        && field.autocomplete.as_deref() == Some("current-password")
                });
                let code = sent().any(|field| field.name == "code");
                if !current_password && !code {
                    return Some(
                        "a `profile.twofactor` form needs a current-password input or a `code` \
                         field (D76)"
                            .into(),
                    );
                }
                if state.status == crate::auth::TwoFactorStatus::Disabled && !current_password {
                    return Some(
                        "a disabled `profile.twofactor` form needs a current-password input (D76)"
                            .into(),
                    );
                }
            }
            (None, false) => {}
        }
        self.values
            .iter()
            .find(|(name, value)| {
                self.is_one_time_input(name)
                    && !matches!(value, serde_json::Value::Null)
                    && value.as_str() != Some("")
            })
            .map(|(name, _)| {
                let rule = if self.is_two_factor_preset() {
                    "two-factor codes are never echoed (D76)"
                } else {
                    "one-time codes are never echoed (D109)"
                };
                format!(
                    "one-time input `{}` carries a value; {rule}",
                    name.escape_debug()
                )
            })
    }

    /// D215: `providers` only on an `auth.login` form (1 to 8, unique ids, start endpoints);
    /// `social` only on, and always on, a `profile.social` form under `/_xk/profile/` that
    /// re-authenticates with a current-password input or a `code` field.
    fn social_problem(&self) -> Option<String> {
        if let Some(providers) = &self.providers {
            if self.preset != Some(FormPreset::Login) {
                return Some("`providers` is only allowed on an `auth.login` form (D215)".into());
            }
            if let Some(problem) = crate::social::providers_problem(providers) {
                return Some(problem);
            }
        }
        let settings = self.preset == Some(FormPreset::ProfileSocial);
        match (&self.social, settings) {
            (Some(_), false) => {
                Some("`social` is only allowed on a `profile.social` form (D215)".into())
            }
            (None, true) => Some("a `profile.social` form needs `social` (D215)".into()),
            (Some(state), true) => {
                if let Some(problem) = state.problem() {
                    return Some(problem);
                }
                if !is_profile_endpoint(&self.endpoint) {
                    return Some(format!(
                        "the endpoint `{}` of a `profile.social` form is not under \
                         `/_xk/profile/` (D215)",
                        self.endpoint.escape_debug()
                    ));
                }
                let reauthenticates =
                    self.fields
                        .iter()
                        .filter(|field| field.is_visible())
                        .any(|field| {
                            field.name == "code"
                                || (field.input_type == Some(crate::InputType::Password)
                                    && field.autocomplete.as_deref() == Some("current-password"))
                        });
                (!reauthenticates).then(|| {
                    "a `profile.social` form needs a current-password input or a `code` field \
                     (D215)"
                        .into()
                })
            }
            (None, false) => None,
        }
    }

    /// D241, D242: `consent` only on (and always on) an `auth.consent` form under `/_xk/auth/`
    /// that carries a re-authentication field while `consent.reauth` names a level; `mcp` only
    /// on (and always on) a `profile.mcp` form under `/_xk/profile/` whose fields match
    /// `mcp.reauth`.
    fn mcp_problem(&self) -> Option<String> {
        let has_code = || self.has_code_field();
        let has_password = || self.has_current_password_field();
        let consent_page = self.preset == Some(FormPreset::AuthConsent);
        match (&self.consent, consent_page) {
            (Some(_), false) => {
                return Some("`consent` is only allowed on an `auth.consent` form (D241)".into());
            }
            (None, true) => return Some("an `auth.consent` form needs `consent` (D241)".into()),
            (Some(state), true) => {
                if let Some(problem) = state.problem() {
                    return Some(problem);
                }
                if !is_auth_endpoint(&self.endpoint) {
                    return Some(format!(
                        "the endpoint `{}` of an `auth.consent` form is not under `/_xk/auth/` \
                         (D241)",
                        self.endpoint.escape_debug()
                    ));
                }
                if !state.reauth.is_empty() && !has_code() && !has_password() {
                    return Some(
                        "an `auth.consent` form whose `reauth` names a level needs a \
                         current-password input or a `code` field (D241)"
                            .into(),
                    );
                }
            }
            (None, false) => {}
        }
        let mcp_page = self.preset == Some(FormPreset::ProfileMcp);
        match (&self.mcp, mcp_page) {
            (Some(_), false) => Some("`mcp` is only allowed on a `profile.mcp` form (D242)".into()),
            (None, true) => Some("a `profile.mcp` form needs `mcp` (D242)".into()),
            (Some(state), true) => {
                if let Some(problem) = state.problem() {
                    return Some(problem);
                }
                if !is_profile_endpoint(&self.endpoint) {
                    return Some(format!(
                        "the endpoint `{}` of a `profile.mcp` form is not under `/_xk/profile/` \
                         (D242)",
                        self.endpoint.escape_debug()
                    ));
                }
                match state.reauth {
                    crate::auth::McpReauth::Code if !has_code() => Some(
                        "a `profile.mcp` form that re-authenticates with `code` has no code \
                         field (D242)"
                            .into(),
                    ),
                    crate::auth::McpReauth::Password if !has_password() => Some(
                        "a `profile.mcp` form that re-authenticates with the password has no \
                         current-password input (D242)"
                            .into(),
                    ),
                    _ => None,
                }
            }
            (None, false) => None,
        }
    }

    fn has_code_field(&self) -> bool {
        self.fields
            .iter()
            .any(|field| field.is_visible() && field.name == "code")
    }

    fn has_current_password_field(&self) -> bool {
        self.fields.iter().any(|field| {
            field.is_visible()
                && field.input_type == Some(crate::InputType::Password)
                && field.autocomplete.as_deref() == Some("current-password")
        })
    }

    /// D254: `sessions` only on (and always on) a `profile.sessions` form under
    /// `/_xk/profile/` that carries the field `sessions.reauth` names and not the other kind.
    fn sessions_problem(&self) -> Option<String> {
        let page = self.preset == Some(FormPreset::ProfileSessions);
        let state = match (&self.sessions, page) {
            (None, false) => return None,
            (Some(_), false) => {
                return Some(
                    "`sessions` is only allowed on a `profile.sessions` form (D254)".into(),
                );
            }
            (None, true) => {
                return Some("a `profile.sessions` form needs `sessions` (D254)".into());
            }
            (Some(state), true) => state,
        };
        if let Some(problem) = state.problem() {
            return Some(problem);
        }
        if !is_profile_endpoint(&self.endpoint) {
            return Some(format!(
                "the endpoint `{}` of a `profile.sessions` form is not under `/_xk/profile/` (D254)",
                self.endpoint.escape_debug()
            ));
        }
        let code = state.reauth == crate::auth::McpReauth::Code;
        let password = state.reauth == crate::auth::McpReauth::Password;
        (self.has_code_field() != code || self.has_current_password_field() != password).then(
            || {
                "a `profile.sessions` form carries the re-authentication field `sessions.reauth` \
                 names and not the other kind (D254)"
                    .into()
            },
        )
    }

    /// D109 (`authIdentifierProblems`): an `auth.*` form names the account one way. `phone` is a
    /// phone field; `auth.login`, `auth.forgot` and a phone sign-up never carry both `email` and
    /// `phone`; a phone sign-up asks for no password; a number form carries no `one-time-code`
    /// input; a code page (`auth.otp`, or an `auth.reset` with a `one-time-code` input) has a
    /// `code` text input with `autocomplete: one-time-code` and no identifier.
    fn identifier_problem(&self) -> Option<String> {
        let preset = self.preset.filter(|_| self.is_auth_preset())?;
        // Only the fields that go on the wire count: a gated-out field is not sent.
        let sent = || self.fields.iter().filter(|field| field.is_visible());
        let named = |name: &'static str| sent().filter(move |field| field.name == name);
        let one_time = sent().any(|field| field.autocomplete.as_deref() == Some("one-time-code"));
        let password = sent().any(|field| {
            field.field_type == crate::field::FieldType::Text
                && field.input_type == Some(crate::InputType::Password)
        });
        let email = named("email").next().is_some();
        let phone = named("phone").next().is_some();
        if named("phone").any(|field| field.field_type != crate::field::FieldType::Phone) {
            return Some(format!(
                "`{preset}` input `phone` is not a phone field (D109)"
            ));
        }
        let number_form = matches!(
            preset,
            FormPreset::Login | FormPreset::Forgot | FormPreset::Register
        );
        let identifier_form = matches!(preset, FormPreset::Login | FormPreset::Forgot)
            || (preset == FormPreset::Register && !password);
        if identifier_form && email && phone {
            return Some(format!(
                "`{preset}` names the account by both email and phone (D109)"
            ));
        }
        if preset == FormPreset::Register && phone && !email && password {
            return Some(
                "a phone sign-up asks for no password; the code page sets it (D109)".into(),
            );
        }
        if number_form && one_time {
            return Some(format!(
                "`{preset}` carries a one-time-code input; codes are entered on the code page \
                 (D109)"
            ));
        }
        if preset == FormPreset::Confirm {
            return self.confirm_problem();
        }
        if preset == FormPreset::Browser {
            return self.browser_problem();
        }
        let code_page = preset == FormPreset::Otp || (preset == FormPreset::Reset && one_time);
        if code_page {
            if !named("code").any(|field| {
                field.field_type == crate::field::FieldType::Text
                    && field.autocomplete.as_deref() == Some("one-time-code")
            }) {
                return Some(format!(
                    "`{preset}` has no `code` input with autocomplete one-time-code (D109)"
                ));
            }
            if email || phone {
                return Some(format!(
                    "the `{preset}` code page carries the account identifier (D109)"
                ));
            }
        }
        None
    }

    /// D253: `auth.confirm` posts to [`crate::auth::CONFIRM_PASSWORD`] and has exactly one
    /// password input, `password`, required, with `autocomplete: current-password`, no
    /// confirmation, not readonly or hidden; and no identifier or one-time code at any depth.
    fn confirm_problem(&self) -> Option<String> {
        fn every(fields: &[crate::Field]) -> Vec<&crate::Field> {
            fields
                .iter()
                .flat_map(|field| {
                    std::iter::once(field).chain(every(field.fields.as_deref().unwrap_or_default()))
                })
                .collect()
        }
        let fields: Vec<&crate::Field> = every(&self.fields)
            .into_iter()
            .filter(|field| field.is_visible())
            .collect();
        let passwords: Vec<&&crate::Field> = fields
            .iter()
            .filter(|field| {
                field.field_type == crate::field::FieldType::Text
                    && field.input_type == Some(crate::InputType::Password)
            })
            .collect();
        let shown = |field: &crate::Field| {
            field.name == "password"
                && field.autocomplete.as_deref() == Some("current-password")
                && field.confirmation != Some(true)
                && field.required == Some(true)
                && field.readonly != Some(true)
                && field.visible != Some(false)
        };
        if passwords.len() != 1 || !shown(passwords[0]) {
            return Some(
                "`auth.confirm` has exactly one password input, named password, required, with \
                 autocomplete current-password, no confirmation, not readonly or hidden (D253)"
                    .into(),
            );
        }
        let identifier = fields.iter().any(|field| {
            field.field_type == crate::field::FieldType::Phone
                || (field.field_type == crate::field::FieldType::Text
                    && field.input_type == Some(crate::InputType::Email))
                || matches!(
                    field.autocomplete.as_deref(),
                    Some("username" | "email" | "tel" | "one-time-code")
                )
                || field.name == "email"
                || field.name == "phone"
        });
        if identifier {
            return Some(
                "`auth.confirm` carries no account identifier and no one-time code; the actor \
                 is signed in (D253)"
                    .into(),
            );
        }
        if self.endpoint != crate::auth::CONFIRM_PASSWORD {
            return Some("`auth.confirm` posts to /_xk/auth/confirm-password (D253)".into());
        }
        None
    }

    /// D256: `auth.browser` posts to [`crate::auth::NEW_BROWSER`] and carries `code` (text,
    /// required, shown, `one-time-code`, a `maxLength` of at least 16) and at most the checkbox
    /// `remember_device`; nothing that names the account.
    fn browser_problem(&self) -> Option<String> {
        let sent = || self.fields.iter().filter(|field| field.is_visible());
        let shown = |field: &crate::Field| {
            field.field_type == crate::field::FieldType::Text
                && matches!(field.input_type, None | Some(crate::InputType::Text))
                && field.autocomplete.as_deref() == Some("one-time-code")
                && field.required == Some(true)
                && field.readonly != Some(true)
                && field.visible != Some(false)
                && field.max_length.is_none_or(|length| length >= 16)
        };
        let codes: Vec<_> = sent().filter(|field| field.name == "code").collect();
        if codes.len() != 1 || !shown(codes[0]) {
            return Some(
                "`auth.browser` has exactly one `code` input, required and shown, a text input \
                 with autocomplete one-time-code and a maxLength, if any, of at least 16 (D256)"
                    .into(),
            );
        }
        let trust = sent()
            .filter(|field| {
                field.name == crate::auth::REMEMBER_DEVICE
                    && field.field_type == crate::field::FieldType::Boolean
            })
            .count();
        if trust > 1 || sent().count() != 1 + trust {
            return Some(
                "`auth.browser` carries only `code` and the checkbox `remember_device` (D256)"
                    .into(),
            );
        }
        (self.endpoint != crate::auth::NEW_BROWSER)
            .then(|| "`auth.browser` posts to /_xk/auth/browser (D256)".into())
    }

    fn is_two_factor_preset(&self) -> bool {
        matches!(
            self.preset,
            Some(
                FormPreset::Twofactor
                    | FormPreset::ProfileTwoFactor
                    | FormPreset::ProfileSocial
                    | FormPreset::AuthConsent
                    | FormPreset::ProfileMcp
                    | FormPreset::ProfileSessions
            )
        )
    }

    /// D73: every `fillFrom` source names a field of this form whose value is key-like (an
    /// option, boolean, number, date or time), never masked or `sensitive`; with `invisible`,
    /// also never `visible: false` (a form read back; a form being sent drops such entries
    /// instead, since `visible` is the per-request displayIf result). The fill goes into the
    /// load query, and so into access logs.
    fn child_ref_problem(&self, invisible: bool) -> Option<String> {
        use crate::FieldType;

        let key_like = |field: &Field| {
            field.masked != Some(true)
                && field.sensitive != Some(true)
                && !(invisible && field.visible == Some(false))
                && match field.field_type {
                    FieldType::Text => field.input_type == Some(crate::InputType::Number),
                    FieldType::Select
                    | FieldType::AsyncSelect
                    | FieldType::Radio
                    | FieldType::Checkbox
                    | FieldType::Boolean
                    | FieldType::Datetime
                    | FieldType::Time => true,
                    _ => false,
                }
        };
        for field in &self.fields {
            for (which, form_ref) in field.child_refs() {
                for (child, source) in form_ref.fill_from.iter().flatten() {
                    let at = format!("field `{}` {which}.fillFrom.{child}", field.name);
                    match self.fields.iter().find(|field| &field.name == source) {
                        None => {
                            return Some(format!("{at}: `{source}` is not a field of this form"));
                        }
                        Some(source_field) if !key_like(source_field) => {
                            return Some(format!(
                                "{at}: `{source}` may not be sent as fill (D73: only key-like \
                                 fields that are not masked, sensitive or invisible)"
                            ));
                        }
                        Some(_) => {}
                    }
                }
            }
        }
        None
    }

    /// XIT-154, checked when the form is serialized (not when one is read):
    ///
    /// - a sent value under a name that looks like a secret ([`crate::looks_secret`]) is
    ///   refused unless its field is masked or marked `.not_secret()`; the hidden `token` input
    ///   of an `auth.*` preset (the reset token the user brought in the link) passes;
    /// - a sent field never depends on a password input, a masked or sensitive field, or a field
    ///   whose name looks like a secret: the client would send that value to `/resolve` and in
    ///   options URLs.
    fn secret_problem(&self, hidden: &HiddenFields) -> Option<String> {
        let field = |name: &str| self.fields.iter().find(|field| field.name == name);
        for (name, value) in &self.values {
            if !hidden.sends(name) || crate::secret::is_empty(value) {
                continue;
            }
            let owner = field(name);
            let cleared = owner.is_some_and(|field| field.masked == Some(true) || field.not_secret);
            if cleared {
                continue;
            }
            let reset_token = self.is_auth_preset()
                && name == "token"
                && owner.is_some_and(|field| field.input_type == Some(crate::InputType::Hidden));
            if crate::looks_secret(name) && !reset_token {
                return Some(format!(
                    "form `{}`: {}",
                    self.id,
                    crate::secret::refused("value", name)
                ));
            }
            let nested = match owner {
                // D69: an upload value is checked whole by its own rule (kept `{id}` or an
                // upload `{token}`, which is not a credential, item 5).
                Some(field)
                    if matches!(
                        field.field_type,
                        crate::FieldType::File | crate::FieldType::MediaGallery
                    ) =>
                {
                    None
                }
                Some(field) if field.is_nested() => crate::secret::nested_secret_of(field, value),
                _ => crate::secret::nested_secret(value),
            };
            if let Some(path) = nested {
                return Some(format!(
                    "form `{}`: {}",
                    self.id,
                    crate::secret::refused("value", &format!("{name}.{path}"))
                ));
            }
        }
        // D74: a secret is never a `fillFrom` source, masked or not.
        for field in &self.fields {
            for (which, form_ref) in field.child_refs() {
                let secret = form_ref.fill_from.iter().flatten().find(|(_, source)| {
                    crate::looks_secret(source)
                        && !self
                            .fields
                            .iter()
                            .any(|field| &&field.name == source && field.not_secret)
                });
                if let Some((child, source)) = secret {
                    return Some(format!(
                        "form `{}`: field `{}` {which}.fillFrom.{child}: {}",
                        self.id,
                        field.name,
                        crate::secret::refused("`fillFrom` source", source)
                    ));
                }
            }
        }
        crate::secret::secret_dependency(
            &self.fields,
            |name| hidden.sends(name),
            |name| self.is_one_time_input(name),
        )
        .map(|problem| format!("form `{}`: {problem}", self.id))
    }

    /// Names of the password inputs: every `text` field with `inputType: password`, and the
    /// `<name>_confirmation` input of one with `confirmation: true`. Their `values` are never
    /// sent (D20).
    pub fn password_inputs(&self) -> impl Iterator<Item = String> + '_ {
        self.fields
            .iter()
            .filter(|field| {
                field.field_type == crate::FieldType::Text
                    && field.input_type == Some(crate::InputType::Password)
            })
            .flat_map(|field| {
                let confirmation = (field.confirmation == Some(true))
                    .then(|| format!("{}_confirmation", field.name));
                std::iter::once(field.name.clone()).chain(confirmation)
            })
    }

    /// Clear the values of every password input ([`password_inputs`](Self::password_inputs))
    /// and of every one-time input ([`is_one_time_input`](Self::is_one_time_input): D76 on a
    /// two-factor preset, D109 on every other `auth.*` and `profile.*` form), for a form built
    /// from submitted input. Serializing a form with
    /// such a value fails.
    #[must_use]
    pub fn without_password_values(mut self) -> Self {
        let mut names: Vec<String> = self.password_inputs().collect();
        names.extend(
            self.values
                .keys()
                .filter(|name| self.is_one_time_input(name))
                .cloned(),
        );
        for name in names {
            self.values.remove(&name);
        }
        self
    }

    /// Whether `name` is a one-time input: on a two-factor preset form (`auth.twofactor`,
    /// `profile.twofactor`) `code`, `recovery_code` or a `one-time-code` input (D76); on every
    /// other `auth.*` and `profile.*` form a `one-time-code` input, and `code` on `auth.otp` and `auth.browser`
    /// (D109). Such inputs never carry a value.
    #[must_use]
    pub fn is_one_time_input(&self, name: &str) -> bool {
        let Some(preset) = self.preset else {
            return false;
        };
        let fixed: &[&str] = if self.is_two_factor_preset() {
            &["code", "recovery_code"]
        } else if matches!(preset, FormPreset::Otp | FormPreset::Browser) {
            &["code"]
        } else {
            &[]
        };
        fixed.contains(&name)
            || self.fields.iter().any(|field| {
                field.name == name && field.autocomplete.as_deref() == Some("one-time-code")
            })
    }

    /// The two-factor state of a `profile.twofactor` form.
    #[must_use]
    pub fn two_factor(mut self, state: crate::auth::TwoFactorState) -> Self {
        self.two_factor = Some(state);
        self
    }

    /// External sign-in buttons of an `auth.login` form (D215), in order. Send them only to
    /// renderers on a spec release with D215.
    #[must_use]
    pub fn providers(
        mut self,
        providers: impl IntoIterator<Item = crate::auth::AuthProvider>,
    ) -> Self {
        self.providers = Some(providers.into_iter().collect());
        self
    }

    /// Whether the form has a `profile.*` preset.
    #[must_use]
    pub fn is_profile_preset(&self) -> bool {
        self.preset
            .is_some_and(|preset| preset.as_str().starts_with("profile."))
    }

    /// Whether the form has an `auth.*` preset.
    #[must_use]
    pub fn is_auth_preset(&self) -> bool {
        self.preset
            .is_some_and(|preset| preset.as_str().starts_with("auth."))
    }
}

impl<'de> Deserialize<'de> for Form {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let form = Form::deserialize(deserializer)?;
        let problem = form.problem().or_else(|| {
            form.child_ref_problem(true)
                .map(|problem| format!("form `{}`: {problem}", form.id))
        });
        match problem {
            Some(problem) => Err(serde::de::Error::custom(problem)),
            None => Ok(form),
        }
    }
}

/// Debug with password and one-time values redacted.
impl std::fmt::Debug for Form {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut passwords: Vec<String> = self.password_inputs().collect();
        passwords.extend(
            self.values
                .keys()
                .filter(|name| self.is_one_time_input(name))
                .cloned(),
        );
        let values: serde_json::Map<String, serde_json::Value> = self
            .values
            .iter()
            .map(|(name, value)| {
                let shown = if passwords.contains(name) {
                    serde_json::Value::from("[redacted]")
                } else {
                    value.clone()
                };
                (name.clone(), shown)
            })
            .collect();
        f.debug_struct("Form")
            .field("v", &self.v)
            .field("kind", &self.kind)
            .field("preset", &self.preset)
            .field("id", &self.id)
            .field("mode", &self.mode)
            .field("title", &self.title)
            .field("description", &self.description)
            .field("endpoint", &self.endpoint)
            .field("model", &self.model)
            .field("modal", &self.modal)
            .field("page", &self.page)
            .field("values", &values)
            .field("fields", &self.fields)
            .field("rules_client", &self.rules_client)
            .field("submit", &self.submit)
            .field("can", &self.can)
            .field("locked", &self.locked)
            .field("links", &self.links)
            .field("two_factor", &self.two_factor)
            .field("providers", &self.providers)
            .field("social", &self.social)
            .field("consent", &self.consent)
            .field("mcp", &self.mcp)
            .field("sessions", &self.sessions)
            .finish()
    }
}

impl Serialize for Form {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(problem) = self.problem() {
            return Err(serde::ser::Error::custom(problem));
        }
        // Values of fields that are not sent are not sent either (§6a.6), nor their client
        // rules, nor references to them from other fields (`dependsOn`, rule parameters).
        // D121, D122: groups and repeaters as this actor gets them (children the actor may not
        // see left out, a repeater readonly unless every child is editable); one left without
        // children is not sent, nor its value.
        let mut settled: Vec<Option<Field>> = Vec::with_capacity(self.fields.len());
        for field in &self.fields {
            if field.is_nested() {
                // The declared field is checked whole, so a broken one fails even when no
                // child is left for this actor.
                if let Some(problem) = field.problem() {
                    return Err(serde::ser::Error::custom(problem));
                }
                settled.push(crate::nested::settle(field).map_err(serde::ser::Error::custom)?);
            } else {
                settled.push(Some(field.clone()));
            }
        }
        let settled_field = |name: &str| {
            self.fields
                .iter()
                .zip(&settled)
                .find(|(field, _)| field.name == name)
                .map(|(_, settled)| settled.as_ref())
        };
        // A group or repeater left without children counts as not sent (§6a.6): nothing names
        // it.
        let hidden = HiddenFields::of_form(&self.fields);
        if let Some(problem) = self.secret_problem(&hidden) {
            return Err(serde::ser::Error::custom(problem));
        }
        // Allowlist: only values of fields this form sends. A value under a name no field has
        // (a model serialized whole into `values`) never reaches the client.
        let has_field = |name: &str| {
            self.fields.iter().any(|field| {
                field.name == name
                    || (field.confirmation == Some(true)
                        && name.strip_suffix("_confirmation") == Some(field.name.as_str()))
            })
        };
        let values = self
            .values
            .iter()
            .filter(|(name, _)| hidden.sends(name) && has_field(name))
            .filter_map(|(name, value)| match settled_field(name) {
                Some(None) => None,
                Some(Some(field)) if field.is_nested() => {
                    Some((name.clone(), crate::nested::sent_value(field, value)))
                }
                _ => Some((name.clone(), value.clone())),
            })
            .collect();
        if let Some(problem) = self
            .rules_client
            .iter()
            .flat_map(|rules| rules.values().flatten())
            .find_map(|rule| crate::client_rule_problem(rule))
        {
            return Err(serde::ser::Error::custom(problem));
        }
        let rules_client = self.rules_client.as_ref().map(|rules| {
            rules
                .iter()
                .filter(|(name, _)| hidden.sends(name))
                .map(|(name, rules)| {
                    let rules = rules
                        .iter()
                        .filter(|rule| crate::is_client_rule(rule) && hidden.sends_rule(rule));
                    (name.clone(), rules.cloned().collect::<Vec<String>>())
                })
                .filter(|(_, rules)| !rules.is_empty())
                .collect::<std::collections::BTreeMap<_, Vec<String>>>()
        });
        let mut fields: Vec<Field> = settled
            .iter()
            .flatten()
            .map(|field| hidden.strip(field))
            .collect();
        // D123: steps name only fields that are sent; a step left empty goes, and a wizard
        // left with fewer than two steps is sent as a plain form.
        let sent_names: Vec<&str> = fields
            .iter()
            .filter(|field| field.is_visible())
            .map(|field| field.name.as_str())
            .collect();
        let steps = self.steps.as_ref().and_then(|steps| {
            let kept: Vec<FormStep> = steps
                .iter()
                .map(|step| {
                    let mut step = step.clone();
                    step.fields
                        .retain(|name| sent_names.contains(&name.as_str()));
                    step
                })
                .filter(|step| !step.fields.is_empty())
                .collect();
            (kept.len() >= 2).then_some(kept)
        });
        // D73: a `fillFrom` source hidden by displayIf right now is not sent as fill.
        let invisible: Vec<String> = fields
            .iter()
            .filter(|field| field.visible == Some(false))
            .map(|field| field.name.clone())
            .collect();
        if !invisible.is_empty() {
            for field in &mut fields {
                crate::field::drop_fill_sources(field, |source| {
                    invisible.iter().any(|name| name == source)
                });
            }
        }
        FormWire {
            v: self.v,
            kind: self.kind,
            preset: self.preset,
            id: &self.id,
            mode: self.mode,
            title: self.title.as_ref(),
            description: self.description.as_ref(),
            endpoint: &self.endpoint,
            model: self.model.as_ref(),
            modal: self.modal.as_ref(),
            page: self.page.as_ref(),
            values,
            fields: &fields,
            rules_client: rules_client.as_ref(),
            submit: self.submit.as_ref(),
            can: self.can.as_ref(),
            locked: self.locked.as_ref(),
            i18n: self.i18n.as_ref(),
            links: self.links.as_ref(),
            two_factor: self.two_factor.as_ref(),
            providers: self.providers.as_ref(),
            social: self.social.as_ref(),
            consent: self.consent.as_ref(),
            mcp: self.mcp.as_ref(),
            sessions: self.sessions.as_ref(),
            steps,
        }
        .serialize(serializer)
    }
}

wire_enum! {
    /// `status` of a [`SaveResponse`].
    pub enum SaveStatus {
        /// A model was created.
        Created = "created",
        /// A model was updated.
        Updated = "updated",
        /// A form without a model was submitted.
        Submitted = "submitted",
    }
}

/// The saved model in a [`SaveResponse`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct SavedModel {
    /// Key.
    pub key: Key,
    /// Label.
    pub label: String,
    /// New optimistic-lock token (UTC instant).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
    /// New lock version (D67), when the model has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

impl SavedModel {
    /// The saved model `key` with `label`.
    pub fn new(key: impl Into<Key>, label: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            updated_at: None,
            version: None,
        }
    }

    /// The new optimistic-lock token, a UTC instant such as `2026-01-31T12:00:00Z`.
    #[must_use]
    pub fn updated_at(mut self, instant: impl Into<String>) -> Self {
        self.updated_at = Some(instant.into());
        self
    }

    /// The new lock version (D67): send it whenever the loaded model carried one, so the client
    /// can save again without a reload.
    #[must_use]
    pub fn version(mut self, version: impl Into<String>) -> Self {
        self.version = Some(version.into());
        self
    }
}

/// Longest `common.schema.json#/$defs/plainText`, in characters.
const MAX_PLAIN_TEXT: usize = 4000;

/// Whether `value` is a `common.schema.json#/$defs/instant`: `YYYY-MM-DDTHH:MM:SSZ` naming a
/// real UTC time (`format: date-time`, RFC 3339 as format validators check it): a day that
/// exists in its month (leap years included, years 1 to 9999), hours to 23, minutes to 59, and
/// a leap second `:60` only at `23:59`.
pub(crate) fn is_instant(value: &str) -> bool {
    let bytes = value.as_bytes();
    let shaped = bytes.len() == 20
        && bytes.iter().enumerate().all(|(at, byte)| match at {
            4 | 7 => *byte == b'-',
            10 => *byte == b'T',
            13 | 16 => *byte == b':',
            19 => *byte == b'Z',
            _ => byte.is_ascii_digit(),
        });
    if !shaped {
        return false;
    }
    let part = |from: usize| (bytes[from] - b'0') * 10 + (bytes[from + 1] - b'0');
    let year = u16::from(part(0)) * 100 + u16::from(part(2));
    let (hour, minute, second) = (part(11), part(14), part(17));
    crate::query::Date::new(year, part(5), part(8)).is_some()
        && hour <= 23
        && minute <= 59
        && (second <= 59 || (second == 60 && hour == 23 && minute == 59))
}

/// Answer of a successful save to a JSON client (`form.schema.json#/$defs/saveResponse`).
/// `redirect` is a same-origin [`LocalHref`](crate::LocalHref). Checked both ways
/// ([`SaveResponse::problem`]): `message` and the model `label` are plain text of at most 4000
/// characters, `updatedAt` is a UTC instant (`2026-01-31T12:00:00Z`).
///
/// ```
/// use xitekit_core::{SaveResponse, SaveStatus, SavedModel};
///
/// let saved = SaveResponse::new(SaveStatus::Updated)
///     .message("Saved.")
///     .model(SavedModel::new(12, "Item 12").updated_at("2026-01-31T12:00:00Z"))
///     .redirect("/admin/items/12");
/// assert_eq!(serde_json::to_value(&saved).unwrap()["model"]["updatedAt"], "2026-01-31T12:00:00Z");
/// let late = SaveResponse::new(SaveStatus::Updated)
///     .model(SavedModel::new(12, "Item 12").updated_at("2026-01-31 12:00"));
/// assert!(serde_json::to_value(&late).is_err());
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
// `remote = "Self"`: the derives become inherent functions wrapped by the checked impls below.
#[serde(remote = "Self", rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct SaveResponse {
    /// What happened.
    pub status: SaveStatus,
    /// Message for a toast.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// The saved model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<SavedModel>,
    /// Same-origin target to visit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub redirect: Option<crate::LocalHref>,
    /// D74: a secret this save created, shown once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret: Option<CreatedSecret>,
}

impl SaveResponse {
    /// An answer with `status`.
    #[must_use]
    pub fn new(status: SaveStatus) -> Self {
        Self {
            status,
            message: None,
            model: None,
            redirect: None,
            secret: None,
        }
    }

    /// D74: a secret this save created (an API key, a signing secret), shown to the user once.
    /// Send it only in the JSON answer of a modal or drawer save, through the adapter's
    /// `save_answer` (exactly `Cache-Control: no-store`, D135; never a bare `Json`), and never again:
    /// keep a hash (or the value encrypted at rest), never this answer.
    #[must_use]
    pub fn secret(mut self, secret: CreatedSecret) -> Self {
        self.secret = Some(secret);
        self
    }

    /// Toast message.
    #[must_use]
    pub fn message(mut self, message: impl Into<String>) -> Self {
        self.message = Some(message.into());
        self
    }

    /// The saved model.
    #[must_use]
    pub fn model(mut self, model: SavedModel) -> Self {
        self.model = Some(model);
        self
    }

    /// Visit `href` next.
    #[must_use]
    pub fn redirect(mut self, href: impl Into<crate::LocalHref>) -> Self {
        self.redirect = Some(href.into());
        self
    }

    /// Why this answer breaks `saveResponse`, if it does: a `message` or model `label` longer
    /// than 4000 characters, an `updatedAt` that is not a UTC instant, a `version` that is not
    /// a lock version, an invalid model key.
    /// (`redirect` is checked as a [`LocalHref`](crate::LocalHref) when serialized.)
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        if self
            .message
            .as_ref()
            .is_some_and(|message| message.chars().count() > MAX_PLAIN_TEXT)
        {
            return Some("save `message` is longer than 4000 characters".into());
        }
        if let Some(problem) = self.secret.as_ref().and_then(CreatedSecret::problem) {
            return Some(problem);
        }
        let model = self.model.as_ref()?;
        if let Some(problem) = model.key.problem() {
            return Some(problem);
        }
        if model.label.chars().count() > MAX_PLAIN_TEXT {
            return Some("saved model `label` is longer than 4000 characters".into());
        }
        match &model.updated_at {
            Some(instant) if !is_instant(instant) => Some(format!(
                "saved model `updatedAt` `{}` is not a UTC instant (YYYY-MM-DDTHH:MM:SSZ)",
                instant.escape_debug()
            )),
            _ => version_problem("saved model", model.version.as_ref()),
        }
    }
}

impl Serialize for SaveResponse {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(problem) = self.problem() {
            return Err(serde::ser::Error::custom(problem));
        }
        SaveResponse::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for SaveResponse {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let response = SaveResponse::deserialize(deserializer)?;
        match response.problem() {
            Some(problem) => Err(serde::de::Error::custom(problem)),
            None => Ok(response),
        }
    }
}

/// D74: `saveResponse.secret`, a secret the save created and shown once: a plain-text
/// `label` and a `value` of 1 to 4096 printable ASCII characters without spaces (checked both
/// ways). `Debug` leaves the value out, so it never reaches a log through a `{:?}`; the value is
/// only ever written by serializing the answer.
///
/// ```
/// use xitekit_core::{CreatedSecret, SaveResponse, SaveStatus, SavedModel};
///
/// let saved = SaveResponse::new(SaveStatus::Created)
///     .model(SavedModel::new(7, "CI key"))
///     .secret(CreatedSecret::new("API key", "xk_live_4f9a2c"));
/// assert_eq!(serde_json::to_value(&saved).unwrap()["secret"]["value"], "xk_live_4f9a2c");
/// assert!(!format!("{saved:?}").contains("xk_live"));
/// ```
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self", deny_unknown_fields)]
#[non_exhaustive]
pub struct CreatedSecret {
    /// What the secret is, as plain text ("API key").
    pub label: String,
    /// The secret itself.
    pub value: String,
}

impl CreatedSecret {
    /// The secret `value`, labelled `label`.
    pub fn new(label: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
        }
    }

    /// Why this breaks `saveResponse.secret`, if it does. The message never quotes the value.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        if self.label.chars().count() > MAX_PLAIN_TEXT {
            return Some("secret `label` is longer than 4000 characters".into());
        }
        let value_ok = (1..=4096).contains(&self.value.len())
            && self.value.bytes().all(|b| (0x21..=0x7e).contains(&b));
        (!value_ok).then(|| {
            "a created secret's `value` has 1 to 4096 printable ASCII characters without spaces"
                .into()
        })
    }
}

impl std::fmt::Debug for CreatedSecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CreatedSecret")
            .field("label", &self.label)
            .field("value", &"<redacted>")
            .finish()
    }
}

impl Serialize for CreatedSecret {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(problem) = self.problem() {
            return Err(serde::ser::Error::custom(problem));
        }
        CreatedSecret::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for CreatedSecret {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let secret = CreatedSecret::deserialize(deserializer)?;
        match secret.problem() {
            Some(problem) => Err(serde::de::Error::custom(problem)),
            None => Ok(secret),
        }
    }
}

/// The body of a save (`form.schema.json#/$defs/saveRequest`): `POST {endpoint}` creates,
/// `PUT {endpoint}/{key}` updates. Checked when read: `updatedAt` is a UTC instant and
/// `version` a lock version; `locked` is read with [`LockedState::read`], so a malformed handle
/// is refused like an unknown one. Resolve `locked` (the adapter's `check_locked_state`) before
/// validating `values` and before [`SaveRequest::conflicts`]. Behind the adapter's
/// `FormValues` the body is flattened: read the lock with the adapter's `save_lock`.
///
/// ```
/// use xitekit_core::{FormModel, SaveRequest};
///
/// let save: SaveRequest = serde_json::from_value(serde_json::json!({
///     "values": {"name": "Widget"},
///     "version": "7",
/// }))
/// .unwrap();
/// assert!(!save.conflicts(&FormModel::new(12).version("7")));
/// assert!(save.conflicts(&FormModel::new(12).version("8")));
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self", rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct SaveRequest {
    /// Submitted values by field name.
    #[serde(serialize_with = "checked")]
    pub values: serde_json::Map<String, serde_json::Value>,
    /// The `updatedAt` of the loaded model, returned unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
    /// The locked state handle of the form, returned unchanged. Read with
    /// [`LockedState::read`]: a malformed one does not fail the body, it fails to resolve.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::common::read_locked"
    )]
    pub locked: Option<LockedState>,
    /// The `version` of the loaded model, returned unchanged (D67).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

impl SaveRequest {
    /// A save of `values`, without a lock.
    #[must_use]
    pub fn new(values: serde_json::Map<String, serde_json::Value>) -> Self {
        Self {
            values,
            updated_at: None,
            locked: None,
            version: None,
        }
    }

    /// Whether this update must be refused with `409` against `stored`, the record as it is now
    /// (D67, Q22). With a stored `version`, `version` is the lock: a different or missing one
    /// conflicts, whatever `updatedAt` says. Otherwise a stored `updatedAt` is the lock: a
    /// different or missing one conflicts, because a client returns the `updatedAt` of the
    /// loaded model unchanged. A record with neither has no lock.
    ///
    /// Compare after the session, ability, scope and locked state checks, and in the same
    /// transaction as the write, so a save in between cannot slip through.
    #[must_use]
    pub fn conflicts(&self, stored: &FormModel) -> bool {
        match (&stored.version, &stored.updated_at) {
            (Some(version), _) => self.version.as_ref() != Some(version),
            (None, Some(instant)) => self.updated_at.as_ref() != Some(instant),
            (None, None) => false,
        }
    }

    /// The values the save's rules see: the sent value of each field the save writes (the
    /// stored one when it is not sent) and the `stored` value of every other field, as
    /// [`ValidateRequest::values_for_rules`](crate::ValidateRequest::values_for_rules). Run
    /// the rules of every field with [`Field::is_written`](crate::Field::is_written) over
    /// them, not only of the fields the body sends: a required field left out is still
    /// required.
    #[must_use]
    pub fn values_for_rules(
        &self,
        form: &Form,
        stored: &serde_json::Map<String, serde_json::Value>,
    ) -> serde_json::Map<String, serde_json::Value> {
        crate::validate::values_as_saved(&self.values, form, stored)
    }

    /// The values this save writes to the record of `form` (built and authorized for the
    /// actor and the record): the sent value of each field the save writes, a field sent to the
    /// actor that is visible and neither readonly, disabled nor masked, merged with `stored`
    /// for a translatable or nested field as
    /// [`ValidateRequest::values_for_rules`](crate::ValidateRequest::values_for_rules) merges
    /// it. Unknown names, hidden (`visible: false`), readonly and masked fields and fields the
    /// actor is not sent are left out, as `saveRequest` says the server ignores them, and so
    /// are fields the body does not send. A password input comes back as sent, blank too:
    /// drop a blank one before writing, and never store a `_confirmation` input (it is not
    /// returned).
    ///
    /// ```
    /// use serde_json::json;
    /// use xitekit_core::{Field, Form, Mask, SaveRequest};
    ///
    /// let form = Form::new("items.edit", "/_xk/form/items.edit")
    ///     .field(Field::text("name"))
    ///     .field(Field::text("status").readonly_unless(false))
    ///     .field(Field::phone("phone").masked(Mask::phone(4)));
    /// let save = SaveRequest::new(
    ///     json!({"name": "New", "status": "published", "phone": {"number": "+12025550177"},
    ///         "team_id": 20})
    ///     .as_object()
    ///     .unwrap()
    ///     .clone(),
    /// );
    /// let written = save.values_to_write(&form, &serde_json::Map::new());
    /// assert_eq!(serde_json::Value::Object(written), json!({"name": "New"}));
    /// ```
    #[must_use]
    pub fn values_to_write(
        &self,
        form: &Form,
        stored: &serde_json::Map<String, serde_json::Value>,
    ) -> serde_json::Map<String, serde_json::Value> {
        crate::validate::values_as_saved(&self.values, form, stored)
            .into_iter()
            .filter(|(name, _)| {
                self.values.contains_key(name)
                    && form
                        .fields
                        .iter()
                        .any(|field| field.name == *name && crate::validate::writes(field))
            })
            .collect()
    }

    /// Why this body breaks `saveRequest`, if it does.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        match &self.updated_at {
            Some(instant) if !is_instant(instant) => Some(format!(
                "save `updatedAt` `{}` is not a UTC instant (YYYY-MM-DDTHH:MM:SSZ)",
                instant.escape_debug()
            )),
            _ => version_problem("save", self.version.as_ref()),
        }
    }
}

impl Serialize for SaveRequest {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(problem) = self.problem() {
            return Err(serde::ser::Error::custom(problem));
        }
        SaveRequest::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for SaveRequest {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let request = SaveRequest::deserialize(deserializer)?;
        match request.problem() {
            Some(problem) => Err(serde::de::Error::custom(problem)),
            None => Ok(request),
        }
    }
}

/// The body of a save's `409` (`form.schema.json#/$defs/conflictResponse`): the lock did not
/// match the stored record. It carries the current lock (`version` when the model has one,
/// else `updatedAt`), never the current values, and a client reloads the form instead of
/// retrying with it. Checked when serialized: `message` is plain text of at most 4000
/// characters, `updatedAt` a UTC instant, `version` a lock version.
///
/// ```
/// use xitekit_core::ConflictResponse;
///
/// let conflict = ConflictResponse::new().message("Someone else saved this item.").version("8");
/// assert_eq!(
///     serde_json::to_value(&conflict).unwrap(),
///     serde_json::json!({"conflict": true, "message": "Someone else saved this item.", "version": "8"})
/// );
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ConflictResponse {
    /// Message for the user.
    pub message: Option<String>,
    /// The stored `updatedAt`.
    pub updated_at: Option<String>,
    /// The stored `version` (D67).
    pub version: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ConflictWire {
    conflict: ConflictTrue,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    updated_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    version: Option<String>,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(try_from = "bool", into = "bool")]
struct ConflictTrue;

impl TryFrom<bool> for ConflictTrue {
    type Error = &'static str;

    fn try_from(value: bool) -> Result<Self, Self::Error> {
        if value {
            Ok(Self)
        } else {
            Err("`conflict` is always true")
        }
    }
}

impl From<ConflictTrue> for bool {
    fn from(_: ConflictTrue) -> Self {
        true
    }
}

impl ConflictResponse {
    /// A conflict without a message or lock.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Message for the user.
    #[must_use]
    pub fn message(mut self, message: impl Into<String>) -> Self {
        self.message = Some(message.into());
        self
    }

    /// The stored `updatedAt`.
    #[must_use]
    pub fn updated_at(mut self, instant: impl Into<String>) -> Self {
        self.updated_at = Some(instant.into());
        self
    }

    /// The stored `version` (D67).
    #[must_use]
    pub fn version(mut self, version: impl Into<String>) -> Self {
        self.version = Some(version.into());
        self
    }

    /// Why this body breaks `conflictResponse`, if it does.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        if self
            .message
            .as_ref()
            .is_some_and(|message| message.chars().count() > MAX_PLAIN_TEXT)
        {
            return Some("conflict `message` is longer than 4000 characters".into());
        }
        match &self.updated_at {
            Some(instant) if !is_instant(instant) => Some(format!(
                "conflict `updatedAt` `{}` is not a UTC instant (YYYY-MM-DDTHH:MM:SSZ)",
                instant.escape_debug()
            )),
            _ => version_problem("conflict", self.version.as_ref()),
        }
    }
}

impl Serialize for ConflictResponse {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(problem) = self.problem() {
            return Err(serde::ser::Error::custom(problem));
        }
        ConflictWire {
            conflict: ConflictTrue,
            message: self.message.clone(),
            updated_at: self.updated_at.clone(),
            version: self.version.clone(),
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for ConflictResponse {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = ConflictWire::deserialize(deserializer)?;
        let response = Self {
            message: wire.message,
            updated_at: wire.updated_at,
            version: wire.version,
        };
        match response.problem() {
            Some(problem) => Err(serde::de::Error::custom(problem)),
            None => Ok(response),
        }
    }
}

/// D241: the endpoint of an `auth.consent` form (`^/_xk/auth/[a-z0-9-]+(/[a-z0-9-]+)*$`).
fn is_auth_endpoint(endpoint: &str) -> bool {
    endpoint
        .strip_prefix("/_xk/auth/")
        .is_some_and(path_segments_ok)
}

fn path_segments_ok(rest: &str) -> bool {
    rest.split('/').all(|segment| {
        !segment.is_empty()
            && segment
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    })
}

/// D76: the endpoint of a `profile.twofactor` form
/// (`^/_xk/profile/[a-z0-9-]+(/[a-z0-9-]+)*$`).
fn is_profile_endpoint(endpoint: &str) -> bool {
    endpoint
        .strip_prefix("/_xk/profile/")
        .is_some_and(path_segments_ok)
}
