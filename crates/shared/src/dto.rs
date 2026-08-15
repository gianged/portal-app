//! Wire shapes, one module per feature area.
//!
//! Naming splits by direction: `*Request` types are what the browser sends,
//! `*Dto` types are what the server returns. Timestamps are RFC 3339 strings,
//! IDs are `#[serde(transparent)]` newtypes over a bare UUID (see [`ids`]), and
//! every wire enum serialises `snake_case`.
//!
//! These types are duplicated from `domain` on purpose: `shared` compiles to
//! wasm and cannot depend on it, and the projection functions in `server::dto`
//! are the single place the two representations meet.

pub mod announcement;
pub mod audit;
pub mod chat;
pub mod comment;
pub mod common;
pub mod daily_report;
pub mod day_off;
pub mod ext;
pub mod flex_hours;
pub mod group;
pub mod health;
pub mod holiday;
pub mod ids;
pub mod leave_balance;
pub mod notification;
pub mod overtime;
pub mod policy;
pub mod project;
pub mod report;
pub mod request;
pub mod service_account;
pub mod ticket;
pub mod user;
pub mod ws;

/// Declares a `snake_case` wire enum together with the quad every select-backed
/// enum needs: `ALL`, `label`, `as_str`, `from_wire`, plus a round-trip test
/// pinning the wire tokens to serde's rename.
///
/// A variant line reads `Variant => "wire_token" | "Human label"`, so one edit
/// reaches the enum, `ALL`, both maps, and the test at once.
///
/// ```ignore
/// wire_enum! {
///     /// Mirrors `domain::model::GroupKind`.
///     GroupKind {
///         Standard => "standard" | "Standard",
///         It => "it" | "IT",
///     }
/// }
/// ```
macro_rules! wire_enum {
    (
        $(#[doc = $doc:literal])*
        $name:ident {
            $($variant:ident => $wire:literal | $label:literal),+ $(,)?
        }
    ) => {
        $(#[doc = $doc])*
        #[derive(
            Debug, Clone, Copy, PartialEq, Eq, Hash, ::serde::Serialize, ::serde::Deserialize,
        )]
        #[serde(rename_all = "snake_case")]
        pub enum $name {
            $($variant,)+
        }

        impl $name {
            /// Every variant in declaration order, for building select options.
            pub const ALL: [Self; [$($wire),+].len()] = [$(Self::$variant),+];

            #[must_use]
            pub fn label(self) -> &'static str {
                match self {
                    $(Self::$variant => $label,)+
                }
            }

            /// Canonical wire string (the serde `snake_case` tag).
            #[must_use]
            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $wire,)+
                }
            }

            /// Parses a wire string produced by [`Self::as_str`].
            #[must_use]
            pub fn from_wire(s: &str) -> Option<Self> {
                Self::ALL.into_iter().find(|v| v.as_str() == s)
            }
        }

        #[cfg(test)]
        #[test]
        #[allow(non_snake_case)]
        fn $name() {
            for variant in $name::ALL {
                assert_eq!(
                    serde_json::to_string(&variant).unwrap(),
                    format!("\"{}\"", variant.as_str())
                );
                assert_eq!($name::from_wire(variant.as_str()), Some(variant));
            }
        }
    };
}

pub(crate) use wire_enum;
