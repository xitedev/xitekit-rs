//! Server-side visibility of entries by permission.
//!
//! The spec has no hidden or disabled flag for menu entries, commands or columns: an entry the
//! actor may not use is absent (§6a.2, `menu.schema.json`). So gating here only removes entries
//! before serialization. Fields additionally have the spec's `disabled` and `readonly` keys.

use std::collections::{BTreeSet, HashSet};
use std::fmt;

use serde::ser::{Error as _, SerializeSeq};
use serde::{Serialize, Serializer};

/// Answers whether the current actor holds a permission code such as `admin.items.manage`.
///
/// Implemented for closures, sets of codes, and slices of codes. Implement it for your user
/// type to connect your policies:
///
/// ```
/// use xitekit_core::{Menu, MenuItem, Permissions};
///
/// struct Admin { permissions: Vec<String> }
///
/// impl Permissions for Admin {
///     fn allows(&self, permission: &str) -> bool {
///         self.permissions.iter().any(|held| held == permission)
///     }
/// }
///
/// let admin = Admin { permissions: vec!["admin.items.manage".into()] };
/// let menu = Menu::new()
///     .item(MenuItem::new("items", "Items", "/admin/items").can("admin.items.manage"))
///     .item(MenuItem::new("tenants", "Tenants", "/admin/tenants").can("admin.tenants.manage"))
///     .authorize(&admin);
/// assert_eq!(serde_json::to_value(&menu).unwrap().as_array().unwrap().len(), 1);
/// ```
pub trait Permissions {
    /// Whether the actor holds `permission`.
    fn allows(&self, permission: &str) -> bool;
}

impl<F: Fn(&str) -> bool> Permissions for F {
    fn allows(&self, permission: &str) -> bool {
        self(permission)
    }
}

impl Permissions for HashSet<String> {
    fn allows(&self, permission: &str) -> bool {
        self.contains(permission)
    }
}

impl Permissions for BTreeSet<String> {
    fn allows(&self, permission: &str) -> bool {
        self.contains(permission)
    }
}

impl Permissions for [&str] {
    fn allows(&self, permission: &str) -> bool {
        self.contains(&permission)
    }
}

impl Permissions for [String] {
    fn allows(&self, permission: &str) -> bool {
        self.iter().any(|held| held == permission)
    }
}

impl Permissions for Vec<String> {
    fn allows(&self, permission: &str) -> bool {
        self.as_slice().allows(permission)
    }
}

/// Error raised when an entry gated with `.can(..)` is serialized before `authorize`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnresolvedPermission(pub String);

impl fmt::Display for UnresolvedPermission {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "permission `{}` was not resolved: call `.authorize(&permissions)` before serializing",
            self.0
        )
    }
}

impl std::error::Error for UnresolvedPermission {}

/// Visibility of one entry, never serialized. Equality ignores `conditional`, which a
/// serialize-then-read round trip cannot carry.
#[derive(Debug, Clone, Default)]
pub(crate) struct Gate {
    hidden: bool,
    required: Vec<String>,
    /// Every permission declared with `.can(..)`, kept after `authorize` for [`crate::describe`].
    declared: Vec<String>,
    /// A `.can(..)` or `visible_if(..)` was declared, so some actor may not see the entry (also
    /// set on a stack whose children are all hidden, which are gated themselves).
    conditional: bool,
}

impl PartialEq for Gate {
    fn eq(&self, other: &Self) -> bool {
        self.hidden == other.hidden && self.required == other.required
    }
}

impl Eq for Gate {}

impl Gate {
    pub(crate) fn visible_if(&mut self, visible: bool) {
        self.hidden |= !visible;
        self.conditional = true;
    }

    pub(crate) fn require(&mut self, permission: impl Into<String>) {
        let permission = permission.into();
        self.declared.push(permission.clone());
        self.required.push(permission);
        self.conditional = true;
    }

    /// Whether the entry is gated at all, whatever this actor resolved to.
    pub(crate) fn is_conditional(&self) -> bool {
        self.conditional
    }

    pub(crate) fn authorize<P: Permissions + ?Sized>(&mut self, permissions: &P) {
        for permission in self.required.drain(..) {
            self.hidden |= !permissions.allows(&permission);
        }
    }

    /// `Ok(true)` when the entry is sent, an error while a permission is unresolved.
    pub(crate) fn check(&self) -> Result<bool, UnresolvedPermission> {
        if self.hidden {
            return Ok(false);
        }
        match self.required.first() {
            Some(permission) => Err(UnresolvedPermission(permission.clone())),
            None => Ok(true),
        }
    }

    pub(crate) fn is_visible(&self) -> bool {
        matches!(self.check(), Ok(true))
    }

    /// The first permission the declaration checks, resolved or not.
    pub(crate) fn ability(&self) -> Option<&str> {
        self.declared.first().map(String::as_str)
    }
}

/// Entries that carry a [`Gate`].
pub(crate) trait Gated {
    fn gate(&self) -> &Gate;
}

/// `serialize_with` for lists of gated entries: hidden entries are left out, and an unresolved
/// permission fails the serialization.
pub(crate) fn visible<S, T>(items: &[T], serializer: S) -> Result<S::Ok, S::Error>
where
    S: Serializer,
    T: Gated + Serialize,
{
    let mut kept = Vec::with_capacity(items.len());
    for item in items {
        if item.gate().check().map_err(S::Error::custom)? {
            kept.push(item);
        }
    }
    let mut seq = serializer.serialize_seq(Some(kept.len()))?;
    for item in kept {
        seq.serialize_element(item)?;
    }
    seq.end()
}

/// Adds `.visible_if` and `.can` builder methods to a type with a `gate: Gate` field.
macro_rules! gate_builders {
    ($ty:ty) => {
        impl $ty {
            /// Keep this entry only when `visible` is true. Evaluated on the server; a hidden
            /// entry is absent from the JSON, not flagged.
            #[must_use]
            pub fn visible_if(mut self, visible: bool) -> Self {
                self.gate.visible_if(visible);
                self
            }

            /// Keep this entry only when the actor holds `permission`. Resolve with
            /// `authorize(&permissions)` on the container before serializing; serializing an
            /// unresolved permission fails instead of leaking the entry.
            #[must_use]
            pub fn can(mut self, permission: impl Into<String>) -> Self {
                self.gate.require(permission);
                self
            }

            /// Whether the entry is sent: visible and with every permission resolved and held.
            #[must_use]
            pub fn is_visible(&self) -> bool {
                self.gate.is_visible()
            }
        }

        impl $crate::access::Gated for $ty {
            fn gate(&self) -> &$crate::access::Gate {
                &self.gate
            }
        }
    };
}

pub(crate) use gate_builders;
