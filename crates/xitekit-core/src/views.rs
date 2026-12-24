//! Saved table views (D246).
//!
//! A view is a named bookmark of the table's query state that the server keeps for one actor,
//! in one tenant, of one table. It is not a grant: it is checked when saved
//! ([`Table::reduce_view_state`] keeps only the pairs valid for the actor and lists the dropped
//! ones), reduced again on every answer, and applied as an ordinary query, so every query rule
//! runs on it as on any address.
//!
//! The wire types are [`TableViews`] (the table's `views` key), [`TableView`],
//! [`TableViewList`], [`ViewSaveRequest`], [`ViewUpdateRequest`] and [`ViewSaveResponse`]; the
//! store and the endpoints are the adapter's.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::table::Table;
use crate::table_data::{IgnoreReason, IgnoredParam};

/// Views one actor keeps of a table unless it sets [`TableViews::max`].
pub const DEFAULT_MAX_VIEWS: u8 = 20;
/// The largest `max` a table may declare.
pub const MAX_VIEWS: u8 = 50;
/// Most pairs in a view's state.
pub const MAX_VIEW_PAIRS: usize = 100;
/// Most code points of a state key.
pub const MAX_VIEW_KEY_CHARS: usize = 200;
/// Most code points of a state value.
pub const MAX_VIEW_VALUE_CHARS: usize = 1000;
/// Most bytes of UTF-8 in all keys and values of a state together.
pub const MAX_VIEW_STATE_BYTES: usize = 4096;
/// Most code points of a view name, after the trim.
pub const MAX_VIEW_NAME_CHARS: usize = 60;

/// The English text of `ui.table.views.name_invalid`.
pub const VIEW_NAME_INVALID_MESSAGE: &str = "Enter a name of 1 to 60 characters.";
/// The English text of `ui.table.views.name_taken`.
pub const VIEW_NAME_TAKEN_MESSAGE: &str = "You already have a view with this name.";
/// The English text of `ui.table.views.limit`; `{max}` stands for `max`.
pub const VIEW_LIMIT_MESSAGE: &str = "You can keep at most {max} views of this table.";
/// The English text of `ui.table.views.state_invalid`.
pub const VIEW_STATE_INVALID_MESSAGE: &str = "This view holds too much or an invalid value.";

/// The query pairs of a view (`table.schema.json#/$defs/viewState`), each `[key, value]`.
pub type ViewState = Vec<(String, String)>;

/// Why `state` is not a view state (`#/$defs/viewState`): a key a view never holds, or the
/// limits of [`view_state_problem`].
fn stored_state_problem(state: &[(String, String)]) -> Option<String> {
    if let Some((key, _)) = state.iter().find(|(key, _)| !is_view_key(key)) {
        return Some(format!("a view never holds `{}`", key.escape_debug()));
    }
    view_state_problem(state).map(|problem| format!("view state: {problem}"))
}

crate::serde_util::checked_with! {
    /// `#/$defs/viewState`.
    mod checked_state: ViewState = |state| stored_state_problem(state);
}

crate::serde_util::checked_with! {
    /// An optional `#/$defs/viewState`.
    mod checked_default_state: Option<ViewState> = |state| {
        state.as_deref().and_then(stored_state_problem)
    };
}

crate::serde_util::checked_with! {
    /// `#/$defs/viewId`.
    mod checked_id: String = |id| (!is_view_id(id)).then(|| "a view id is 16 to 64 of A-Z a-z 0-9 _ -".to_owned());
}

crate::serde_util::checked_with! {
    /// `#/$defs/viewName`.
    mod checked_name: String = |name| {
        (clean_view_name(name).as_deref() != Some(name.as_str()))
            .then(|| "a view name is 1 to 60 trimmed code points without control characters".to_owned())
    };
}

crate::serde_util::checked_with! {
    /// `#/$defs/viewList/properties/items`: at most 50 views.
    mod checked_items: Vec<TableView> = |items| {
        (items.len() > usize::from(MAX_VIEWS)).then(|| "a view list holds at most 50 views".to_owned())
    };
}

crate::serde_util::checked_with! {
    /// `viewSaveResponse.meta.ignored`: at least one entry.
    mod checked_ignored: Vec<IgnoredParam> = |ignored| {
        ignored.is_empty().then(|| "`meta.ignored` needs at least one entry".to_owned())
    };
}

/// A table's saved views (`table.schema.json#/$defs/views`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct TableViews {
    /// Most views one actor keeps (1 to 50, default 20).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<u8>,
    /// The actor's default view, reduced to the pairs the actor may use now; absent when the
    /// actor has none or nothing of it remains.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "checked_default_state"
    )]
    pub default_state: Option<ViewState>,
}

impl TableViews {
    /// Saved views with the default limit.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Most views one actor keeps (1 to 50).
    #[must_use]
    pub fn max(mut self, max: u8) -> Self {
        self.max = Some(max);
        self
    }

    /// The actor's default view as stored: reduced here for `table` (as authorized for the
    /// actor), and left out when nothing remains.
    #[must_use]
    pub fn default_state(mut self, table: &Table, stored: &[(String, String)]) -> Self {
        let reduced = table.reduce_view_state(stored).kept;
        self.default_state = Some(reduced).filter(|state| !state.is_empty());
        self
    }

    /// The limit in force.
    #[must_use]
    pub fn limit(&self) -> u8 {
        self.max.unwrap_or(DEFAULT_MAX_VIEWS)
    }

    /// The message of a save over the limit (`ui.table.views.limit`).
    #[must_use]
    pub fn limit_message(&self) -> String {
        let template = VIEW_LIMIT_MESSAGE.replace("{max}", ":max");
        let max = self.limit();
        crate::lang::choice(max, &template, &template, &[("max", &max)])
    }

    pub(crate) fn problem(&self) -> Option<String> {
        if let Some(max) = self.max
            && !(1..=MAX_VIEWS).contains(&max)
        {
            return Some(format!("`views.max` {max} is not 1 to {MAX_VIEWS}"));
        }
        if let Some(state) = &self.default_state
            && stored_state_problem(state).is_some()
        {
            return Some("`views.defaultState` is not a valid view state".to_owned());
        }
        None
    }
}

/// Whether `id` has the shape of a view id (`^[A-Za-z0-9_-]{16,64}$`).
#[must_use]
pub fn is_view_id(id: &str) -> bool {
    (16..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// One saved view as the server answers it (`table.schema.json#/$defs/view`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct TableView {
    /// The opaque id the server issued.
    #[serde(with = "checked_id")]
    pub id: String,
    /// The name.
    #[serde(with = "checked_name")]
    pub name: String,
    /// The actor's default view of the table.
    pub default: bool,
    /// The state reduced to the pairs the actor may use now.
    #[serde(with = "checked_state")]
    pub state: ViewState,
}

impl TableView {
    /// A view as stored, with its state reduced for `table` (as authorized for the actor).
    #[must_use]
    pub fn reduced(
        table: &Table,
        id: impl Into<String>,
        name: impl Into<String>,
        default: bool,
        stored: &[(String, String)],
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            default,
            state: table.reduce_view_state(stored).kept,
        }
    }
}

/// `GET {endpoint}/views` (`table.schema.json#/$defs/viewList`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct TableViewList {
    /// The actor's own views, oldest first.
    #[serde(with = "checked_items")]
    pub items: Vec<TableView>,
}

impl TableViewList {
    /// The list of `items`.
    #[must_use]
    pub fn new(items: Vec<TableView>) -> Self {
        Self { items }
    }
}

/// The body of `POST {endpoint}/views` (`#/$defs/viewSaveRequest`), read leniently so a
/// refusal is a `422` under the key at fault ([`ViewSaveRequest::read`]).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ViewSaveRequest {
    /// The name, trimmed.
    pub name: String,
    /// The state as sent.
    pub state: ViewState,
    /// Make it the default view.
    pub default: Option<bool>,
}

/// The body of `PUT {endpoint}/views/{id}` (`#/$defs/viewUpdateRequest`): a key left out keeps
/// its value.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ViewUpdateRequest {
    /// The new name, trimmed.
    pub name: Option<String>,
    /// The new state as sent.
    pub state: Option<ViewState>,
    /// Set or clear the default mark.
    pub default: Option<bool>,
}

/// Why a view body is refused: the `422` messages by key (`name`, `state`), or a body that is
/// not an object at all (`400`).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ViewRefusal {
    /// The body is not a JSON object, or `default` is not a boolean: `400`.
    Malformed,
    /// `422` with the messages under `name` and `state`.
    Invalid(BTreeMap<String, String>),
}

impl ViewRefusal {
    /// The validation error of an [`Invalid`](Self::Invalid) refusal.
    #[must_use]
    pub fn validation_error(&self) -> Option<crate::ValidationError> {
        match self {
            Self::Malformed => None,
            Self::Invalid(messages) => Some(crate::ValidationError {
                message: None,
                errors: messages
                    .iter()
                    .map(|(key, message)| (key.clone(), vec![message.clone()]))
                    .collect(),
            }),
        }
    }
}

/// A view name after the trim of Unicode White_Space, when it is 1 to 60 code points without a
/// control character.
#[must_use]
pub fn clean_view_name(name: &str) -> Option<String> {
    let name = name.trim();
    let count = name.chars().count();
    ((1..=MAX_VIEW_NAME_CHARS).contains(&count) && !name.chars().any(char::is_control))
        .then(|| name.to_owned())
}

/// Why `state` breaks the size and character rules of D246 item 4, checked on every pair sent:
/// more than 100 pairs, a key over 200 or a value over 1000 code points, more than 4096 bytes,
/// or a control character in a key or in a value after the trim.
#[must_use]
pub fn view_state_problem(state: &[(String, String)]) -> Option<&'static str> {
    if state.len() > MAX_VIEW_PAIRS {
        return Some("too many pairs");
    }
    let mut bytes = 0;
    for (key, value) in state {
        if key.chars().count() > MAX_VIEW_KEY_CHARS || value.chars().count() > MAX_VIEW_VALUE_CHARS
        {
            return Some("a key or value is too long");
        }
        if key.chars().any(char::is_control) || value.trim().chars().any(char::is_control) {
            return Some("a control character");
        }
        bytes += key.len() + value.len();
    }
    (bytes > MAX_VIEW_STATE_BYTES).then_some("too many bytes")
}

fn read_state(value: &serde_json::Value) -> Option<ViewState> {
    value
        .as_array()?
        .iter()
        .map(|pair| match pair.as_array()?.as_slice() {
            [key, value] => Some((key.as_str()?.to_owned(), value.as_str()?.to_owned())),
            _ => None,
        })
        .collect()
}

/// The name, state and default mark a view body holds.
type BodyParts = (Option<String>, Option<ViewState>, Option<bool>);

fn read_body(body: &serde_json::Value, need_all: bool) -> Result<BodyParts, ViewRefusal> {
    let object = body.as_object().ok_or(ViewRefusal::Malformed)?;
    let default = match object.get("default") {
        None => None,
        Some(serde_json::Value::Bool(on)) => Some(*on),
        Some(_) => return Err(ViewRefusal::Malformed),
    };
    let mut messages = BTreeMap::new();
    let name = match object.get("name") {
        None if !need_all => None,
        Some(serde_json::Value::String(name)) => match clean_view_name(name) {
            Some(name) => Some(name),
            None => {
                messages.insert(
                    "name".to_owned(),
                    crate::lang::text(VIEW_NAME_INVALID_MESSAGE, &[]),
                );
                None
            }
        },
        _ => {
            messages.insert(
                "name".to_owned(),
                crate::lang::text(VIEW_NAME_INVALID_MESSAGE, &[]),
            );
            None
        }
    };
    let state = match object.get("state") {
        None if !need_all => None,
        Some(value) => {
            match read_state(value).filter(|state| view_state_problem(state).is_none()) {
                Some(state) => Some(state),
                None => {
                    messages.insert(
                        "state".to_owned(),
                        crate::lang::text(VIEW_STATE_INVALID_MESSAGE, &[]),
                    );
                    None
                }
            }
        }
        None => {
            messages.insert(
                "state".to_owned(),
                crate::lang::text(VIEW_STATE_INVALID_MESSAGE, &[]),
            );
            None
        }
    };
    if messages.is_empty() {
        Ok((name, state, default))
    } else {
        Err(ViewRefusal::Invalid(messages))
    }
}

impl ViewSaveRequest {
    /// Reads a save body: the name trimmed and checked, the state checked by
    /// [`view_state_problem`]. Other keys are not read.
    ///
    /// # Errors
    ///
    /// [`ViewRefusal`]: `Malformed` for a body that is not an object or a `default` that is not
    /// a boolean, else `Invalid` with the messages under `name` and `state`.
    pub fn read(body: &serde_json::Value) -> Result<Self, ViewRefusal> {
        let (name, state, default) = read_body(body, true)?;
        Ok(Self {
            name: name.unwrap_or_default(),
            state: state.unwrap_or_default(),
            default,
        })
    }
}

impl ViewUpdateRequest {
    /// Reads an update body as [`ViewSaveRequest::read`], every key optional.
    ///
    /// # Errors
    ///
    /// As [`ViewSaveRequest::read`]; an object without any of `name`, `state` and `default` is
    /// `Malformed`.
    pub fn read(body: &serde_json::Value) -> Result<Self, ViewRefusal> {
        let (name, state, default) = read_body(body, false)?;
        if name.is_none() && state.is_none() && default.is_none() {
            return Err(ViewRefusal::Malformed);
        }
        Ok(Self {
            name,
            state,
            default,
        })
    }
}

/// The answer of a successful save or update (`#/$defs/viewSaveResponse`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct ViewSaveResponse {
    /// The view as stored, reduced.
    pub view: TableView,
    /// The pairs the save dropped; absent when none was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<ViewSaveMeta>,
}

/// `meta` of a [`ViewSaveResponse`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct ViewSaveMeta {
    /// The dropped pairs, in the order sent.
    #[serde(with = "checked_ignored")]
    pub ignored: Vec<IgnoredParam>,
}

impl ViewSaveResponse {
    /// The answer for `view`, with `ignored` when not empty.
    #[must_use]
    pub fn new(view: TableView, ignored: Vec<IgnoredParam>) -> Self {
        Self {
            view,
            meta: (!ignored.is_empty()).then_some(ViewSaveMeta { ignored }),
        }
    }
}

/// The pairs of a state a table keeps for the actor, and the ones it drops.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ReducedState {
    /// The pairs kept, in order (a `sort` keeps only its valid keys).
    pub kept: ViewState,
    /// The pairs dropped, in order, with the reasons of a table query.
    pub ignored: Vec<IgnoredParam>,
}

/// Whether `key` is a key a view may hold: `filter[...]` (with an optional bracket suffix),
/// `search`, `search[...]`, `strict`, `sort` or `perPage`.
fn is_view_key(key: &str) -> bool {
    if matches!(key, "search" | "strict" | "sort" | "perPage") {
        return true;
    }
    let bracket = |rest: &str| -> Option<usize> {
        let inner = rest.strip_prefix('[')?;
        let end = inner.find(']')?;
        let name = &inner[..end];
        (!name.is_empty() && !name.contains('[')).then_some(end + 2)
    };
    if let Some(rest) = key.strip_prefix("search") {
        return bracket(rest) == Some(rest.len());
    }
    if let Some(rest) = key.strip_prefix("filter")
        && let Some(used) = bracket(rest)
    {
        let tail = &rest[used..];
        return tail.is_empty()
            || tail
                .strip_prefix('[')
                .and_then(|inner| inner.strip_suffix(']'))
                .is_some_and(|inner| !inner.contains(['[', ']']));
    }
    false
}

impl Table {
    /// D246 item 5: the pairs of `state` valid for the actor now, by the rules of the table's
    /// data call (call it on the table as authorized), and the dropped ones in the order sent:
    /// a hidden column's key is `unknown`, a masked one's `masked`, a visible column without
    /// that filter or sort `not_allowed`; `strict` without the toggle, `search` with search off
    /// and `perPage` without choices `disabled`; a `perPage` the table does not offer and `page`
    /// `not_allowed`; any other key `unknown`. A `sort` keeps its valid keys and drops the
    /// others one by one. Values are not changed: a stale value is the table's `422` when the
    /// view is applied.
    #[must_use]
    pub fn reduce_view_state(&self, state: &[(String, String)]) -> ReducedState {
        let mut reduced = ReducedState::default();
        for (key, value) in state {
            if key == "page" {
                reduced
                    .ignored
                    .push(IgnoredParam::new("page", IgnoreReason::NotAllowed).value(value.clone()));
                continue;
            }
            if !is_view_key(key) {
                reduced
                    .ignored
                    .push(IgnoredParam::new(key.clone(), IgnoreReason::Unknown));
                continue;
            }
            if key == "sort" {
                let kept = self.reduce_view_sort(value, &mut reduced.ignored);
                if !kept.is_empty() {
                    reduced.kept.push((key.clone(), kept.join(",")));
                }
                continue;
            }
            let query = self.view_query(key, value);
            if query.ignored.is_empty() {
                reduced.kept.push((key.clone(), value.clone()));
            } else {
                reduced.ignored.extend(query.ignored);
            }
        }
        // A key of a hidden column reads like one that does not exist (Q13), as in the meta
        // of the table's data call.
        let data = crate::TableData::new(
            Vec::new(),
            crate::TableMeta {
                ignored: reduced.ignored.clone(),
                ..crate::TableQuery::first_page(self).meta(0)
            },
        );
        reduced.ignored = match self.visible_data(&data) {
            Ok(visible) => visible.meta.ignored,
            Err(_) => reduced
                .ignored
                .iter()
                .map(|ignored| IgnoredParam::new(ignored.param.clone(), IgnoreReason::Unknown))
                .collect(),
        };
        reduced
    }

    fn view_query(&self, key: &str, value: &str) -> crate::TableQuery {
        match crate::TableQuery::from_pairs(self, [(key, value)]) {
            Ok(query) => query,
            Err(error) => *error.query,
        }
    }

    /// Each sort part is kept only when it is valid alone and beside the parts kept before it,
    /// so no part reaches the store unchecked, however many invalid parts come first.
    fn reduce_view_sort<'v>(
        &self,
        value: &'v str,
        ignored: &mut Vec<IgnoredParam>,
    ) -> Vec<&'v str> {
        let mut kept: Vec<&str> = Vec::new();
        for part in value.split(',').filter(|part| !part.is_empty()) {
            if kept.contains(&part) {
                continue;
            }
            let alone = self.view_query("sort", part);
            if !alone.ignored.is_empty() {
                ignored.extend(alone.ignored);
                continue;
            }
            let mut tried = kept.clone();
            tried.push(part);
            let together = self.view_query("sort", &tried.join(","));
            if together.ignored.is_empty() {
                kept = tried;
            } else {
                ignored.extend(together.ignored);
            }
        }
        kept
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn view_keys() {
        for key in [
            "filter[a]",
            "filter[a][]",
            "filter[a][from]",
            "search",
            "search[a.b]",
            "strict",
            "sort",
            "perPage",
        ] {
            assert!(is_view_key(key), "{key}");
        }
        for key in [
            "page",
            "filter",
            "filter[]",
            "filter[a][b][c]",
            "search[]",
            "selection",
            "include",
            "w.filter[a]",
        ] {
            assert!(!is_view_key(key), "{key}");
        }
    }

    #[test]
    fn names_and_ids() {
        assert_eq!(
            clean_view_name("  Drafts \u{a0}").as_deref(),
            Some("Drafts")
        );
        assert_eq!(clean_view_name("   "), None);
        assert_eq!(clean_view_name("a\u{7}b"), None);
        assert_eq!(clean_view_name(&"x".repeat(61)), None);
        assert!(is_view_id("abcdefghijklmnop"));
        assert!(!is_view_id("short"));
        assert!(!is_view_id("abcdefghijklmnop/"));
    }

    #[test]
    fn state_limits() {
        let pair = |k: &str, v: &str| (k.to_owned(), v.to_owned());
        assert!(view_state_problem(&[pair("sort", "name")]).is_none());
        assert!(view_state_problem(&[pair("sort", "na\u{0}me")]).is_some());
        assert!(view_state_problem(&[pair("filter[a]", " draft\n")]).is_none());
        assert!(view_state_problem(&vec![pair("sort", "name"); 101]).is_some());
        assert!(view_state_problem(&vec![pair("filter[a]", &"b".repeat(1000)); 5]).is_some());
    }
}
