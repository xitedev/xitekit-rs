//! Forms (`form.schema.json`, `auth.schema.json`).

use serde::{Deserialize, Serialize, Serializer};

use crate::access::{Permissions, visible};
use crate::common::{
    Back, Breadcrumb, Can, Key, LockedState, ModalOptions, SchemaVersion, is_endpoint,
};
use crate::field::Field;
use crate::number::checked;
use crate::serde_util::{present, wire_enum};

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
        /// Two-factor challenge (builder deferred).
        Twofactor = "auth.twofactor",
        /// Edit profile.
        ProfileEdit = "profile.edit",
        /// Change password.
        ProfilePassword = "profile.password",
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

/// The edited model `{key, label?, updatedAt?}`. Preset forms have none.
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
}

/// Page options of a `mode: page` form.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct FormPage {
    /// Where to go after saving.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub redirect_after_save: Option<crate::Href>,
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
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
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
        }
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

    /// Add a field. Its initial value is the field's empty value (`""`, `false`, `[]` or
    /// `null`) unless [`value`](Self::value) sets one.
    #[must_use]
    pub fn field(mut self, field: Field) -> Self {
        if !self.values.contains_key(&field.name) {
            self.values.insert(field.name.clone(), field.empty_value());
        }
        self.fields.push(field);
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
    pub fn value(mut self, name: impl Into<String>, value: impl Into<serde_json::Value>) -> Self {
        self.values.insert(name.into(), value.into());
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
}

impl Form {
    /// The form rules JSON Schema states across keys that the types check themselves: `links`
    /// only on `auth.*` presets and never empty, and a plain endpoint path.
    fn problem(&self) -> Option<String> {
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
        None
    }

    /// Whether the form has an `auth.*` preset.
    #[must_use]
    pub fn is_auth_preset(&self) -> bool {
        self.preset
            .is_some_and(|preset| preset.as_str().starts_with("auth."))
    }
}

impl Serialize for Form {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(problem) = self.problem() {
            return Err(serde::ser::Error::custom(problem));
        }
        // Values of fields that are not sent are not sent either (§6a.6).
        let hidden: Vec<&str> = self
            .fields
            .iter()
            .filter(|field| !field.is_visible())
            .map(|field| field.name.as_str())
            .collect();
        let values = self
            .values
            .iter()
            .filter(|(name, _)| {
                !hidden.contains(&name.as_str()) && !is_confirmation_of(name, &hidden)
            })
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect();
        let rules_client = self.rules_client.as_ref();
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
            fields: &self.fields,
            rules_client,
            submit: self.submit.as_ref(),
            can: self.can.as_ref(),
            locked: self.locked.as_ref(),
            i18n: self.i18n.as_ref(),
            links: self.links.as_ref(),
        }
        .serialize(serializer)
    }
}

fn is_confirmation_of(name: &str, hidden: &[&str]) -> bool {
    name.strip_suffix("_confirmation")
        .is_some_and(|base| hidden.contains(&base))
}
