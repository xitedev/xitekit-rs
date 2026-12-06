//! A breadcrumbs registry in the style of PHP's `tabuna/breadcrumbs` (XIT-155): named
//! definitions, each pushing its crumbs onto a [`Trail`] after its parent's, with parameters.
//!
//! | `tabuna/breadcrumbs` (PHP) | xitekit-rs |
//! | --- | --- |
//! | `Breadcrumbs::for('blog', fn (Trail $trail) => ...)` | `breadcrumbs.define("blog", \|trail, _: &()\| ...)` |
//! | `$trail->parent('home')` | `trail.parent("home", &())` |
//! | `$trail->parent('category', $category)` | `trail.parent("category", &category)` |
//! | `$trail->push('Blog', route('blog'))` | `trail.push("Blog", "/blog")` |
//! | `$trail->push('Edit')` | `trail.push_title("Edit")` |
//! | `Breadcrumbs::has('blog')` | `breadcrumbs.has("blog")` |
//! | `Breadcrumbs::generate('post', $post)` | `breadcrumbs.generate("post", &post)` |
//! | Blade: the last crumb as text | `breadcrumbs.trail("post", &post)` / `.chrome(..)` |
//! | route parameters by name | `\|trail, params: &RouteParams\|` + adapter `route_params(&request)` |
//!
//! The output is the spec's [`Breadcrumb`] list (`title` plus an optional same-origin
//! [`LocalHref`]), ready for `Form`/`Table`/`Detail` `breadcrumbs(..)`, [`PageChrome::breadcrumbs`]
//! or [`Breadcrumbs::chrome`]. Every
//! `href` is checked when the trail is built, so a definition that pushes an external URL fails
//! there, not later at render time.
//!
//! Parameters are typed: a definition declares the type it takes (`&Category`, `&()`, an owned
//! tuple such as `&(i64, String)` for several PHP parameters, or [`RouteParams`] for the matched
//! route's parameters), and a call with another type is a [`BreadcrumbError::Params`] naming
//! both types, not a panic. The type must be `'static` and match exactly: `&5` is an `i32`,
//! not an `i64`; pass `&5_i64`. A PHP arrow function becomes a block closure:
//! `|trail, _: &()| { trail.push("Home", "/"); }`. Laravel resolves `$category` from the container;
//! here the handler passes what it has already loaded and authorized, so a crumb never shows a
//! record the actor may not see.
//!
//! ```
//! use xitekit_core::{Breadcrumb, Breadcrumbs};
//!
//! struct Category {
//!     id: i64,
//!     title: String,
//! }
//!
//! let mut breadcrumbs = Breadcrumbs::new();
//! breadcrumbs
//!     .define("home", |trail, _: &()| {
//!         trail.push("Home", "/");
//!     })
//!     .define("blog", |trail, _: &()| {
//!         trail.parent("home", &()).push("Blog", "/blog");
//!     })
//!     .define("category", |trail, category: &Category| {
//!         trail
//!             .parent("blog", &())
//!             .push(&category.title, format!("/blog/category/{}", category.id));
//!     })
//!     .define("category.edit", |trail, category: &Category| {
//!         trail.parent("category", category).push_title("Edit");
//!     });
//!
//! let category = Category { id: 7, title: "Rust".into() };
//! assert_eq!(
//!     breadcrumbs.generate("category.edit", &category).unwrap(),
//!     [
//!         Breadcrumb::link("Home", "/"),
//!         Breadcrumb::link("Blog", "/blog"),
//!         Breadcrumb::link("Rust", "/blog/category/7"),
//!         Breadcrumb::new("Edit"),
//!     ]
//! );
//! ```

use std::any::{Any, type_name};
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::sync::Arc;

use crate::common::{Breadcrumb, LocalHref, check_local_href};
use crate::layout::PageChrome;

/// The most definitions one trail may have on its stack at once, the one generated included
/// (so 31 nested `parent` calls).
pub const MAX_BREADCRUMB_DEPTH: usize = 32;

/// The most crumbs one trail may hold.
pub const MAX_BREADCRUMBS: usize = 64;

/// The most definitions one trail may call in all (a definition with several parents per level
/// would otherwise grow exponentially below the depth limit).
pub const MAX_BREADCRUMB_CALLS: usize = 256;

/// The most characters of a crumb's title (`common.schema.json#/$defs/plainText`).
pub const MAX_BREADCRUMB_TITLE: usize = 4000;

type Definition = Arc<
    dyn Fn(&mut Trail<'_>, &dyn Any, &'static str) -> Result<(), BreadcrumbError> + Send + Sync,
>;

/// Named breadcrumb definitions. Build it once at start-up (an application keeps it in its
/// container) and generate a trail per request. Cloning is cheap.
#[derive(Clone, Default)]
pub struct Breadcrumbs {
    definitions: HashMap<String, Definition>,
}

impl fmt::Debug for Breadcrumbs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut names: Vec<&String> = self.definitions.keys().collect();
        names.sort();
        f.debug_struct("Breadcrumbs")
            .field("names", &names)
            .finish()
    }
}

impl Breadcrumbs {
    /// No definitions.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Define the crumbs of `name` (PHP `Breadcrumbs::for`). The definition takes the
    /// parameters of type `P`; use `&()` for none.
    ///
    /// # Panics
    ///
    /// When `name` is already defined: two definitions of one name are a mistake, and the
    /// second would silently win.
    #[track_caller]
    pub fn define<P, F>(&mut self, name: impl Into<String>, definition: F) -> &mut Self
    where
        P: Any,
        F: Fn(&mut Trail<'_>, &P) + Send + Sync + 'static,
    {
        let name = name.into();
        let owner = name.clone();
        let definition: Definition = Arc::new(move |trail, params, got| {
            let params = params
                .downcast_ref::<P>()
                .ok_or_else(|| BreadcrumbError::Params {
                    name: owner.clone(),
                    expected: type_name::<P>(),
                    got,
                })?;
            definition(trail, params);
            Ok(())
        });
        assert!(
            self.definitions.insert(name.clone(), definition).is_none(),
            "breadcrumbs `{name}` are defined twice"
        );
        self
    }

    /// Whether `name` is defined (PHP `Breadcrumbs::has`).
    #[must_use]
    pub fn has(&self, name: &str) -> bool {
        self.definitions.contains_key(name)
    }

    /// The trail of `name` with `params` (PHP `Breadcrumbs::generate`): its parents' crumbs
    /// first, then its own.
    ///
    /// # Errors
    ///
    /// When `name` or a parent is not defined, a definition gets parameters of another type, a
    /// parent chain is deeper than [`MAX_BREADCRUMB_DEPTH`] (a loop ends there too), or a crumb
    /// has an empty title or an `href` that is not a same-origin `localHref`. A definition may
    /// be its own parent with other parameters (nested categories).
    pub fn generate<P: Any>(
        &self,
        name: &str,
        params: &P,
    ) -> Result<Vec<Breadcrumb>, BreadcrumbError> {
        let mut trail = Trail {
            registry: self,
            crumbs: Vec::new(),
            stack: Vec::new(),
            calls: 0,
            error: None,
        };
        trail.call(name, params);
        match trail.error {
            Some(error) => Err(error),
            None => Ok(trail.crumbs),
        }
    }

    /// The trail of the page `name` is on: [`generate`](Self::generate) with the last crumb
    /// (the current page) unlinked, as the renderer shows it. Definitions push linked crumbs,
    /// so each can be a parent; the page itself is not a link.
    ///
    /// # Errors
    ///
    /// As [`generate`](Self::generate).
    pub fn trail<P: Any>(
        &self,
        name: &str,
        params: &P,
    ) -> Result<Vec<Breadcrumb>, BreadcrumbError> {
        let mut crumbs = self.generate(name, params)?;
        if let Some(last) = crumbs.last_mut() {
            last.href = None;
        }
        Ok(crumbs)
    }

    /// [`trail`](Self::trail) as a [`PageChrome`] for `Page::chrome`, without a back link.
    ///
    /// # Errors
    ///
    /// As [`generate`](Self::generate).
    pub fn chrome<P: Any>(&self, name: &str, params: &P) -> Result<PageChrome, BreadcrumbError> {
        Ok(PageChrome::new().breadcrumbs(self.trail(name, params)?))
    }
}

/// The trail a definition adds to. The first error stops the trail: later calls do nothing,
/// and [`Breadcrumbs::generate`] returns that error.
pub struct Trail<'a> {
    registry: &'a Breadcrumbs,
    crumbs: Vec<Breadcrumb>,
    stack: Vec<String>,
    calls: usize,
    error: Option<BreadcrumbError>,
}

impl fmt::Debug for Trail<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Trail")
            .field("crumbs", &self.crumbs)
            .field("stack", &self.stack)
            .field("error", &self.error)
            .finish_non_exhaustive()
    }
}

impl Trail<'_> {
    /// Add the crumbs of `name` with `params` first (PHP `$trail->parent`).
    pub fn parent<P: Any>(&mut self, name: &str, params: &P) -> &mut Self {
        self.call(name, params);
        self
    }

    /// Add a crumb that links to `href`, a same-origin `localHref` (PHP `$trail->push($title,
    /// $url)`).
    pub fn push(&mut self, title: impl Into<String>, href: impl Into<LocalHref>) -> &mut Self {
        let crumb = Breadcrumb::link(title, href);
        self.add(crumb)
    }

    /// Add a crumb without a link, usually the current page (PHP `$trail->push($title)`).
    pub fn push_title(&mut self, title: impl Into<String>) -> &mut Self {
        self.add(Breadcrumb::new(title))
    }

    /// The crumbs so far.
    #[must_use]
    pub fn crumbs(&self) -> &[Breadcrumb] {
        &self.crumbs
    }

    fn add(&mut self, crumb: Breadcrumb) -> &mut Self {
        if self.error.is_some() {
            return self;
        }
        let name = self.stack.last().cloned().unwrap_or_default();
        if crumb.title.trim().is_empty() {
            self.error = Some(BreadcrumbError::EmptyTitle { name });
        } else if crumb.title.chars().count() > MAX_BREADCRUMB_TITLE
            || crumb.title.chars().any(char::is_control)
        {
            self.error = Some(BreadcrumbError::Title { name });
        } else if self.crumbs.len() >= MAX_BREADCRUMBS {
            self.error = Some(BreadcrumbError::TooMany(name));
        } else if let Some(href) = &crumb.href
            && let Err(error) = check_local_href(href)
        {
            self.error = Some(BreadcrumbError::Href {
                name,
                title: crumb.title,
                error: error.to_string(),
            });
        } else {
            self.crumbs.push(crumb);
        }
        self
    }

    fn call<P: Any>(&mut self, name: &str, params: &P) {
        if self.error.is_some() {
            return;
        }
        if self.stack.len() >= MAX_BREADCRUMB_DEPTH {
            self.error = Some(BreadcrumbError::TooDeep(name.to_owned()));
            return;
        }
        self.calls += 1;
        if self.calls > MAX_BREADCRUMB_CALLS {
            self.error = Some(BreadcrumbError::TooMany(name.to_owned()));
            return;
        }
        let Some(definition) = self.registry.definitions.get(name).cloned() else {
            self.error = Some(BreadcrumbError::Undefined(name.to_owned()));
            return;
        };
        self.stack.push(name.to_owned());
        if let Err(error) = definition(self, params, type_name::<P>()) {
            self.error.get_or_insert(error);
        }
        self.stack.pop();
    }
}

/// The parameters of a matched route by name, for definitions bound to routes (PHP resolves
/// route parameters by name). The adapter builds them from the request
/// (`xitekit_laravel_rust::route_params`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RouteParams(BTreeMap<String, String>);

impl RouteParams {
    /// No parameters.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The parameter `name`, decoded: for titles and lookups, never pasted into an `href`
    /// (a decoded `/`, `?`, `#` or non-ASCII letter would change or break the link).
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&str> {
        self.0.get(name).map(String::as_str)
    }

    /// The parameter `name` percent-encoded as one path segment, for an `href`
    /// ([`crate::path_segment`]). `None` when it is absent, empty, `.` or `..`, or holds a `/`
    /// or `\\`, which a `localHref` never carries encoded (D68): push the crumb without a link
    /// then.
    #[must_use]
    pub fn segment(&self, name: &str) -> Option<String> {
        self.get(name)
            .filter(|value| !value.contains(['/', '\\']))
            .and_then(crate::path_segment)
    }

    /// Add or replace a parameter.
    #[must_use]
    pub fn with(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.0.insert(name.into(), value.into());
        self
    }
}

impl<K: Into<String>, V: Into<String>> FromIterator<(K, V)> for RouteParams {
    fn from_iter<I: IntoIterator<Item = (K, V)>>(iter: I) -> Self {
        Self(
            iter.into_iter()
                .map(|(k, v)| (k.into(), v.into()))
                .collect(),
        )
    }
}

/// Why a trail could not be built.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum BreadcrumbError {
    /// No definition of this name.
    Undefined(String),
    /// The definition takes parameters of another type.
    Params {
        /// The definition.
        name: String,
        /// The type it takes.
        expected: &'static str,
        /// The type it was given.
        got: &'static str,
    },
    /// More than [`MAX_BREADCRUMB_DEPTH`] nested parents, at this definition: a loop
    /// (`a` > `b` > `a`), or a tree deeper than the limit.
    TooDeep(String),
    /// More than [`MAX_BREADCRUMBS`] crumbs or [`MAX_BREADCRUMB_CALLS`] definition calls, at
    /// this definition.
    TooMany(String),
    /// A crumb title with a control character or over [`MAX_BREADCRUMB_TITLE`] characters.
    Title {
        /// The definition.
        name: String,
    },
    /// A crumb with an empty title, pushed by this definition.
    EmptyTitle {
        /// The definition.
        name: String,
    },
    /// A crumb whose `href` is not a same-origin `localHref`.
    Href {
        /// The definition.
        name: String,
        /// The crumb's title.
        title: String,
        /// Why the link was refused.
        error: String,
    },
}

impl fmt::Display for BreadcrumbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Undefined(name) => write!(f, "breadcrumbs `{name}` are not defined"),
            Self::Params {
                name,
                expected,
                got,
            } => write!(
                f,
                "breadcrumbs `{name}` take parameters of type `{expected}`, not `{got}`"
            ),
            Self::TooMany(name) => write!(
                f,
                "breadcrumbs `{name}`: more than {MAX_BREADCRUMBS} crumbs or \
                 {MAX_BREADCRUMB_CALLS} definition calls"
            ),
            Self::Title { name } => write!(
                f,
                "breadcrumbs `{name}` push a title with a control character or over \
                 {MAX_BREADCRUMB_TITLE} characters"
            ),
            Self::TooDeep(name) => write!(
                f,
                "breadcrumbs `{name}` are nested deeper than {MAX_BREADCRUMB_DEPTH} parents"
            ),
            Self::EmptyTitle { name } => write!(f, "breadcrumbs `{name}` push an empty title"),
            Self::Href { name, title, error } => write!(
                f,
                "breadcrumbs `{name}`: the link of `{title}` is not a same-origin localHref: {error}"
            ),
        }
    }
}

impl std::error::Error for BreadcrumbError {}
