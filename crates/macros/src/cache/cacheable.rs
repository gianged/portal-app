//! `#[derive(Cacheable)]` expansion.

use proc_macro2::TokenStream;
use quote::quote;
use syn::{Data, DeriveInput, Error, Fields, LitStr, Path, Result};

use crate::cache::ttl;

/// Parsed `#[cache(...)]` contents.
struct Args {
    key: Path,
    ttl_secs: u64,
    namespace: String,
}

/// Reads the one `#[cache(...)]` attribute. `namespace` defaults to the type
/// name, so leaving it out cannot produce a collision.
fn parse_args(input: &DeriveInput) -> Result<Args> {
    let mut cache_attr = None;
    for attr in &input.attrs {
        if !attr.path().is_ident("cache") {
            continue;
        }
        if cache_attr.is_some() {
            return Err(Error::new_spanned(
                attr,
                "duplicate `#[cache(...)]` attribute",
            ));
        }
        cache_attr = Some(attr);
    }
    let Some(attr) = cache_attr else {
        return Err(Error::new_spanned(
            &input.ident,
            "missing `#[cache(key = ..., ttl = \"...\")]` attribute",
        ));
    };

    let mut key = None;
    let mut ttl_secs = None;
    let mut namespace = None;
    attr.parse_nested_meta(|meta| {
        if meta.path.is_ident("key") {
            if key.is_some() {
                return Err(meta.error("duplicate `key`"));
            }
            key = Some(meta.value()?.parse::<Path>()?);
        } else if meta.path.is_ident("ttl") {
            if ttl_secs.is_some() {
                return Err(meta.error("duplicate `ttl`"));
            }
            ttl_secs = Some(ttl::parse(&meta.value()?.parse::<LitStr>()?)?);
        } else if meta.path.is_ident("namespace") {
            if namespace.is_some() {
                return Err(meta.error("duplicate `namespace`"));
            }
            namespace = Some(meta.value()?.parse::<LitStr>()?.value());
        } else {
            return Err(meta.error("unknown `cache` option; expected `key`, `ttl`, or `namespace`"));
        }
        Ok(())
    })?;

    let Some(key) = key else {
        return Err(Error::new_spanned(
            attr,
            "`#[cache(...)]` needs `key = ...`",
        ));
    };
    let Some(ttl_secs) = ttl_secs else {
        return Err(Error::new_spanned(
            attr,
            "`#[cache(...)]` needs `ttl = \"...\"`",
        ));
    };
    Ok(Args {
        key,
        ttl_secs,
        namespace: namespace.unwrap_or_else(|| input.ident.to_string()),
    })
}

/// A cached projection round-trips through JSON as a concrete object.
fn check_shape(input: &DeriveInput) -> Result<()> {
    let Data::Struct(data) = &input.data else {
        return Err(Error::new_spanned(
            &input.ident,
            "`Cacheable` expects a struct; cache a projection, not an enum",
        ));
    };
    if !matches!(data.fields, Fields::Named(_)) {
        return Err(Error::new_spanned(
            &input.ident,
            "`Cacheable` expects named fields; a projection serialises to a JSON object",
        ));
    }
    if let Some(param) = input.generics.params.first() {
        return Err(Error::new_spanned(
            param,
            "`Cacheable` expects a concrete type; caching needs `DeserializeOwned`",
        ));
    }
    Ok(())
}

/// Emits the `Cacheable` impl. `key_of` comes from the trait default, so the
/// key format stays in one place.
pub fn expand(input: &DeriveInput) -> Result<TokenStream> {
    check_shape(input)?;
    let args = parse_args(input)?;

    let projection = &input.ident;
    let key = &args.key;
    let namespace = &args.namespace;
    let ttl_secs = args.ttl_secs;

    Ok(quote! {
        impl ::application::cache::Cacheable for #projection {
            type Key = #key;

            const NAMESPACE: &'static str = #namespace;

            const TTL: ::std::time::Duration = ::std::time::Duration::from_secs(#ttl_secs);
        }
    })
}
