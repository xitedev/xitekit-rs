//! Table export to CSV and XLSX (D245).
//!
//! [`TableExport`] is the table's `export` key, sent only to an actor who holds the table's
//! export ability ([`TableExport::can`], never implied by `see`). The file holds exactly the
//! rows, columns and masks the actor's table would show: build it with [`ExportFile`] from the
//! authorized [`Table`] and the [`TableData`] its data call would answer (without paging).
//!
//! The codecs are pure functions:
//!
//! - [`csv_field`]: the formula guard of item 7 and RFC 4180 quoting of one field;
//! - [`ExportName`]: the cleaned file name and the `Content-Disposition` value of item 4;
//! - [`ExportFile::finish`]: the whole file, a UTF-8 CSV with BOM and CRLF, or an XLSX package
//!   that holds values only (string cells for text, never a formula, a defined name, an external
//!   link or a macro).
//!
//! ```
//! use xitekit_core::{Cell, Column, ExportFile, ExportFormat, Row, Table, TableData, TableExport, TableQuery};
//!
//! let table = Table::new("items")
//!     .column(Column::text("name").title("Name"))
//!     .export(TableExport::new([ExportFormat::Csv]).can("items.export"))
//!     .authorize(&["items.export"][..]);
//! let rows = vec![Row::new(1).cell("name", Cell::new("=1+1"))];
//! let data = TableData::new(rows, TableQuery::first_page(&table).meta(1));
//! let mut file = ExportFile::new(&table, ExportFormat::Csv).unwrap();
//! file.push(&data).unwrap();
//! assert_eq!(file.finish(), "\u{feff}Name\r\n'=1+1\r\n".as_bytes());
//! ```

use std::borrow::Cow;
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::access::{Gate, Gated as _, gate_builders};
use crate::column::{Column, ColumnType, TextFormat};
use crate::common::Mask;
use crate::table::{InvalidTableData, Table};
use crate::table_data::{Cell, CellValue, Scalar, TableData};

crate::serde_util::wire_enum! {
    /// An export file format (`table.schema.json#/$defs/export/properties/formats`).
    pub enum ExportFormat {
        /// RFC 4180 CSV, UTF-8 with BOM.
        Csv = "csv",
        /// Office Open XML workbook.
        Xlsx = "xlsx",
    }
}

impl ExportFormat {
    /// The file extension (the wire spelling).
    #[must_use]
    pub const fn extension(self) -> &'static str {
        self.as_str()
    }

    /// The `Content-Type` of the answer.
    #[must_use]
    pub const fn content_type(self) -> &'static str {
        match self {
            Self::Csv => "text/csv; charset=utf-8",
            Self::Xlsx => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        }
    }

    /// The format named `text` (`csv` or `xlsx`), else `None`.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "csv" => Some(Self::Csv),
            "xlsx" => Some(Self::Xlsx),
            _ => None,
        }
    }
}

crate::serde_util::wire_enum! {
    /// The CSV field separator.
    pub enum ExportDelimiter {
        /// `,` (the default).
        Comma = ",",
        /// `;`, for spreadsheets whose locale uses a decimal comma.
        Semicolon = ";",
    }
}

impl ExportDelimiter {
    /// The separator character.
    #[must_use]
    pub const fn char(self) -> char {
        match self {
            Self::Comma => ',',
            Self::Semicolon => ';',
        }
    }
}

/// Rows one export holds unless the table sets [`TableExport::max_rows`].
pub const DEFAULT_EXPORT_MAX_ROWS: u32 = 10_000;
/// The largest `maxRows` a table may declare.
pub const MAX_EXPORT_ROWS: u32 = 100_000;
/// The English text of `ui.table.export.too_many`; `{max}` stands for `maxRows`.
pub const EXPORT_TOO_MANY_MESSAGE: &str =
    "The export has more than {max} rows. Narrow it with filters or search.";

crate::serde_util::checked_with! {
    /// `export.formats`: one or two formats, no repeats.
    mod checked_formats: Vec<ExportFormat> = |formats| {
        (formats.is_empty() || formats.len() > 2 || (formats.len() == 2 && formats[0] == formats[1]))
            .then(|| "`export.formats` needs one or two different formats".to_owned())
    };
}

crate::serde_util::checked_with! {
    /// `export.maxRows`: 1 to 100000.
    mod checked_max_rows: Option<u32> = |max| {
        max.filter(|max| !(1..=MAX_EXPORT_ROWS).contains(max))
            .map(|max| format!("`export.maxRows` {max} is not 1 to {MAX_EXPORT_ROWS}"))
    };
}

crate::serde_util::checked_with! {
    /// `export.filename`: a plain file name base.
    mod checked_filename: Option<String> = |name| {
        name.as_deref().filter(|name| !is_export_filename(name))
            .map(|name| format!("`export.filename` `{}` is not a plain file name base", name.escape_debug()))
    };
}

/// A table's export (`table.schema.json#/$defs/export`, D245).
///
/// Gate it with the table's export ability, which the application grants on its own
/// (`TableExport::new(..).can("items.export")`); it is never implied by the table's `see`. An
/// actor without it gets no `export` key at all, and the export endpoint answers `403`.
/// An export with neither `.can(..)` nor [`TableExport::open_to_table_viewers`] fails to
/// serialize and builds no file, so a forgotten gate is never an open export.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct TableExport {
    /// The formats offered, in the order the renderer lists them (one or both, no repeats).
    #[serde(with = "checked_formats")]
    pub formats: Vec<ExportFormat>,
    /// Most rows one export holds (1 to 100000, default 10000).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "checked_max_rows"
    )]
    pub max_rows: Option<u32>,
    /// CSV separator (default `,`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delimiter: Option<ExportDelimiter>,
    /// Base of the file name (default: the table id).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "checked_filename"
    )]
    pub filename: Option<String>,
    #[serde(skip)]
    gate: Gate,
    /// Read tables carry what a server already decided, so they count as gated.
    #[serde(skip, default = "read_export_is_decided")]
    open: bool,
}

fn read_export_is_decided() -> bool {
    true
}

gate_builders!(TableExport);

impl TableExport {
    /// An export in `formats`.
    pub fn new(formats: impl IntoIterator<Item = ExportFormat>) -> Self {
        Self {
            formats: formats.into_iter().collect(),
            max_rows: None,
            delimiter: None,
            filename: None,
            gate: Gate::default(),
            open: false,
        }
    }

    /// Offer the export to every actor who sees the table, with no export ability of its own.
    /// D245 keeps the export off unless granted: use this only when the table's rows are
    /// meant to leave the application for everyone who may list them.
    #[must_use]
    pub fn open_to_table_viewers(mut self) -> Self {
        self.open = true;
        self
    }

    /// `Ok(true)` when the actor is sent the export; an error when a permission is unresolved
    /// or the export names no gate at all.
    pub(crate) fn sent(&self) -> Result<bool, String> {
        if !self.open && !self.gate.is_conditional() {
            return Err("`export` needs its own ability (`.can(..)`) or \
                 `.open_to_table_viewers()` (D245)"
                .to_owned());
        }
        self.gate
            .check()
            .map_err(|unresolved| unresolved.to_string())
    }

    /// Most rows one export holds (1 to 100000).
    #[must_use]
    pub fn max_rows(mut self, max_rows: u32) -> Self {
        self.max_rows = Some(max_rows);
        self
    }

    /// The CSV separator.
    #[must_use]
    pub fn delimiter(mut self, delimiter: ExportDelimiter) -> Self {
        self.delimiter = Some(delimiter);
        self
    }

    /// The base of the file name, plain text of 1 to 80 code points.
    #[must_use]
    pub fn filename(mut self, filename: impl Into<String>) -> Self {
        self.filename = Some(filename.into());
        self
    }

    /// The row limit in force.
    #[must_use]
    pub fn row_limit(&self) -> u32 {
        self.max_rows.unwrap_or(DEFAULT_EXPORT_MAX_ROWS)
    }

    /// The CSV separator in force.
    #[must_use]
    pub fn separator(&self) -> ExportDelimiter {
        self.delimiter.unwrap_or(ExportDelimiter::Comma)
    }

    /// Whether `format` is offered.
    #[must_use]
    pub fn offers(&self, format: ExportFormat) -> bool {
        self.formats.contains(&format)
    }

    /// The message of a refused export over the limit (`ui.table.export.too_many`).
    #[must_use]
    pub fn too_many_message(&self) -> String {
        let template = EXPORT_TOO_MANY_MESSAGE.replace("{max}", ":max");
        let max = self.row_limit();
        crate::lang::choice(max, &template, &template, &[("max", &max)])
    }

    pub(crate) fn authorize<P: crate::Permissions + ?Sized>(&mut self, permissions: &P) {
        self.gate.authorize(permissions);
    }

    pub(crate) fn problem(&self) -> Option<String> {
        if self.formats.is_empty() || self.formats.len() > 2 {
            return Some("`export.formats` needs one or two formats".to_owned());
        }
        if self.formats.len() == 2 && self.formats[0] == self.formats[1] {
            return Some("`export.formats` lists a format twice".to_owned());
        }
        if let Some(max) = self.max_rows
            && !(1..=MAX_EXPORT_ROWS).contains(&max)
        {
            return Some(format!(
                "`export.maxRows` {max} is not 1 to {MAX_EXPORT_ROWS}"
            ));
        }
        if let Some(name) = &self.filename
            && !is_export_filename(name)
        {
            return Some(format!(
                "`export.filename` `{}` is not a plain file name base",
                name.escape_debug()
            ));
        }
        None
    }
}

/// The `export.filename` rule: 1 to 80 code points, no control character, none of
/// `/ \ : * ? " < > |`, not starting with `.`.
fn is_export_filename(name: &str) -> bool {
    let count = name.chars().count();
    (1..=80).contains(&count)
        && !name.starts_with('.')
        && !name
            .chars()
            .any(|c| c.is_control() || "/\\:*?\"<>|".contains(c))
}

/// Format characters (General_Category Cf) as of Unicode 16: bidi controls, zero-width
/// characters, the BOM, tags.
fn is_format_char(c: char) -> bool {
    matches!(
        u32::from(c),
        0x00AD
            | 0x0600..=0x0605
            | 0x061C
            | 0x06DD
            | 0x070F
            | 0x0890..=0x0891
            | 0x08E2
            | 0x180E
            | 0x200B..=0x200F
            | 0x202A..=0x202E
            | 0x2060..=0x2064
            | 0x2066..=0x206F
            | 0xFEFF
            | 0xFFF9..=0xFFFB
            | 0x110BD
            | 0x110CD
            | 0x13430..=0x1343F
            | 0x1BCA0..=0x1BCA3
            | 0x1D173..=0x1D17A
            | 0xE0001
            | 0xE0020..=0xE007F
    )
}

/// The file name of an export (D245 item 4): `<base>-<date>.<format>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportName {
    name: String,
}

impl ExportName {
    /// The name for `base` (the table's `filename`, else its id) on `date` (`YYYY-MM-DD`, the
    /// UTC date of the request): every White_Space character becomes a space, `/ \ : * ? " < >
    /// |`, control and format characters go, runs of spaces become one, leading dots and spaces
    /// and trailing spaces go, the base is cut to 120 code points, and an empty base is
    /// `export`.
    #[must_use]
    pub fn new(base: &str, date: &str, format: ExportFormat) -> Self {
        let mut cleaned = String::new();
        for c in base.chars() {
            let c = if c.is_whitespace() { ' ' } else { c };
            if c.is_control() || is_format_char(c) || "/\\:*?\"<>|".contains(c) {
                continue;
            }
            if c == ' ' && cleaned.ends_with(' ') {
                continue;
            }
            cleaned.push(c);
        }
        let cleaned = cleaned.trim_start_matches(['.', ' ']);
        let cut: String = cleaned.chars().take(120).collect();
        let base = cut.trim_end_matches(' ');
        let base = if base.is_empty() { "export" } else { base };
        Self {
            name: format!("{base}-{date}.{}", format.extension()),
        }
    }

    /// The name itself.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.name
    }

    /// The quoted ASCII `filename`: every character outside printable ASCII becomes `_`.
    #[must_use]
    pub fn ascii(&self) -> String {
        self.name
            .chars()
            .map(|c| if (' '..='~').contains(&c) { c } else { '_' })
            .collect()
    }

    /// `filename*` per RFC 8187: the UTF-8 name, `attr-char` kept and every other byte
    /// `%XX`.
    #[must_use]
    pub fn encoded(&self) -> String {
        let mut out = String::new();
        for byte in self.name.bytes() {
            if byte.is_ascii_alphanumeric() || b"!#$&+-.^_`|~".contains(&byte) {
                out.push(char::from(byte));
            } else {
                let _ = write!(out, "%{byte:02X}");
            }
        }
        out
    }

    /// The `Content-Disposition` value: `attachment; filename="…"; filename*=UTF-8''…`.
    #[must_use]
    pub fn content_disposition(&self) -> String {
        format!(
            "attachment; filename=\"{}\"; filename*=UTF-8''{}",
            self.ascii(),
            self.encoded()
        )
    }
}

/// Whether `text` is a plain decimal: `^-?(0|[1-9][0-9]*)(\.[0-9]+)?$`.
#[must_use]
pub fn is_plain_decimal(text: &str) -> bool {
    let digits = text.strip_prefix('-').unwrap_or(text);
    let (whole, fraction) = match digits.split_once('.') {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (digits, None),
    };
    let whole_ok = whole == "0"
        || (!whole.is_empty()
            && !whole.starts_with('0')
            && whole.bytes().all(|b| b.is_ascii_digit()));
    whole_ok && fraction.is_none_or(|f| !f.is_empty() && f.bytes().all(|b| b.is_ascii_digit()))
}

/// Whether a CSV text cell needs the formula guard (D245 item 7): it starts with U+0009,
/// U+000D or U+000A, or its first character after leading White_Space is `=`, `+`, `-`, `@` or
/// a fullwidth form of one.
#[must_use]
pub fn needs_formula_guard(text: &str) -> bool {
    if text.starts_with(['\t', '\r', '\n']) {
        return true;
    }
    text.chars()
        .find(|c| !c.is_whitespace())
        .is_some_and(|c| matches!(c, '=' | '+' | '-' | '@' | '＝' | '＋' | '－' | '＠'))
}

/// One CSV field (D245 item 7): `number` says the cell is a number or money value, so a plain
/// decimal is written as it is; any other text that [`needs_formula_guard`] gets a `'` in front;
/// then a field holding the delimiter, `"`, CR or LF is quoted with its `"` doubled.
#[must_use]
pub fn csv_field(text: &str, number: bool, delimiter: ExportDelimiter) -> Cow<'_, str> {
    let guarded: Cow<'_, str> = if !(number && is_plain_decimal(text)) && needs_formula_guard(text)
    {
        Cow::Owned(format!("'{text}"))
    } else {
        Cow::Borrowed(text)
    };
    if guarded.contains([delimiter.char(), '"', '\r', '\n']) {
        Cow::Owned(format!("\"{}\"", guarded.replace('"', "\"\"")))
    } else {
        guarded
    }
}

/// One value of an exported cell.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ExportValue {
    /// An empty cell.
    Empty,
    /// Text (a string cell in XLSX, guarded in CSV).
    Text(String),
    /// A number as its decimal text (a number cell in XLSX when exact).
    Number(String),
    /// Money: the amount for XLSX, the formatted text for CSV.
    Money {
        /// The amount as a decimal string.
        amount: String,
        /// The text the actor sees.
        formatted: String,
    },
    /// A date `YYYY-MM-DD` (a date cell in XLSX).
    Date(String),
}

impl ExportValue {
    fn csv(&self, delimiter: ExportDelimiter) -> Cow<'_, str> {
        match self {
            Self::Empty => Cow::Borrowed(""),
            Self::Text(text) | Self::Date(text) => csv_field(text, false, delimiter),
            Self::Number(text) => csv_field(text, true, delimiter),
            Self::Money { formatted, .. } => csv_field(formatted, true, delimiter),
        }
    }
}

/// One exported column.
#[derive(Debug, Clone, PartialEq)]
struct ExportColumn {
    name: String,
    title: String,
    number: bool,
    date: bool,
    /// The mask every file carries: a masked column's, or a `sensitive` column's own.
    mask: Option<Mask>,
}

fn scalar_text(scalar: &Scalar) -> String {
    match scalar {
        Scalar::Bool(b) => b.to_string(),
        Scalar::Int(i) => i.get().to_string(),
        Scalar::String(s) => s.clone(),
    }
}

impl ExportColumn {
    fn value(&self, cell: Option<&Cell>) -> ExportValue {
        let Some(cell) = cell else {
            return ExportValue::Empty;
        };
        if let Some(mask) = &self.mask {
            // A masked cell already holds its mask; a `sensitive` cell sent in clear to an
            // actor who may unmask it is masked here from its raw value, never from a display
            // text that could hold the clear value.
            if cell.is_masked() {
                return match &cell.v {
                    Some(CellValue::Scalar(Scalar::String(text))) => {
                        ExportValue::Text(text.clone())
                    }
                    _ => ExportValue::Empty,
                };
            }
            let raw = serde_json::to_value(&cell.v).unwrap_or(serde_json::Value::Null);
            return mask
                .apply(&raw)
                .map_or(ExportValue::Empty, ExportValue::Text);
        }
        let v = cell.v.as_ref().unwrap_or(&CellValue::Null);
        if let CellValue::Money(money) = v {
            let formatted = cell
                .formatted
                .clone()
                .unwrap_or_else(|| money.amount_string());
            return ExportValue::Money {
                amount: money.amount_string(),
                formatted,
            };
        }
        if let CellValue::Scalar(Scalar::Int(int)) = v {
            return ExportValue::Number(int.get().to_string());
        }
        if self.number
            && let CellValue::Scalar(Scalar::String(text)) = v
        {
            return if is_plain_decimal(text) {
                ExportValue::Number(text.clone())
            } else {
                ExportValue::Text(text.clone())
            };
        }
        if self.date
            && let CellValue::Scalar(Scalar::String(text)) = v
            && crate::query::Date::parse(text).is_some()
        {
            return ExportValue::Date(text.clone());
        }
        if let Some(text) = cell.formatted.as_ref().or(cell.text.as_ref()) {
            return ExportValue::Text(text.clone());
        }
        match v {
            CellValue::Null => ExportValue::Empty,
            CellValue::Scalar(scalar) => ExportValue::Text(scalar_text(scalar)),
            CellValue::Money(_) => ExportValue::Empty,
            CellValue::Phone(phone) => ExportValue::Text(phone.number.clone()),
            CellValue::List(items) => {
                ExportValue::Text(items.iter().map(scalar_text).collect::<Vec<_>>().join(", "))
            }
        }
    }
}

/// Column types that hold no exportable value.
fn exported_type(column: &Column) -> bool {
    !matches!(
        column.column_type,
        ColumnType::Actions
            | ColumnType::Checkbox
            | ColumnType::DragHandle
            | ColumnType::Component
            | ColumnType::Media
    )
}

fn title_of(column: &Column) -> String {
    column.title.clone().unwrap_or_else(|| column.name.clone())
}

fn export_column(column: &Column, title: String) -> Result<ExportColumn, InvalidTableData> {
    let mask = if column.is_masked() {
        column.mask.clone()
    } else if column.sensitive {
        Some(column.sensitive_mask.clone().ok_or_else(|| {
            InvalidTableData(format!(
                "column `{}` is sensitive without a mask for export files \
                 (`Column::sensitive_mask`)",
                column.name
            ))
        })?)
    } else {
        None
    };
    if column.is_masked() && mask.is_none() {
        return Err(InvalidTableData(format!(
            "masked column `{}` has no mask",
            column.name
        )));
    }
    let format = column.format;
    Ok(ExportColumn {
        name: column.name.clone(),
        title,
        number: matches!(format, Some(TextFormat::Number | TextFormat::Money)),
        date: format == Some(TextFormat::Date),
        mask,
    })
}

impl Table {
    /// The columns an export of this authorized table holds (D245 item 5), in order: every
    /// visible column but `actions`, `checkbox`, `drag_handle`, `component` and `media`; a
    /// visible `stack` as each child it sends, titled `<stack title> · <child title>`.
    fn export_columns(&self) -> Result<Vec<ExportColumn>, InvalidTableData> {
        let mut columns = Vec::new();
        for column in &self.columns {
            if !column.gate().check()? || !exported_type(column) {
                continue;
            }
            match &column.columns {
                Some(children) => {
                    for child in children {
                        if !child.gate().check()? || !exported_type(child) {
                            continue;
                        }
                        let title = format!("{} · {}", title_of(column), title_of(child));
                        columns.push(export_column(child, title)?);
                    }
                }
                None => columns.push(export_column(column, title_of(column))?),
            }
        }
        Ok(columns)
    }
}

/// An export file being written (D245): the header row of titles, then the rows pushed.
///
/// [`push`](Self::push) takes the [`TableData`] the table's data call would answer for the same
/// query (every row, no paging), runs it through [`Table::visible_data`] and writes each cell
/// as item 5 says. Push the rows in chunks to keep only the file in memory, never the whole
/// result set.
#[derive(Debug)]
pub struct ExportFile {
    format: ExportFormat,
    delimiter: ExportDelimiter,
    table: Table,
    columns: Vec<ExportColumn>,
    csv: String,
    xlsx: Option<XlsxSheet>,
    rows: u64,
}

impl ExportFile {
    /// A file of `table` (as authorized for the actor) in `format`.
    ///
    /// # Errors
    ///
    /// When the actor is not sent the table's `export`, `format` is not offered, a `.can(..)`
    /// is unresolved, or a `sensitive` column has no mask for files
    /// ([`Column::sensitive_mask`]).
    pub fn new(table: &Table, format: ExportFormat) -> Result<Self, InvalidTableData> {
        let export = table
            .export
            .as_ref()
            .filter(|export| export.sent().unwrap_or(false))
            .ok_or_else(|| {
                InvalidTableData(format!("table `{}` sends no export to the actor", table.id))
            })?;
        if !export.offers(format) {
            return Err(InvalidTableData(format!(
                "table `{}` does not offer `{format}`",
                table.id
            )));
        }
        let columns = table.export_columns()?;
        let delimiter = export.separator();
        let mut file = Self {
            format,
            delimiter,
            table: table.clone(),
            csv: String::new(),
            xlsx: None,
            rows: 0,
            columns,
        };
        let titles: Vec<ExportValue> = file
            .columns
            .iter()
            .map(|column| ExportValue::Text(column.title.clone()))
            .collect();
        match format {
            ExportFormat::Csv => {
                file.csv.push('\u{feff}');
                file.write_csv(&titles);
            }
            ExportFormat::Xlsx => {
                let mut sheet = XlsxSheet::default();
                sheet.row(&titles);
                file.xlsx = Some(sheet);
            }
        }
        Ok(file)
    }

    fn write_csv(&mut self, values: &[ExportValue]) {
        for (index, value) in values.iter().enumerate() {
            if index > 0 {
                self.csv.push(self.delimiter.char());
            }
            self.csv.push_str(&value.csv(self.delimiter));
        }
        self.csv.push_str("\r\n");
    }

    /// Write the rows of `data`, in order.
    ///
    /// # Errors
    ///
    /// As [`Table::visible_data`]: data that would reveal a masked column.
    pub fn push(&mut self, data: &TableData) -> Result<(), InvalidTableData> {
        let visible = self.table.visible_data(data)?;
        for row in &visible.rows {
            let values: Vec<ExportValue> = self
                .columns
                .iter()
                .map(|column| column.value(row.cells.get(&column.name)))
                .collect();
            match &mut self.xlsx {
                Some(sheet) => sheet.row(&values),
                None => self.write_csv(&values),
            }
            self.rows += 1;
        }
        Ok(())
    }

    /// The data rows written so far (the header row not counted).
    #[must_use]
    pub fn rows(&self) -> u64 {
        self.rows
    }

    /// The format.
    #[must_use]
    pub fn format(&self) -> ExportFormat {
        self.format
    }

    /// The whole file.
    #[must_use]
    pub fn finish(self) -> Vec<u8> {
        match self.xlsx {
            Some(sheet) => sheet.finish(),
            None => self.csv.into_bytes(),
        }
    }
}

/// XML 1.0 text for an XLSX part (ECMA-376 escapes, D245 item 7): `& < > "` as entities, a
/// character XML forbids as `_xHHHH_`, and a literal `_xHHHH_` protected as `_x005F_xHHHH_`.
#[must_use]
pub fn xlsx_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let chars: Vec<char> = text.chars().collect();
    for (index, &c) in chars.iter().enumerate() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '_' if is_escape_at(&chars[index..]) => out.push_str("_x005F_"),
            '\t' | '\n' | '\r' => out.push(c),
            c if u32::from(c) < 0x20 || c == '\u{FFFE}' || c == '\u{FFFF}' => {
                let _ = write!(out, "_x{:04X}_", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out
}

/// Whether `chars` starts with `_x` four hex digits and `_`.
fn is_escape_at(chars: &[char]) -> bool {
    chars.len() >= 7
        && chars[1] == 'x'
        && chars[2..6].iter().all(char::is_ascii_hexdigit)
        && chars[6] == '_'
}

/// Days from 1899-12-30 to `date` (`YYYY-MM-DD`), Excel's serial for dates after 1900-02-28.
fn excel_serial(date: &str) -> Option<i64> {
    let date = crate::query::Date::parse(date)?;
    let (y, m, d) = (
        i64::from(date.year()),
        i64::from(date.month()),
        i64::from(date.day()),
    );
    // Days from the civil date (Howard Hinnant's algorithm).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    // 1899-12-30 is day -25569 from 1970-01-01.
    let serial = days + 25_569;
    (serial > 60).then_some(serial)
}

/// Whether `text` survives as an XLSX number: a plain decimal with at most 15 significant
/// digits (an IEEE double holds no more).
fn exact_number(text: &str) -> bool {
    is_plain_decimal(text)
        && text
            .bytes()
            .filter(u8::is_ascii_digit)
            .skip_while(|b| *b == b'0')
            .count()
            <= 15
}

fn column_letters(mut index: usize) -> String {
    let mut letters = Vec::new();
    loop {
        letters.push(b'A' + u8::try_from(index % 26).unwrap_or(0));
        if index < 26 {
            break;
        }
        index = index / 26 - 1;
    }
    letters.reverse();
    String::from_utf8(letters).unwrap_or_default()
}

/// The one worksheet of an XLSX export, written as rows arrive.
#[derive(Debug, Default)]
struct XlsxSheet {
    rows: String,
    count: usize,
}

impl XlsxSheet {
    fn row(&mut self, values: &[ExportValue]) {
        self.count += 1;
        let line = self.count;
        let _ = write!(self.rows, "<row r=\"{line}\">");
        for (index, value) in values.iter().enumerate() {
            let at = format!("{}{line}", column_letters(index));
            let string = |rows: &mut String, text: &str| {
                let _ = write!(
                    rows,
                    "<c r=\"{at}\" t=\"inlineStr\"><is><t xml:space=\"preserve\">{}</t></is></c>",
                    xlsx_text(text)
                );
            };
            match value {
                ExportValue::Empty => {}
                ExportValue::Text(text) => string(&mut self.rows, text),
                ExportValue::Number(text) | ExportValue::Money { amount: text, .. }
                    if exact_number(text) =>
                {
                    let _ = write!(self.rows, "<c r=\"{at}\"><v>{text}</v></c>");
                }
                ExportValue::Number(text) | ExportValue::Money { amount: text, .. } => {
                    string(&mut self.rows, text);
                }
                ExportValue::Date(text) => match excel_serial(text) {
                    Some(serial) => {
                        let _ = write!(self.rows, "<c r=\"{at}\" s=\"1\"><v>{serial}</v></c>");
                    }
                    None => string(&mut self.rows, text),
                },
            }
        }
        self.rows.push_str("</row>");
    }

    fn finish(self) -> Vec<u8> {
        const XML: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
        const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
        const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
        const PKG: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
        let content_types = format!(
            "{XML}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
             <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
             <Default Extension=\"xml\" ContentType=\"application/xml\"/>\
             <Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/>\
             <Override PartName=\"/xl/worksheets/sheet1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>\
             <Override PartName=\"/xl/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml\"/>\
             </Types>"
        );
        let root_rels = format!(
            "{XML}<Relationships xmlns=\"{PKG}\">\
             <Relationship Id=\"rId1\" Type=\"{REL}/officeDocument\" Target=\"xl/workbook.xml\"/>\
             </Relationships>"
        );
        let workbook = format!(
            "{XML}<workbook xmlns=\"{MAIN}\" xmlns:r=\"{REL}\">\
             <sheets><sheet name=\"Sheet1\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>"
        );
        let workbook_rels = format!(
            "{XML}<Relationships xmlns=\"{PKG}\">\
             <Relationship Id=\"rId1\" Type=\"{REL}/worksheet\" Target=\"worksheets/sheet1.xml\"/>\
             <Relationship Id=\"rId2\" Type=\"{REL}/styles\" Target=\"styles.xml\"/>\
             </Relationships>"
        );
        let styles = format!(
            "{XML}<styleSheet xmlns=\"{MAIN}\">\
             <numFmts count=\"1\"><numFmt numFmtId=\"164\" formatCode=\"yyyy-mm-dd\"/></numFmts>\
             <fonts count=\"1\"><font><sz val=\"11\"/><name val=\"Calibri\"/></font></fonts>\
             <fills count=\"2\"><fill><patternFill patternType=\"none\"/></fill>\
             <fill><patternFill patternType=\"gray125\"/></fill></fills>\
             <borders count=\"1\"><border><left/><right/><top/><bottom/><diagonal/></border></borders>\
             <cellStyleXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/></cellStyleXfs>\
             <cellXfs count=\"2\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\"/>\
             <xf numFmtId=\"164\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\" applyNumberFormat=\"1\"/></cellXfs>\
             </styleSheet>"
        );
        let sheet = format!(
            "{XML}<worksheet xmlns=\"{MAIN}\"><sheetData>{}</sheetData></worksheet>",
            self.rows
        );
        let mut zip = StoredZip::default();
        zip.file("[Content_Types].xml", content_types.as_bytes());
        zip.file("_rels/.rels", root_rels.as_bytes());
        zip.file("xl/workbook.xml", workbook.as_bytes());
        zip.file("xl/_rels/workbook.xml.rels", workbook_rels.as_bytes());
        zip.file("xl/styles.xml", styles.as_bytes());
        zip.file("xl/worksheets/sheet1.xml", sheet.as_bytes());
        zip.finish()
    }
}

/// CRC-32 (IEEE 802.3), as ZIP stores it.
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFF_u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// A ZIP archive of stored (uncompressed) entries.
#[derive(Debug, Default)]
struct StoredZip {
    out: Vec<u8>,
    central: Vec<u8>,
    entries: u16,
}

impl StoredZip {
    fn file(&mut self, name: &str, data: &[u8]) {
        let offset = u32::try_from(self.out.len()).unwrap_or(u32::MAX);
        let crc = crc32(data);
        let size = u32::try_from(data.len()).unwrap_or(u32::MAX);
        let name_len = u16::try_from(name.len()).unwrap_or(u16::MAX);
        // 1980-01-01 00:00, the earliest DOS time: the file carries no clock.
        let (time, date) = (0_u16, 0x21_u16);
        let local = |out: &mut Vec<u8>| {
            out.extend_from_slice(&0x0403_4b50_u32.to_le_bytes());
            out.extend_from_slice(&20_u16.to_le_bytes());
            out.extend_from_slice(&0x0800_u16.to_le_bytes()); // UTF-8 names
            out.extend_from_slice(&0_u16.to_le_bytes()); // stored
            out.extend_from_slice(&time.to_le_bytes());
            out.extend_from_slice(&date.to_le_bytes());
            out.extend_from_slice(&crc.to_le_bytes());
            out.extend_from_slice(&size.to_le_bytes());
            out.extend_from_slice(&size.to_le_bytes());
            out.extend_from_slice(&name_len.to_le_bytes());
            out.extend_from_slice(&0_u16.to_le_bytes());
            out.extend_from_slice(name.as_bytes());
        };
        local(&mut self.out);
        self.out.extend_from_slice(data);
        let c = &mut self.central;
        c.extend_from_slice(&0x0201_4b50_u32.to_le_bytes());
        c.extend_from_slice(&20_u16.to_le_bytes());
        c.extend_from_slice(&20_u16.to_le_bytes());
        c.extend_from_slice(&0x0800_u16.to_le_bytes());
        c.extend_from_slice(&0_u16.to_le_bytes());
        c.extend_from_slice(&time.to_le_bytes());
        c.extend_from_slice(&date.to_le_bytes());
        c.extend_from_slice(&crc.to_le_bytes());
        c.extend_from_slice(&size.to_le_bytes());
        c.extend_from_slice(&size.to_le_bytes());
        c.extend_from_slice(&name_len.to_le_bytes());
        c.extend_from_slice(&[0; 2]); // extra
        c.extend_from_slice(&[0; 2]); // comment
        c.extend_from_slice(&[0; 2]); // disk
        c.extend_from_slice(&[0; 2]); // internal attributes
        c.extend_from_slice(&[0; 4]); // external attributes
        c.extend_from_slice(&offset.to_le_bytes());
        c.extend_from_slice(name.as_bytes());
        self.entries += 1;
    }

    fn finish(mut self) -> Vec<u8> {
        let start = u32::try_from(self.out.len()).unwrap_or(u32::MAX);
        let size = u32::try_from(self.central.len()).unwrap_or(u32::MAX);
        self.out.append(&mut self.central);
        self.out.extend_from_slice(&0x0605_4b50_u32.to_le_bytes());
        self.out.extend_from_slice(&[0; 4]);
        self.out.extend_from_slice(&self.entries.to_le_bytes());
        self.out.extend_from_slice(&self.entries.to_le_bytes());
        self.out.extend_from_slice(&size.to_le_bytes());
        self.out.extend_from_slice(&start.to_le_bytes());
        self.out.extend_from_slice(&0_u16.to_le_bytes());
        self.out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc32_matches_the_check_value() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn excel_serial_of_known_dates() {
        assert_eq!(excel_serial("2026-12-04"), Some(46_360));
        assert_eq!(excel_serial("1900-03-01"), Some(61));
        assert_eq!(excel_serial("1900-01-01"), None);
    }

    #[test]
    fn column_letters_past_z() {
        assert_eq!(column_letters(0), "A");
        assert_eq!(column_letters(25), "Z");
        assert_eq!(column_letters(26), "AA");
        assert_eq!(column_letters(701), "ZZ");
        assert_eq!(column_letters(702), "AAA");
    }

    #[test]
    fn xlsx_text_escapes() {
        assert_eq!(xlsx_text("a\u{1}b"), "a_x0001_b");
        assert_eq!(xlsx_text("_x0041_"), "_x005F_x0041_");
        assert_eq!(xlsx_text("<&>"), "&lt;&amp;&gt;");
        assert_eq!(xlsx_text("_xZZ"), "_xZZ");
    }

    #[test]
    fn exact_numbers() {
        assert!(exact_number("123456789012345"));
        assert!(!exact_number("1234567890123456"));
        assert!(exact_number("0.000123"));
        assert!(!exact_number("1e5"));
    }
}
