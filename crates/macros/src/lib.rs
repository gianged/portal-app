//! Procedural macros for the portal workspace.
//!
//! Each derive here exists for the same reason: to move a rule from "remember
//! to do it" to "cannot be written wrong". None of them saves typing.
//!
//! # [`macro@JwtClaims`]
//!
//! Generates the signing header and the verification `Validation` from one
//! attribute, so a token cannot be signed under one algorithm and accepted
//! under another, and jsonwebtoken's 60-second clock-skew default cannot be
//! inherited by accident.
//!
//! ```ignore
//! #[derive(Serialize, Deserialize, JwtClaims)]
//! #[jwt(alg = "HS256", require = ["exp", "sub"], leeway = 0)]
//! struct Claims { sub: Uuid, iat: i64, exp: i64 }
//! ```
//!
//! | Option | Required | Default | Notes |
//! |---|---|---|---|
//! | `alg` | yes | - | one JWT algorithm name; pinned for both directions |
//! | `require` | no | `["exp"]` | registered claims only: `exp`, `nbf`, `aud`, `iss`, `sub` |
//! | `leeway` | no | `0` | seconds of clock skew allowed on `exp` / `nbf` |
//!
//! # [`macro@Cacheable`] and [`macro@CacheInvalidation`]
//!
//! Two derives rather than one, because they land on different types: the
//! projection being stored, and the event that makes it stale. They are linked
//! by type path, never by a namespace string, so rustc checks the join:
//! a stale name is a missing type, and an id of the wrong kind fails to match
//! `Cacheable::Key`.
//!
//! ```ignore
//! #[derive(Serialize, Deserialize, Cacheable)]
//! #[cache(key = UserId, ttl = "5m")]
//! struct CachedUser { id: UserId, full_name: String }
//!
//! #[derive(CacheInvalidation)]
//! enum DomainEvent {
//!     #[invalidate(CachedUser = user_id)]
//!     UserDeactivated { user_id: UserId },
//!     GroupCreated { group_id: GroupId },   // unannotated: drops nothing
//! }
//! ```
//!
//! | Option | Required | Default | Notes |
//! |---|---|---|---|
//! | `cache(key)` | yes | - | id type; becomes `Cacheable::Key` |
//! | `cache(ttl)` | yes | - | `"30s"`, `"5m"`, `"2h"`; non-zero |
//! | `cache(namespace)` | no | type name | key prefix |
//! | `invalidate(P = f)` | - | - | field `f` keys projection `P`; repeatable |
//!
//! The helper attribute names differ on purpose. Applying one derive without
//! the other leaves its attribute unresolved, which rustc reports along with
//! the derive that is missing.
//!
//! # Using the cache derives inside `application`
//!
//! Expansions path through `::application::cache`, so the crate that defines
//! the traits needs `extern crate self as application;` to name itself.

mod cache;
mod jwt;

use proc_macro::TokenStream;
use syn::{DeriveInput, Error, parse_macro_input};

/// Derives `Cacheable`: namespace, TTL, and the id type the key is built from.
#[proc_macro_derive(Cacheable, attributes(cache))]
pub fn derive_cacheable(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    cache::expand_cacheable(&input)
        .unwrap_or_else(Error::into_compile_error)
        .into()
}

/// Derives `CacheInvalidation`: the keys each state change makes stale.
#[proc_macro_derive(CacheInvalidation, attributes(invalidate))]
pub fn derive_cache_invalidation(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    cache::expand_invalidation(&input)
        .unwrap_or_else(Error::into_compile_error)
        .into()
}

/// Derives a pinned-algorithm JWT surface: `JWT_ALGORITHM`, `jwt_header`,
/// `jwt_validation`, `jwt_encode`, `jwt_decode`.
#[proc_macro_derive(JwtClaims, attributes(jwt))]
pub fn derive_jwt_claims(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    jwt::expand(&input)
        .unwrap_or_else(Error::into_compile_error)
        .into()
}
