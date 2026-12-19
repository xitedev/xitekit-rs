//! Search drivers (§8.14, D124).
//!
//! - **`sql`** (the default): [`sql_condition`] (feature `model-options`) is the condition of
//!   one cleaned `search=` term, applied in the same SELECT as the scope and the filters.
//! - **`engine`**: an external full-text engine (Meilisearch, Typesense, ... through
//!   `laravel::search`, feature `search-engine`, or any other) only proposes candidate keys.
//!   [`rank`] runs the two-phase query of D124: it asks the engine for the best candidates
//!   (the engine query filtered by the actor's scope), re-reads them through SQL with the full
//!   scope and the applied filters, pages the engine until `cap` rows passed that re-check, and
//!   returns them in rank order ([`RankedKeys`]). The rank itself is never sent.
//!
//! The engine never widens what the actor sees: a key the re-check does not return is dropped,
//! whatever the engine said. What the table may declare for an engine is checked by the core
//! (`Table` refuses an `engine` search over a column that is not declared, or is gated, masked,
//! revealable, marked `Column::sensitive` or derived from sensitive columns). A mask is per
//! actor, so mark every sensitive column `.sensitive()` for every actor, also one who may
//! unmask it: otherwise the table built for that actor passes the check.
//!
//! The re-check is the application's SQL and carries three duties:
//!
//! 1. **Scope and filters**: `WHERE key IN (…) AND <scope> AND <applied filters>`.
//! 2. **Relations** (`SearchSpec::relations`): a candidate may have matched through a related
//!    value, and the engine does not say which field matched, so every candidate's searched
//!    relation must be in the actor's reach: `(fk IS NULL OR EXISTS (related row AND related
//!    scope))` per searched relation (D90). A row whose related record the actor cannot see is
//!    dropped even when it matched on its own fields: fail closed.
//! 3. **Held rows** (D124 item 3): a value that becomes masked, hidden, `sensitive` or
//!    redacted must stop being searchable before the change is reported done, and engines
//!    (Meilisearch in particular) apply deletes later. Hold the row in the same transaction as
//!    the change (a `search_hold` column, say) and exclude held rows in the re-check and in
//!    `Searchable::indexed`: the row is out of every engine answer at commit, whatever the
//!    index still holds. Lift the hold from a job only once the engine no longer returns the
//!    key for the old value (laravel-rust's sync does not wait for Meilisearch, see
//!    `docs/laravel-rust-gaps.md`). A redacted related value holds every row indexed with it;
//!    a column that becomes gated or masked by a deploy is dropped from the index and
//!    reimported before the deploy instead.
//!
//! The core checks the declaration; what the engine actually indexes is the application's.
//! [`rank_models`] refuses a model whose `#[search]` text is not declared in `fields`.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::hash::Hash;

use xitekit_core::{Table, TableQuery};

/// The most candidates [`rank`] keeps: `meta.total` of an engine search is at most this.
pub const MAX_ENGINE_CAP: usize = 1000;

/// The most keys [`rank`] asks the engine for in one call (the window grows up to it).
pub const MAX_ENGINE_WINDOW: u64 = 10_000;

/// Keys re-checked through SQL per call of the re-check (`WHERE key IN (…)`).
pub const RECHECK_CHUNK: usize = 500;

/// The keys of an engine search that passed the SQL re-check, best first, at most the cap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RankedKeys<K> {
    keys: Vec<K>,
}

impl<K> Default for RankedKeys<K> {
    fn default() -> Self {
        Self { keys: Vec::new() }
    }
}

impl<K: Clone + Eq + Hash> RankedKeys<K> {
    /// Every kept key, best first: the `WHERE key IN (…)` of the answer when the call chose a
    /// sort ([`TableQuery::rank_order`] is false).
    #[must_use]
    pub fn keys(&self) -> &[K] {
        &self.keys
    }

    /// `meta.total`: the rows inside the result, at most the cap.
    #[must_use]
    pub fn total(&self) -> u64 {
        self.keys.len() as u64
    }

    /// Whether nothing passed the re-check.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    /// The keys of page `page` (from 1) in rank order, for an answer without a chosen sort.
    #[must_use]
    pub fn page(&self, page: u64, per_page: u64) -> &[K] {
        let len = self.keys.len() as u64;
        let start = page.saturating_sub(1).saturating_mul(per_page).min(len);
        let end = start.saturating_add(per_page).min(len);
        // Both are at most `len`, which came from a usize.
        let (start, end) = (
            usize::try_from(start).unwrap_or(usize::MAX),
            usize::try_from(end).unwrap_or(usize::MAX),
        );
        &self.keys[start..end]
    }

    /// `rows` (read by key in any order) in rank order. A row whose key is not ranked is
    /// dropped: only keys that passed the re-check are answered.
    #[must_use]
    pub fn in_rank_order<T>(&self, rows: Vec<T>, key: impl Fn(&T) -> K) -> Vec<T> {
        let positions: HashMap<&K, usize> = self
            .keys
            .iter()
            .enumerate()
            .map(|(at, key)| (key, at))
            .collect();
        let mut placed: Vec<(usize, T)> = rows
            .into_iter()
            .filter_map(|row| positions.get(&key(&row)).map(|at| (*at, row)))
            .collect();
        placed.sort_by_key(|(at, _)| *at);
        placed.dedup_by_key(|(at, _)| *at);
        placed.into_iter().map(|(_, row)| row).collect()
    }
}

/// The cleaned `search=` term an `engine` table searches with: `Ok(Some(term))` when the term
/// reaches `minLength` with search on, `Ok(None)` for no search constraint (answer the rows as
/// without a term).
///
/// # Errors
///
/// A 500 when the table has no `engine` search: a handler wired to the wrong driver fails
/// rather than dropping the search.
pub fn engine_term<'a>(table: &Table, query: &'a TableQuery) -> laravel::Result<Option<&'a str>> {
    let Some(search) = table.search.as_ref().filter(|search| search.is_engine()) else {
        return Err(laravel::Error::new(
            500,
            std::io::Error::other(format!(
                "search: table `{}` has no `engine` search",
                table.id
            )),
        ));
    };
    Ok(search
        .applies(&query.search.term)
        .then_some(query.search.term.as_str()))
}

/// The two-phase query of D124.
///
/// - `engine(limit)` returns up to `limit` candidate keys of the term, best first, **already
///   filtered by the actor's scope on the engine side** (a per-tenant index or a filter on an
///   indexed tenant/owner attribute), so neither the candidates nor their rank depend on rows
///   outside the scope.
/// - `recheck(keys)` returns those of `keys` that the actor may see in this answer: one SQL read
///   `WHERE key IN (keys) AND <scope> AND <filters>`, starting from the rows the index is built
///   from. It may return them in any order; any other key it returns is ignored.
///
/// The engine is paged (a growing window up to [`MAX_ENGINE_WINDOW`], each call from the first
/// hit since the engine query has no offset) until `cap` keys (at most [`MAX_ENGINE_CAP`])
/// passed the re-check or the engine returns fewer keys than asked. An engine that caps its own
/// hits (Meilisearch's `maxTotalHits`, 1000 by default) ends the search there: raise that
/// setting to at least the largest window, or fewer than `cap` rows may be answered.
///
/// Keys keep the engine's order; an engine returns each key once, so the rank is a total order.
///
/// # Errors
///
/// The first error of `engine` or `recheck`.
pub async fn rank<K, E, EF, R, RF>(
    cap: usize,
    mut engine: E,
    mut recheck: R,
) -> laravel::Result<RankedKeys<K>>
where
    K: Clone + Eq + Hash,
    E: FnMut(u64) -> EF,
    EF: Future<Output = laravel::Result<Vec<K>>>,
    R: FnMut(Vec<K>) -> RF,
    RF: Future<Output = laravel::Result<Vec<K>>>,
{
    let cap = cap.min(MAX_ENGINE_CAP);
    let mut kept: Vec<K> = Vec::new();
    if cap == 0 {
        return Ok(RankedKeys { keys: kept });
    }
    let mut seen: HashSet<K> = HashSet::new();
    let mut window = (cap as u64).saturating_mul(2).min(MAX_ENGINE_WINDOW);
    loop {
        let hits = engine(window).await?;
        let exhausted = (hits.len() as u64) < window;
        let fresh: Vec<K> = hits
            .into_iter()
            .take(usize::try_from(window).unwrap_or(usize::MAX))
            .filter(|key| seen.insert(key.clone()))
            .collect();
        for chunk in fresh.chunks(RECHECK_CHUNK) {
            let allowed: HashSet<K> = recheck(chunk.to_vec()).await?.into_iter().collect();
            for key in chunk {
                if allowed.contains(key) {
                    kept.push(key.clone());
                    if kept.len() == cap {
                        return Ok(RankedKeys { keys: kept });
                    }
                }
            }
        }
        if exhausted || window >= MAX_ENGINE_WINDOW {
            return Ok(RankedKeys { keys: kept });
        }
        window = window.saturating_mul(4).min(MAX_ENGINE_WINDOW);
    }
}

/// The engine-side scope of a model search (D124 item 2): which candidates the engine returns
/// and their rank never depend on rows outside it.
#[cfg(feature = "search-engine")]
pub struct EngineScope<M: laravel::search::Searchable> {
    narrow: Box<dyn Fn(laravel::search::Query<M>) -> laravel::search::Query<M> + Send + Sync>,
}

#[cfg(feature = "search-engine")]
impl<M: laravel::search::Searchable> EngineScope<M> {
    /// The actor's scope as engine filters on attributes marked `#[search(filterable)]`:
    /// `EngineScope::filter(move |search| search.filter(Part::team_id.eq(team)))`.
    pub fn filter(
        narrow: impl Fn(laravel::search::Query<M>) -> laravel::search::Query<M> + Send + Sync + 'static,
    ) -> Self {
        Self {
            narrow: Box::new(narrow),
        }
    }

    /// No engine filter: only for reference data every actor of the table sees whole.
    #[must_use]
    pub fn shared() -> Self {
        Self::filter(|search| search)
    }
}

/// [`rank`] over a laravel-rust searchable model (feature `search-engine`), the engine being the
/// application's `SEARCH_ENGINE` (Meilisearch, Typesense, Turbopuffer or a custom one).
/// `search` is the model's search (`|term| Part::search(term)`), `scope` its engine-side scope,
/// and `recheck` as for [`rank`]. `Ok(None)` when the term adds no constraint
/// ([`engine_term`]).
///
/// # Errors
///
/// As [`engine_term`] and [`rank`].
#[cfg(feature = "search-engine")]
pub async fn rank_models<M, S, R, RF>(
    table: &Table,
    query: &TableQuery,
    cap: usize,
    search: S,
    scope: EngineScope<M>,
    recheck: R,
) -> laravel::Result<Option<RankedKeys<M::Key>>>
where
    M: laravel::search::Searchable,
    S: Fn(&str) -> laravel::search::Query<M>,
    R: FnMut(Vec<M::Key>) -> RF,
    RF: Future<Output = laravel::Result<Vec<M::Key>>>,
{
    let Some(term) = engine_term(table, query)? else {
        return Ok(None);
    };
    if let Some(problem) = index_problem::<M>(table) {
        return Err(laravel::Error::new(500, std::io::Error::other(problem)));
    }
    let engine = |limit| (scope.narrow)(search(term)).limit(limit).keys();
    rank(cap, engine, recheck).await.map(Some)
}

/// D124 item 4 for a laravel-rust model: the engine matches on the model's `#[search]` text,
/// so every text field must be one the table declares searchable (a root `fields` name, or
/// `<path>_<field>` for a related value denormalized onto the model), which the core checked
/// is ungated and unmasked, and not marked sensitive, for the actor the table was built for. Embeddings are refused: their input is not a declared
/// field.
#[cfg(feature = "search-engine")]
fn index_problem<M: laravel::search::Searchable>(table: &Table) -> Option<String> {
    let index = laravel::search::Index::of::<M>();
    let search = table.search.as_ref()?;
    if index.dimensions.is_some() {
        return Some(format!(
            "search: model `{}` embeds its rows, which an engine search over table `{}` does not allow",
            index.model, table.id
        ));
    }
    let declared = |name: &str| {
        search.fields.iter().flatten().any(|field| field == name)
            || search.relations.iter().flatten().any(|relation| {
                relation
                    .fields
                    .iter()
                    .any(|field| name == format!("{}_{field}", relation.path))
            })
    };
    index
        .fields
        .iter()
        .find(|field| field.text.is_some() && !declared(field.name))
        .map(|field| {
            format!(
                "search: model `{}` indexes text `{}`, which table `{}` does not search: an engine indexes only declared fields",
                index.model, field.name, table.id
            )
        })
}

#[cfg(feature = "model-options")]
pub use sql::{sql_condition, sql_problem};

#[cfg(feature = "model-options")]
mod sql {
    use laravel::db::{self, Condition, col};
    use xitekit_core::{SearchMode, SearchSpec, SearchStrategy};

    /// The first part of `spec` the `sql` condition does not implement, if any: an `engine`
    /// driver, a mode other than `hybrid`, `strictToggle`, `relations`, `allowlist`,
    /// `keyExact`, `splitByComma`, `normalize` or `foldAccents`.
    #[must_use]
    pub fn sql_problem(spec: &SearchSpec) -> Option<&'static str> {
        let unsupported = [
            (spec.is_engine(), "the `engine` driver"),
            (
                !matches!(spec.mode, None | Some(SearchMode::Hybrid)),
                "a mode other than `hybrid`",
            ),
            (spec.strict_toggle == Some(true), "`strictToggle`"),
            (
                spec.relations
                    .as_ref()
                    .is_some_and(|relations| !relations.is_empty()),
                "`relations`",
            ),
            (spec.allowlist.is_some(), "`allowlist` (`search[key]=`)"),
            (spec.key_exact == Some(true), "`keyExact`"),
            (spec.split_by_comma == Some(true), "`splitByComma`"),
            (
                spec.normalize
                    .as_ref()
                    .is_some_and(|normalize| !normalize.is_empty()),
                "`normalize`",
            ),
            // D247: folding needs a per-dialect expression the sql condition does not build.
            (spec.folds_accents(), "`foldAccents`"),
        ];
        unsupported
            .iter()
            .find(|(used, _)| *used)
            .map(|(_, feature)| *feature)
    }

    /// The `sql` driver's condition of one cleaned hybrid `search=` term over the root columns
    /// (`fields`, `exact`, `strategy`; no relations, allowlist or normalizers, see
    /// [`sql_problem`]). Every column must be `column` or `table.column` of
    /// `[a-z_][a-z0-9_]*` parts, or the condition fails. The term (D41 cleaning:
    /// [`TableQuery`](xitekit_core::TableQuery) did it): every whitespace token matches some
    /// `fields` column (`%token%`, or `token%` with the `prefix` strategy; `LIKE … ESCAPE`,
    /// case-insensitive, as laravel-rust's `contains` / `starts_with`) or equals an `exact`
    /// column. `is_integer(column)` names the `exact` columns compared as integers: a token that
    /// is not a canonical safe integer cannot match them.
    ///
    /// The caller applies it only when [`SearchSpec::applies`] to the term.
    ///
    /// # Errors
    ///
    /// When `spec` uses a part this condition does not implement ([`sql_problem`]): failing
    /// closed rather than searching with less than declared.
    pub fn sql_condition(
        spec: &SearchSpec,
        term: &str,
        is_integer: impl Fn(&str) -> bool,
    ) -> laravel::Result<Condition> {
        if let Some(feature) = sql_problem(spec) {
            return Err(laravel::Error::new(
                500,
                std::io::Error::other(format!(
                    "search: the SearchSpec uses {feature}, which the sql condition does not implement"
                )),
            ));
        }
        let fields = spec.fields.as_deref().unwrap_or_default();
        let exact = spec.exact.as_deref().unwrap_or_default();
        if let Some(bad) = fields
            .iter()
            .chain(exact)
            .find(|name| !crate::options::is_identifier(name))
        {
            return Err(laravel::Error::new(
                500,
                std::io::Error::other(format!(
                    "search: `{}` is not a plain column name",
                    bad.escape_debug()
                )),
            ));
        }
        let tokens = term
            .split(char::is_whitespace)
            .filter(|token| !token.is_empty());
        Ok(db::all(tokens.map(|token| {
            let mut matches: Vec<Condition> = fields
                .iter()
                .map(|field| {
                    let strategy = spec
                        .strategy
                        .as_ref()
                        .and_then(|strategies| strategies.get(field));
                    match strategy {
                        Some(SearchStrategy::Prefix) => col(field.as_str()).starts_with(token),
                        _ => col(field.as_str()).contains(token),
                    }
                })
                .collect();
            for column in exact {
                if is_integer(column) {
                    if let Some(number) = canonical_int(token) {
                        matches.push(col(column.as_str()).eq(number));
                    }
                } else {
                    matches.push(col(column.as_str()).eq(token));
                }
            }
            // `any` of nothing matches no row: a token no column can match.
            db::any(matches)
        })))
    }

    fn canonical_int(text: &str) -> Option<i64> {
        const MAX_SAFE: i64 = 9_007_199_254_740_991;
        let int = text.parse::<i64>().ok()?;
        (int.to_string() == text && (-MAX_SAFE..=MAX_SAFE).contains(&int)).then_some(int)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn block<T>(future: impl Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(future)
    }

    #[test]
    fn rank_fills_the_cap_after_the_recheck_by_paging_the_engine() {
        // The engine ranks 1..=100; the re-check lets only even keys through.
        let windows = RefCell::new(Vec::new());
        let ranked = block(rank(
            10,
            |limit| {
                windows.borrow_mut().push(limit);
                async move { Ok((1..=100).take(limit as usize).collect::<Vec<u64>>()) }
            },
            |keys: Vec<u64>| async move {
                Ok(keys.into_iter().filter(|key| key % 2 == 0).rev().collect())
            },
        ))
        .unwrap();
        assert_eq!(ranked.keys(), &[2, 4, 6, 8, 10, 12, 14, 16, 18, 20]);
        assert_eq!(ranked.total(), 10);
        assert_eq!(*windows.borrow(), [20]);

        // Only every tenth key passes: the window grows until the cap is full.
        let windows = RefCell::new(Vec::new());
        let ranked = block(rank(
            5,
            |limit| {
                windows.borrow_mut().push(limit);
                async move { Ok((1..=1000).take(limit as usize).collect::<Vec<u64>>()) }
            },
            |keys: Vec<u64>| async move { Ok(keys.into_iter().filter(|k| k % 10 == 0).collect()) },
        ))
        .unwrap();
        assert_eq!(ranked.keys(), &[10, 20, 30, 40, 50]);
        assert_eq!(*windows.borrow(), [10, 40, 160]);
    }

    #[test]
    fn rank_ignores_keys_the_recheck_invents_and_stops_when_the_engine_is_done() {
        let calls = RefCell::new(0);
        let ranked = block(rank(
            50,
            |_| {
                *calls.borrow_mut() += 1;
                async { Ok(vec![3_u64, 1, 2, 1]) }
            },
            |_: Vec<u64>| async { Ok(vec![2, 3, 99]) },
        ))
        .unwrap();
        assert_eq!(ranked.keys(), &[3, 2]);
        assert_eq!(*calls.borrow(), 1);
        let none = block(rank(
            0,
            |_| async { Ok(vec![1_u64]) },
            |keys: Vec<u64>| async { Ok(keys) },
        ))
        .unwrap();
        assert!(none.is_empty());
    }

    #[test]
    fn the_cap_and_the_window_are_bounded() {
        let largest = RefCell::new(0);
        let ranked = block(rank(
            usize::MAX,
            |limit| {
                let mut largest = largest.borrow_mut();
                *largest = (*largest).max(limit);
                async move { Ok((0..limit).collect::<Vec<u64>>()) }
            },
            |_: Vec<u64>| async { Ok(Vec::new()) },
        ))
        .unwrap();
        assert!(ranked.is_empty());
        assert_eq!(*largest.borrow(), MAX_ENGINE_WINDOW);

        let all = block(rank(
            usize::MAX,
            |limit| async move { Ok((0..limit).collect::<Vec<u64>>()) },
            |keys: Vec<u64>| async { Ok(keys) },
        ))
        .unwrap();
        assert_eq!(all.total(), MAX_ENGINE_CAP as u64);
    }

    #[test]
    fn errors_stop_the_search() {
        let error = block(rank(
            5,
            |_| async {
                Err::<Vec<u64>, _>(laravel::Error::new(503, std::io::Error::other("down")))
            },
            |keys: Vec<u64>| async { Ok(keys) },
        ));
        assert!(error.is_err());
    }

    #[test]
    fn pages_and_rows_follow_the_rank() {
        let ranked = RankedKeys {
            keys: vec![7_u64, 3, 9, 1, 5],
        };
        assert_eq!(ranked.page(1, 2), &[7, 3]);
        assert_eq!(ranked.page(3, 2), &[5]);
        assert!(ranked.page(4, 2).is_empty());
        assert!(ranked.page(u64::MAX, u64::MAX).is_empty());
        let rows = vec![(1, "a"), (9, "b"), (4, "x"), (7, "c"), (7, "dup")];
        let ordered = ranked.in_rank_order(rows, |row| row.0);
        assert_eq!(ordered, vec![(7, "c"), (9, "b"), (1, "a")]);
    }
}
