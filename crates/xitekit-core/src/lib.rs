//! Serde types and fluent builders for the [xitekit](https://github.com/xitedev/xitekit-spec)
//! JSON contract, pinned to spec `0.7.0-alpha.3` at commit `7f79f0b` on the spec's `main`
//! (see `spec.lock`).
//!
//! The crate has no web-framework dependency. It covers what a backend needs first:
//!
//! - forms and fields ([`Form`], [`Field`]) and the auth / profile presets ([`auth`]);
//! - tables ([`Table`], [`Column`], [`Command`]) and table data ([`TableData`]);
//! - shared props `xk` ([`SharedProps`]), layout ([`Layout`]) and menu ([`Menu`]);
//! - error bodies for 403 / 404 ([`ErrorBody`]) and 422 ([`ValidationError`]);
//! - money ([`Money`]: a `rust_decimal::Decimal` amount at the currency's ISO 4217 minor unit,
//!   on the wire as a decimal string);
//! - links ([`Href`]: the spec's href rule, checked when serialized);
//! - dashboards ([`Dashboard`]: stat and table widgets);
//! - the page props of the `Xitekit` Inertia component ([`Page`]: `schema`, `data`, `xk`,
//!   `errors`).
//!
//! JSON keys are camelCase; optional fields are omitted when unset. Types whose schema has
//! `additionalProperties: false` (or `unevaluatedProperties: false`) reject unknown keys.
//! JSON numbers are safe integers only; fractions travel as canonical decimal strings, one
//! encoding per figure (spec D19, [`number`]). Values that break a spec rule the types can check
//! (an unsafe link, a hidden column's cell, an `auth.*` page outside the `auth` layout, ...) fail
//! serialization instead of reaching the client.
//!
//! # Permissions
//!
//! Menu entries, commands, columns, fields and dashboard widgets can be gated with
//! `.visible_if(bool)` or `.can("permission.code")`. Gated entries are removed before
//! serialization, never sent with a hidden flag (spec §6a.2). `.can(..)` needs a call to
//! `authorize(&permissions)` on the container first; serializing an unresolved `.can(..)` fails
//! instead of leaking the entry. See [`Permissions`].
//!
//! ```
//! use xitekit_core::{auth, Field, Form};
//!
//! let login = auth::login();
//! let json = serde_json::to_value(&login).unwrap();
//! assert_eq!(json["preset"], "auth.login");
//!
//! let contact = Form::new("public.contact", "/_xk/form/public.contact")
//!     .title("Contact")
//!     .field(Field::email("email").label("Email").required())
//!     .field(Field::textarea("message").label("Message"));
//! assert_eq!(serde_json::to_value(&contact).unwrap()["kind"], "form");
//! ```

mod access;
pub mod auth;
mod breadcrumbs;
mod changes;
mod chart;
mod column;
mod column_ref;
mod command;
mod common;
mod dashboard;
mod describe;
mod detail;
mod detail_block;
mod envelope;
mod error;
mod error_page;
mod export;
mod field;
mod filter;
mod flow;
mod form;
mod generate;
mod head;
mod include;
pub mod lang;
mod layout;
mod list_progress;
mod load;
mod mcp;
mod menu;
mod money;
mod nested;
mod notifications;
pub mod number;
mod options;
mod page;
mod palette;
mod query;
mod reorder;
mod resolve;
mod reveal;
mod rules;
mod run;
mod scope;
mod search;
mod secret;
mod selection;
mod serde_util;
mod sessions;
mod shared;
mod social;
mod table;
mod table_data;
mod translatable;
mod two_factor;
mod upload;
mod validate;
mod views;
pub mod widget_query;

pub use access::{Permissions, UnresolvedPermission};
pub use breadcrumbs::{
    BreadcrumbError, Breadcrumbs, MAX_BREADCRUMB_CALLS, MAX_BREADCRUMB_DEPTH, MAX_BREADCRUMB_TITLE,
    MAX_BREADCRUMBS, RouteParams, Trail,
};
pub use changes::{
    ChangeEvent, ChangeItem, ChangesBlock, MAX_CHANGE_ITEMS, MAX_CHANGE_TEXT, canonical_json,
    change_log_name, change_log_secret, change_log_text,
};
pub use chart::{
    ChartData, ChartHeight, ChartKind, ChartPoint, ChartSeries, ChartSource, ChartValue,
    ChartWidget, ChartWidgetResponse, FormatStyle, InvalidChart, MAX_CHART_LABELS,
    MAX_CHART_POINTS, MAX_CHART_SERIES, MAX_PART_LABELS, MAX_REFRESH, MAX_WATERFALL_LABELS,
    MIN_REFRESH, TimeAxis, TimePoint, ValueFormat, WaterfallStep, XType, XUnit, YScale,
};
pub use column::{
    BadgeVariant, Column, ColumnCount, ColumnType, Decoration, DecorationPosition, LinkAppearance,
    MediaDisplay, TextFormat, TextFormatOptions,
};
pub use column_ref::ColumnRef;
pub use command::{
    ButtonCall, ButtonRefusal, Command, CommandKind, CommandRequest, CommandResponse, CommandScope,
    GlobalCommandRequest, landing,
};
pub use common::MAX_PLAIN_TEXT;
pub use common::{
    Back, Badge, Breadcrumb, Can, ClientAction, Confirm, ConfirmDialog, FormRef, FormRefMode, Href,
    InvalidHref, InvalidLocalHref, InvalidNavHref, Key, LocalHref, LockedState, Mask, MaskKind,
    Media, ModalMode, ModalOptions, ModalSide, ModalWidth, NavHref, NoConfirm, ParentHandle,
    SchemaVersion, SelectOption, Target, check_href, check_local_href, check_nav_href,
    computed_target, encode_local_href, encode_uri_component, is_attr_name, is_command_key,
    is_css_class, is_endpoint, is_identifier, is_name, is_parent_handle, is_path,
    is_sort_expression, path_segment, target_problem,
};
pub use dashboard::{
    DEFAULT_GRID_COLS, Dashboard, DashboardKind, DeltaUnit, Direction, Grid, InvalidDashboard,
    MAX_DASHBOARD_BUTTONS, StatContent, StatDelta, StatLink, StatSource, StatValue, StatValueType,
    StatWidget, StatWidgetResponse, TableFeatures, TableSource, TableWidgetResponse, Tone, Widget,
    WidgetKind, is_widget_url,
};
pub use describe::{Element, ElementFlag, ElementKind, describe};
pub use detail::{
    Detail, DetailItem, DetailKind, DetailModel, DetailSection, InvalidDetail, MAX_META_ITEMS,
};
pub use detail_block::{
    ActivityBlock, ActivityEntry, ActivityMore, ActivityPage, ComponentBlock, DetailBlock,
    FieldsBlock, MAX_ACTIVITY_ENTRIES, MAX_DETAIL_BLOCKS, MAX_MEDIA_ITEMS, MediaBlock,
    activity_cursor, is_activity_cursor,
};
pub use envelope::Envelope;
pub use error::{
    ErrorBody, ValidationError, forbidden, join_messages, not_found, validation_error,
};
pub use error_page::{
    ErrorProps, MAX_REFERENCE, MAX_RETRY_AFTER, generic_error_message, is_error_reference,
};
pub use export::{
    DEFAULT_EXPORT_MAX_ROWS, EXPORT_TOO_MANY_MESSAGE, ExportDelimiter, ExportFile, ExportFormat,
    ExportName, ExportValue, MAX_EXPORT_ROWS, TableExport, csv_field, is_plain_decimal,
    needs_formula_guard, xlsx_text,
};
pub use field::{
    BooleanVariant, Bound, DateMode, Field, FieldType, InputType, MAX_STRING_LIST_ITEM,
    MAX_STRING_LIST_ITEMS, MarkdownEditType, MarkdownPreview,
};
pub use filter::{
    Filter, FilterEnum, FilterShape, FilterState, FilterStrategy, FilterType, OptionsSource,
};
pub use flow::{
    FlowBlock, FlowDirection, FlowDrawer, FlowEdge, FlowLane, FlowNode, FlowState, FlowValue,
    MAX_FLOW_DRAWER_ROWS, MAX_FLOW_EDGES, MAX_FLOW_LANES, MAX_FLOW_NODES,
};
pub use form::{
    ConflictResponse, CreatedSecret, Form, FormKind, FormMode, FormModel, FormPage, FormPreset,
    FormStep, MAX_FORM_STEPS, SaveRequest, SaveResponse, SaveStatus, SavedModel, Submit,
    SubmitMethod, is_lock_version,
};
pub use include::{Included, MAX_INCLUDED, MAX_INCLUDES, RelatedRow, TableInclude};
pub use layout::{
    Brand, Layout, LayoutKind, MAX_PAGE_TABS, PageChrome, PageTab, TopbarItem, is_brand_version,
};
pub use list_progress::{
    ListItem, ListSource, ListWidget, ListWidgetResponse, MAX_LIST_WIDGET_ITEMS, ProgressReading,
    ProgressSource, ProgressWidget, ProgressWidgetResponse,
};
pub use load::{FillValue, LoadRequest};
pub use menu::{
    MAX_USER_MENU_ENTRIES, Menu, MenuDivider, MenuEntry, MenuGroup, MenuItem, MenuMethod, UserMenu,
    UserMenuEntry, UserMenuItem,
};
pub use money::{
    Currency, ISO_4217_EDITION, InvalidMoney, MAX_PRECISION, Money, MoneyErrorKind,
    NON_GEOGRAPHIC_CALLING_CODES, Phone, is_non_geographic,
};
pub use nested::{MAX_NESTED_DEPTH, MAX_NESTED_FIELDS, MAX_REPEATER_ROWS};
pub use notifications::{
    MAX_MENU_BADGES, NOTIFICATIONS_CHANGED_EVENT, Notification, NotificationsChanged,
    NotificationsPage, notifications_page,
};
pub use options::{
    DEFAULT_OPTIONS_LIMIT, MAX_CURSOR, MAX_OPTIONS_LIMIT, MAX_OPTIONS_SEARCH, MAX_OPTIONS_VALUES,
    OptionsRequest, OptionsResponse,
};
pub use page::{
    InvalidPage, Page, PageErrors, PageSchema, PartialProps, XITEKIT_COMPONENT,
    XITEKIT_ERROR_COMPONENT,
};
pub use palette::{
    DEFAULT_PALETTE_MIN_LENGTH, MAX_PALETTE_CURSOR, MAX_PALETTE_MODULES, MAX_PALETTE_RESULTS,
    MAX_PALETTE_TERM, PaletteModule, PaletteRequest, PaletteResponse, PaletteResult,
    PaletteSettings, is_palette_cursor,
};
pub use query::{
    DEFAULT_PER_PAGE, Date, FilterInput, InvalidFilter, InvalidFilters, InvalidSort, MAX_IGNORED,
    MAX_LIST_ITEMS, MAX_QUERY_PAIRS, MAX_VALUE_CHARS, OrderKey, SortKey, SqlDialect, TableQuery,
    UnknownChoice, WidgetQueryError,
};
pub use reorder::{MAX_REORDER_KEYS, ReorderRequest};
pub use reveal::{AuditAction, AuditEntry, RevealRequest, RevealResponse, RevealValue};
pub use rules::{REVEALING_RULES, client_rule_problem, is_client_rule};
pub use run::{RUN_PROGRESS_EVENT, RunId, RunProgress, RunRequest, RunStarted};
pub use scope::{
    MAX_SELECTED, NoRecords, OptionsScope, Reached, Scope, Selected, options, reach, reach_each,
    selected,
};
pub use search::{
    SearchDriver, SearchMode, SearchNormalizer, SearchRelation, SearchSpec, SearchStrategy,
    fold_accents,
};
pub use secret::{Secret, looks_secret};
pub use selection::{MAX_SELECTION_KEYS, SelectedRows, SelectionRequest};
pub use shared::{
    DateStyle, DatetimeSettings, HourCycle, LocaleOption, NotificationSettings,
    SESSION_IDLE_SECONDS, SESSION_WARN_SECONDS, SessionSettings, SessionStatus, SharedProps,
    SharedUser, Toast, ToastType, i18n_problem, is_i18n_key, is_i18n_value, is_locale_tag,
    is_time_zone_name,
};
pub use table::RowNames;
pub use table::{
    InvalidTableData, Pagination, PaginationMode, Table, TableButtons, TableKind, TableSort,
};
pub use table_data::{
    Cell, CellFilter, CellItem, CellValue, FilterValue, IgnoreReason, IgnoredParam,
    MAX_ROW_CONFIRMS, Popover, Range, Row, RowConfirm, Scalar, SearchState, Selection, TableData,
    TableMeta,
};
pub use views::{
    DEFAULT_MAX_VIEWS, MAX_VIEW_KEY_CHARS, MAX_VIEW_NAME_CHARS, MAX_VIEW_PAIRS,
    MAX_VIEW_STATE_BYTES, MAX_VIEW_VALUE_CHARS, MAX_VIEWS, ReducedState, TableView, TableViewList,
    TableViews, VIEW_LIMIT_MESSAGE, VIEW_NAME_INVALID_MESSAGE, VIEW_NAME_TAKEN_MESSAGE,
    VIEW_STATE_INVALID_MESSAGE, ViewRefusal, ViewSaveMeta, ViewSaveRequest, ViewSaveResponse,
    ViewState, ViewUpdateRequest, clean_view_name, is_view_id, view_state_problem,
};

pub use generate::{GenerateRequest, GenerateResponse, MAX_GENERATED_VALUE, unique_value};
pub use head::{
    DEFAULT_TITLE_TEMPLATE, Head, MAX_HEAD_APP_NAME, MAX_HEAD_TITLE, Robots, ThemeColor,
    ThemeColors, TitleSources, application_name, dictionary_title, document_title, head_text,
    page_title, title_key,
};
pub use resolve::{ResolveDependent, ResolveRequest, ResolveResponse};
/// The decimal type behind money, figures, stat values and number filters.
///
/// Re-exported so an application names it through this crate (`xitekit_core::Decimal`) and
/// always gets the version the types were built with. The crate itself is re-exported too
/// (`xitekit_core::rust_decimal`) for its macros and traits; it is built with
/// `default-features = false, features = ["std"]`.
///
/// ```
/// use xitekit_core::{Decimal, FilterInput};
///
/// let min = Decimal::new(1250, 2);
/// let value = FilterInput::Number(min);
/// assert!(matches!(value, FilterInput::Number(n) if n.to_string() == "12.50"));
/// ```
pub use rust_decimal::{self, Decimal};
pub use translatable::{
    SentTranslations, TRANSLATION_CONTROL_MESSAGE, TRANSLATION_OPTION_MESSAGE,
    TRANSLATION_PAIRS_MESSAGE, TRANSLATION_TEXT_MESSAGE, TRANSLATIONS_VALUE_MESSAGE,
    is_empty_translation, sent_translations, translates, translations_value,
};
pub use upload::{
    FILE_ITEM_MESSAGE, FILE_REQUIRED_MESSAGE, FILE_VALUE_MESSAGE, FileItem, FileValue, KeptMedia,
    MAX_FILE_ITEMS, NewUpload, REPEATED_FILE_MESSAGE, SentFile, SentFiles, SentItem,
    TOO_MANY_FILES_MESSAGE, UploadResponse, UploadToken, is_upload_file_name, is_upload_mime,
    is_upload_token, sent_files, upload_file_name,
};
pub use validate::{ValidateRefusal, ValidateRequest, ValidateResponse};

/// Spec version these types implement (`spec.lock`).
pub const SPEC_VERSION: &str = "1.13.0";
