//! D245: `GET {endpoint}/export?format=csv|xlsx`.
//!
//! The handler runs the checks of item 3 in order and only then writes a byte:
//!
//! 1. `X-Xitekit: 1` (`400` without it; [`RequireXitekitHeader`](crate::RequireXitekitHeader)
//!    under `/_xk/` answers it before the session);
//! 2. the session (`401`, the application's authentication);
//! 3. an unknown table, or one without `export` for anyone (`404`), and the table's own ability
//!    and scope as for its data call: the application's, before it builds the table;
//! 4. [`export_request`]: `404` without `export`, `403` without the export ability, `400` for a
//!    `format` the table does not offer, `429` over the actor's limit (10 a minute by default),
//!    then the query rules (`422` for an invalid filter value, never a file);
//! 5. [`ExportRequest::check_count`]: the rows in the same scope and query, `422` under
//!    `export` over `maxRows`;
//! 6. [`ExportRequest::answer`] with the [`ExportFile`] of the rows.
//!
//! ```no_run
//! use laravel::prelude::*;
//! use xitekit_core::{ExportFile, Table, TableData};
//!
//! async fn export(request: Request) -> laravel::Result<Response> {
//!     let table = Table::new("items"); // as authorized for the actor, after its own ability
//!     let export = xitekit_laravel_rust::export_request(&request, &table, "user:1").await?;
//!     let total = 0; // count the rows in scope under export.query (and the selection)
//!     export.check_count(&table, total)?;
//!     let mut file = export.file(&table)?;
//!     // every row in scope under export.query, ordered by export.query.order(&table, "id")
//!     file.push(&TableData::new(Vec::new(), export.query.meta(total)))
//!         .map_err(|error| laravel::Error::new(500, error))?;
//!     Ok(export.answer(file))
//! }
//! ```

use laravel::http::{HeaderValue, IntoResponse, Request, Response, StatusCode, header};
use laravel::rate_limit::{self, Limit};
use serde::Serialize;
use xitekit_core::{
    ExportFile, ExportFormat, ExportName, FilterValue, SearchState, Table, TableQuery,
};

use crate::XITEKIT_HEADER;

/// Exports one actor may start a minute unless the application passes another [`Limit`]
/// to [`export_request_limited`].
pub const EXPORT_LIMIT: Limit = Limit::per_minute(10);

/// An export call that passed the checks of [`export_request`].
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct ExportRequest {
    /// The file format asked.
    pub format: ExportFormat,
    /// The table query (`filter[...]`, `search`, `search[...]`, `strict`, `sort`), read as on
    /// the table's data call; `page` and `perPage` are ignored, so it starts at the first row.
    pub query: TableQuery,
    /// `selection=1`: only the rows of the actor's current server selection. Read each
    /// selected key again through the scope and the query: a key outside them gives no row.
    pub selection: bool,
    /// The file name.
    pub name: ExportName,
}

fn refused(status: u16, message: &str) -> laravel::Error {
    laravel::abort_with(status, message.to_owned()).with_header(header::CACHE_CONTROL, "no-store")
}

/// The query pairs of the request, decoded, without `format`, `selection`, `page` and
/// `perPage`.
/// `selection` is `None` when its value is anything but one `1`.
fn table_pairs(raw: &str) -> (Vec<(String, String)>, Option<String>, Option<bool>) {
    let mut pairs = Vec::new();
    let mut format = None;
    let mut selection = Some(false);
    for (name, value) in url::form_urlencoded::parse(raw.as_bytes()) {
        match name.as_ref() {
            "format" => format = Some(value.into_owned()),
            "selection" => {
                selection = (value == "1" && selection == Some(false)).then_some(true);
            }
            "page" | "perPage" => {}
            _ => pairs.push((name.into_owned(), value.into_owned())),
        }
    }
    (pairs, format, selection)
}

/// [`export_request_limited`] with [`EXPORT_LIMIT`].
///
/// # Errors
///
/// As [`export_request_limited`].
pub async fn export_request(
    request: &Request,
    table: &Table,
    actor: &str,
) -> laravel::Result<ExportRequest> {
    export_request_limited(request, table, actor, EXPORT_LIMIT).await
}

/// Reads `GET {endpoint}/export` for `table` as authorized for the actor (its own ability and
/// scope already checked by the application), in the order of D245 item 3. `actor` keys the
/// rate limit of D245 item 8, one bucket per actor across every table: pass the user's type,
/// id and tenant (`"admin:7:acme"`), so two kinds of users or tenants never share one.
///
/// # Errors
///
/// `400` without `X-Xitekit: 1`; `404` when the table declares no `export`; `403` when the
/// actor is not sent it (no export ability); `400` for a missing or unoffered `format`, or a
/// `selection` other than one `1`; `429`
/// with `Retry-After` over `limit` (counted only past the `403`); `422` (the Q7 keys, rendered
/// by [`table_query_errors`](crate::table_query_errors)) for an invalid filter value. Each
/// refusal is `Cache-Control: no-store`.
pub async fn export_request_limited(
    request: &Request,
    table: &Table,
    actor: &str,
    limit: Limit,
) -> laravel::Result<ExportRequest> {
    if request.header(XITEKIT_HEADER).map(str::trim) != Some("1") {
        return Err(refused(400, "Bad Request"));
    }
    let Some(declared) = table.export.as_ref() else {
        return Err(refused(404, xitekit_core::not_found().message.as_str()));
    };
    if table.sent_export().is_none() {
        return Err(refused(403, xitekit_core::forbidden().message.as_str()));
    }
    let (pairs, format, selection) = table_pairs(request.uri().query().unwrap_or_default());
    let Some(selection) = selection else {
        return Err(refused(400, "Bad Request"));
    };
    let Some(format) = format
        .as_deref()
        .and_then(ExportFormat::parse)
        .filter(|format| declared.offers(*format))
    else {
        return Err(refused(400, "Bad Request"));
    };
    let key = format!("xitekit-export:{actor}");
    // Rendered by `json_call_errors`: `429`, `Retry-After` and the error body.
    rate_limit::attempt(&key, limit)
        .await?
        .map_err(|throttled| {
            laravel::Error::from(throttled).with_header(header::CACHE_CONTROL, "no-store")
        })?;
    let query = TableQuery::from_pairs(table, pairs).map_err(|error| {
        laravel::Error::new(422, crate::InvalidTableQuery::from(error))
            .with_header(header::CACHE_CONTROL, "no-store")
    })?;
    let date = laravel::now().timestamp().strftime("%Y-%m-%d").to_string();
    let base = declared.filename.as_deref().unwrap_or(&table.id);
    Ok(ExportRequest {
        format,
        query,
        selection,
        name: ExportName::new(base, &date, format),
    })
}

impl ExportRequest {
    /// D245 item 6: `total` rows (counted in the same scope and query, and selection, before
    /// any byte) within the table's `maxRows`.
    ///
    /// # Errors
    ///
    /// `422` `validation-error.schema.json` with the message under `export`
    /// (`ui.table.export.too_many`, rendered by [`table_query_errors`](crate::table_query_errors))
    /// when there are more; `500` when the actor is not sent an
    /// export (call [`export_request`] first).
    pub fn check_count(&self, table: &Table, total: u64) -> laravel::Result<()> {
        let export = table
            .sent_export()
            .ok_or_else(|| laravel::Error::msg("the table sends no export to the actor"))?;
        if total <= u64::from(export.row_limit()) {
            return Ok(());
        }
        let body = xitekit_core::ValidationError::new().error("export", export.too_many_message());
        Err(laravel::Error::new(422, crate::InvalidTableQuery(body))
            .with_header(header::CACHE_CONTROL, "no-store"))
    }

    /// The file to write the rows into.
    ///
    /// # Errors
    ///
    /// `500` as [`ExportFile::new`]: no export for the actor, or a `sensitive` column without a
    /// mask for files.
    pub fn file(&self, table: &Table) -> laravel::Result<ExportFile> {
        ExportFile::new(table, self.format).map_err(|error| laravel::Error::new(500, error))
    }

    /// The `200` answer with the file: its `Content-Type`, `Content-Disposition: attachment`
    /// with the cleaned name, `Cache-Control: no-store` and `X-Content-Type-Options: nosniff`.
    pub fn answer(&self, file: ExportFile) -> Response {
        let mut response = (StatusCode::OK, file.finish()).into_response();
        let headers = response.headers_mut();
        headers.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static(self.format.content_type()),
        );
        if let Ok(value) = HeaderValue::from_str(&self.name.content_disposition()) {
            headers.insert(header::CONTENT_DISPOSITION, value);
        }
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        headers.insert(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        );
        response
    }

    /// D245 item 8: the audit entry of a served export of `rows` rows of `table` by `actor` in
    /// `tenant`: the applied filters, search and sort as `meta` reports them, with masked and
    /// secret values left out (the query never applies a masked or hidden key).
    #[must_use]
    pub fn audit(
        &self,
        table: &Table,
        actor: &str,
        tenant: Option<&str>,
        rows: u64,
    ) -> ExportAudit {
        let meta = self.query.meta(rows);
        ExportAudit {
            actor: actor.to_owned(),
            tenant: tenant.map(str::to_owned),
            table: table.id.clone(),
            format: self.format,
            rows,
            filters: meta.filters,
            search: meta.search,
            sort: meta.sort,
            selection: self.selection,
            at: laravel::now()
                .timestamp()
                .strftime("%Y-%m-%dT%H:%M:%SZ")
                .to_string(),
        }
    }
}

/// The audit record of one served export (D245 item 8), for the application's audit log.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[non_exhaustive]
pub struct ExportAudit {
    /// The actor's key.
    pub actor: String,
    /// The tenant the actor works in.
    pub tenant: Option<String>,
    /// The table id.
    pub table: String,
    /// The format.
    pub format: ExportFormat,
    /// Rows in the file.
    pub rows: u64,
    /// The applied filters.
    pub filters: std::collections::BTreeMap<String, FilterValue>,
    /// The applied search.
    pub search: SearchState,
    /// The applied sort.
    pub sort: String,
    /// Only the selected rows.
    pub selection: bool,
    /// When, a UTC instant.
    pub at: String,
}
