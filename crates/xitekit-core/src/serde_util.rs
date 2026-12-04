//! Serde helpers shared by the types.

use serde::{Deserialize, Deserializer};

/// Deserializes a present key, `null` included, into `Some(..)`.
///
/// Used with `#[serde(default, deserialize_with = "present")]` on `Option<Option<T>>` (a
/// nullable optional key, where `null` and absent differ) and on `Option<T>` whose `T` itself
/// accepts `null` (such as a cell value).
pub(crate) fn present<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

/// Declares a string enum with a fixed wire spelling per variant.
macro_rules! wire_enum {
    (
        $(#[$meta:meta])*
        pub enum $name:ident {
            $( $(#[$vmeta:meta])* $variant:ident = $wire:literal ),+ $(,)?
        }
    ) => {
        $(#[$meta])*
        #[non_exhaustive]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
        pub enum $name {
            $( $(#[$vmeta])* #[serde(rename = $wire)] $variant ),+
        }

        impl $name {
            /// The wire spelling.
            #[must_use]
            pub const fn as_str(self) -> &'static str {
                match self {
                    $( Self::$variant => $wire ),+
                }
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.as_str())
            }
        }
    };
}

pub(crate) use wire_enum;

/// Declares a serde `with` module for a field whose value must pass `$problem` (a closure
/// `|&T| -> Option<String>`) when serialized and when deserialized, so a broken value fails
/// closed both ways. `via` names the serializer to delegate to (default: `Serialize`).
macro_rules! checked_with {
    ($(#[$meta:meta])* mod $name:ident: $ty:ty = $problem:expr $(, via $via:path)?;) => {
        $(#[$meta])*
        pub(crate) mod $name {
            #[allow(unused_imports)]
            use super::*;

            fn problem(value: &$ty) -> Option<String> {
                let check: fn(&$ty) -> Option<String> = $problem;
                check(value)
            }

            pub(crate) fn serialize<S: serde::Serializer>(
                value: &$ty,
                serializer: S,
            ) -> Result<S::Ok, S::Error> {
                if let Some(problem) = problem(value) {
                    return Err(<S::Error as serde::ser::Error>::custom(problem));
                }
                $crate::serde_util::checked_with!(@ser value, serializer $(, $via)?)
            }

            pub(crate) fn deserialize<'de, D: serde::Deserializer<'de>>(
                deserializer: D,
            ) -> Result<$ty, D::Error> {
                let value = <$ty as serde::Deserialize>::deserialize(deserializer)?;
                match problem(&value) {
                    Some(problem) => Err(<D::Error as serde::de::Error>::custom(problem)),
                    None => Ok(value),
                }
            }
        }
    };
    (@ser $value:ident, $serializer:ident) => {
        serde::Serialize::serialize($value, $serializer)
    };
    (@ser $value:ident, $serializer:ident, $via:path) => {
        $via($value, $serializer)
    };
}

pub(crate) use checked_with;

/// The first item of `items` that appears twice (`uniqueItems`), as a problem.
pub(crate) fn duplicate(what: &str, items: &[String]) -> Option<String> {
    items.iter().enumerate().find_map(|(i, item)| {
        items[..i].contains(item).then(|| {
            format!(
                "{what} lists `{}` twice (items must be unique)",
                item.escape_debug()
            )
        })
    })
}

/// Whether `text` has `min..=max` characters (JSON Schema `minLength` / `maxLength`).
pub(crate) fn chars_between(text: &str, min: usize, max: usize) -> bool {
    (min..=max).contains(&text.chars().count())
}
