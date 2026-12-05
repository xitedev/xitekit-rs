//! [`PermissionSet`]: the permissions a [`spatie_permission`] subject holds, as
//! [`xitekit_core::Permissions`] for `.can(..)` on menus, columns, commands and fields.
//!
//! Build the [`Subject`] yourself from the signed-in model and, with teams on, the current
//! tenant **after** your own membership check: [`Subject::for_team`] trusts the team it is
//! given, and so does this bridge. Never take the team id from the request as it is.
//!
//! ```no_run
//! # async fn page(registrar: &spatie_permission::Registrar<spatie_permission::TeamRole>) -> laravel::Result<()> {
//! use spatie_permission::Subject;
//! use xitekit_core::{Menu, MenuItem};
//! use xitekit_laravel_rust::spatie::permission::PermissionSet;
//!
//! // The tenant comes from a membership the application has checked.
//! let subject = Subject::new("App\\Models\\User", 42, "web").for_team(17);
//! let permissions = PermissionSet::load(registrar, subject).await?;
//! let menu = Menu::new()
//!     .item(MenuItem::new("items", "Items", "/admin/items").can("admin.items.manage"))
//!     .authorize(&permissions);
//! # let _ = menu; Ok(()) }
//! ```
//!
//! The registrar's `before` callback (a super admin, like PHP's `Gate::before`) only runs inside
//! spatie's `User::can`, its middleware and `permission_to`, so [`PermissionSet::load`] does not
//! apply it. Use [`PermissionSet::allow_all`] when your own super-admin check passes, or
//! [`PermissionSet::load_checked`], which asks `User::can` for each listed code.
//!
//! The spatie crate turns on laravel-rust's `database` feature without a driver, so the
//! application enables one of laravel-rust's `database-sqlite`, `database-postgres` or
//! `database-mysql`, as for any database code.
//!
//! Names are compared in Rust, byte for byte. Spatie resolves an exact name in SQL, so on a
//! case-insensitive MySQL collation it matches `Items.View` to a stored `items.view` and this
//! set does not: use the stored spelling in `.can(..)`.

use std::collections::BTreeSet;
use std::fmt;
use std::sync::Arc;

use spatie_permission::{GrantModel, Registrar, RoleModel, Subject, Wildcard};
use xitekit_core::Permissions;

/// The permission names a subject holds in its guard and team, direct and through roles.
///
/// With the registrar's `enable_wildcard_permission` on, a held name such as `posts.*` or
/// `posts.edit,delete` covers the requested codes it implies; a requested code the matcher
/// refuses as malformed is denied, and so is any code when the matcher fails on a held name. Without wildcards a code must match a held name exactly, and an unknown
/// code is denied, as spatie's `check_permission_to` does.
#[derive(Clone)]
pub struct PermissionSet {
    grants: Grants,
}

#[derive(Clone)]
enum Grants {
    All,
    Names {
        names: BTreeSet<String>,
        wildcard: Option<Arc<dyn Wildcard>>,
    },
}

impl PermissionSet {
    /// Load every permission `subject` holds with one spatie `get_all_permissions` call.
    ///
    /// Fails like the registrar does for a malformed subject (empty fields, a team while teams
    /// are off) and on database errors. With wildcards on, a held name the matcher refuses as
    /// malformed is left out, so it allows nothing (spatie would fail the check instead).
    pub async fn load<R: RoleModel>(
        registrar: &Registrar<R>,
        subject: Subject,
    ) -> laravel::Result<Self> {
        let user = registrar.user(subject)?;
        let names = user
            .get_all_permissions()
            .await?
            .iter()
            .map(|permission| permission.grant_name().to_owned())
            .collect::<BTreeSet<String>>();
        let config = registrar.config();
        let wildcard = config
            .enable_wildcard_permission
            .then(|| Arc::clone(&config.wildcard));
        let names = match &wildcard {
            Some(wildcard) => names
                .into_iter()
                .filter(|name: &String| wildcard.validate(name).is_ok())
                .collect(),
            None => names,
        };
        Ok(Self {
            grants: Grants::Names { names, wildcard },
        })
    }

    /// Ask spatie's `User::can` for each of `codes`, which runs the registrar's `before`
    /// callback, and keep the codes it allows. One `User::can` (several queries) per code, so
    /// pass only the codes the page gates on. Codes that are not listed are denied, and so is a
    /// code the wildcard matcher refuses as malformed; other errors fail the load.
    pub async fn load_checked<R, I, S>(
        registrar: &Registrar<R>,
        subject: Subject,
        codes: I,
    ) -> laravel::Result<Self>
    where
        R: RoleModel,
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let user = registrar.user(subject)?;
        let mut names = BTreeSet::new();
        for code in codes {
            let code = code.into();
            if names.contains(&code) {
                continue;
            }
            let allowed = match user.can(code.as_str()).await {
                Err(error)
                    if matches!(
                        error.downcast_ref::<spatie_permission::Error>(),
                        Some(spatie_permission::Error::WildcardPermissionNotProperlyFormatted(..))
                    ) =>
                {
                    false
                }
                result => result?,
            };
            if allowed {
                names.insert(code);
            }
        }
        Ok(Self {
            grants: Grants::Names {
                names,
                wildcard: None,
            },
        })
    }

    /// A set that allows every code: for a super admin your own check has already passed.
    #[must_use]
    pub fn allow_all() -> Self {
        Self {
            grants: Grants::All,
        }
    }

    /// A set that allows nothing, for guests.
    #[must_use]
    pub fn none() -> Self {
        Self {
            grants: Grants::Names {
                names: BTreeSet::new(),
                wildcard: None,
            },
        }
    }

    /// Whether this is [`PermissionSet::allow_all`], whose [`names`](Self::names) are empty.
    pub fn is_allow_all(&self) -> bool {
        matches!(self.grants, Grants::All)
    }

    /// The names held (codes allowed, for [`PermissionSet::load_checked`]); empty for
    /// [`PermissionSet::allow_all`], see [`is_allow_all`](Self::is_allow_all).
    pub fn names(&self) -> impl Iterator<Item = &str> {
        let names = match &self.grants {
            Grants::All => None,
            Grants::Names { names, .. } => Some(names.iter().map(String::as_str)),
        };
        names.into_iter().flatten()
    }
}

impl Permissions for PermissionSet {
    fn allows(&self, permission: &str) -> bool {
        match &self.grants {
            Grants::All => true,
            Grants::Names { names, wildcard } => match wildcard {
                None => names.contains(permission),
                Some(wildcard) => {
                    wildcard.validate(permission).is_ok()
                        && names
                            .iter()
                            .any(|held| wildcard.implies(held, permission).unwrap_or(false))
                }
            },
        }
    }
}

impl fmt::Debug for PermissionSet {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.grants {
            Grants::All => formatter.write_str("PermissionSet(all)"),
            Grants::Names { names, wildcard } => formatter
                .debug_struct("PermissionSet")
                .field("names", names)
                .field("wildcard", &wildcard.is_some())
                .finish(),
        }
    }
}
