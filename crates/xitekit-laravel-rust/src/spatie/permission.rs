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

use std::collections::BTreeSet;
use std::fmt;
use std::sync::Arc;

use spatie_permission::{GrantModel, Registrar, RoleModel, Subject, Wildcard};
use xitekit_core::Permissions;

/// The permission names a subject holds in its guard and team, direct and through roles.
///
/// With the registrar's `enable_wildcard_permission` on, a held name such as `posts.*` or
/// `posts.edit,delete` covers the requested codes it implies; a code the matcher refuses as
/// malformed is denied. Without wildcards a code must match a held name exactly, and an unknown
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
    /// Load every permission `subject` holds, in two queries (`get_all_permissions`).
    ///
    /// Fails like the registrar does for a malformed subject (empty fields, a team while teams
    /// are off) and on database errors.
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
            .collect();
        let config = registrar.config();
        let wildcard = config
            .enable_wildcard_permission
            .then(|| Arc::clone(&config.wildcard));
        Ok(Self {
            grants: Grants::Names { names, wildcard },
        })
    }

    /// Ask spatie's `User::can` for each of `codes`, which runs the registrar's `before`
    /// callback, and keep the codes it allows. Two queries per code; pass the codes the page
    /// gates on. Codes that are not listed are denied.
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
            if !names.contains(&code) && user.can(code.as_str()).await? {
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
    pub fn allow_all() -> Self {
        Self {
            grants: Grants::All,
        }
    }

    /// A set that allows nothing, for guests.
    pub fn none() -> Self {
        Self {
            grants: Grants::Names {
                names: BTreeSet::new(),
                wildcard: None,
            },
        }
    }

    /// The names held (codes allowed, for [`PermissionSet::load_checked`]); empty for
    /// [`PermissionSet::allow_all`].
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
