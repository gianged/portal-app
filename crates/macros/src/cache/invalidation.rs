//! `#[derive(CacheInvalidation)]` expansion.

use proc_macro2::TokenStream;
use quote::quote;
use syn::{Attribute, Data, DataEnum, DeriveInput, Error, Fields, Ident, Path, Result};

/// One `Projection = field` pair inside `#[invalidate(...)]`.
struct Target {
    projection: Path,
    field: Ident,
}

/// Printable form of a path, for duplicate detection.
fn path_name(path: &Path) -> String {
    quote!(#path).to_string()
}

/// Parses `#[invalidate(CachedUser = user_id, CachedGroup = group_id)]`.
fn parse_targets(attr: &Attribute) -> Result<Vec<Target>> {
    let mut targets: Vec<Target> = Vec::new();
    attr.parse_nested_meta(|meta| {
        let projection = meta.path.clone();
        if targets
            .iter()
            .any(|seen| path_name(&seen.projection) == path_name(&projection))
        {
            return Err(meta.error("duplicate projection in `#[invalidate(...)]`"));
        }
        let field = meta.value()?.parse::<Ident>()?;
        targets.push(Target { projection, field });
        Ok(())
    })?;

    if targets.is_empty() {
        return Err(Error::new_spanned(
            attr,
            "`#[invalidate(...)]` needs at least one `Projection = field` pair",
        ));
    }
    Ok(targets)
}

/// The single `#[invalidate(...)]` on `attrs`, if present.
fn invalidate_attr(attrs: &[Attribute]) -> Result<Option<&Attribute>> {
    let mut found = None;
    for attr in attrs {
        if !attr.path().is_ident("invalidate") {
            continue;
        }
        if found.is_some() {
            return Err(Error::new_spanned(
                attr,
                "duplicate `#[invalidate(...)]` attribute",
            ));
        }
        found = Some(attr);
    }
    Ok(found)
}

/// Rejects an id the container does not have. Rustc would catch it too, but on
/// the generated pattern rather than on the attribute that is wrong.
fn check_fields(targets: &[Target], fields: &Fields, owner: &Ident) -> Result<()> {
    let Fields::Named(named) = fields else {
        return Err(Error::new_spanned(
            owner,
            "`#[invalidate(...)]` needs named fields to read the id from",
        ));
    };
    for target in targets {
        if !named
            .named
            .iter()
            .any(|field| field.ident.as_ref() == Some(&target.field))
        {
            let field = &target.field;
            return Err(Error::new_spanned(
                field,
                format!("`{owner}` has no field `{field}`"),
            ));
        }
    }
    Ok(())
}

/// `key_of` calls for `targets`, reading each id through `bind`. The projection
/// is named by type, so a stale name is a missing type and a crossed id is a
/// mismatched `Cacheable::Key`.
fn key_calls(targets: &[Target], bind: impl Fn(&Ident) -> TokenStream) -> Vec<TokenStream> {
    targets
        .iter()
        .map(|target| {
            let projection = &target.projection;
            let id = bind(&target.field);
            quote! {
                <#projection as ::application::cache::Cacheable>::key_of(#id)
            }
        })
        .collect()
}

/// Distinct fields the arm has to bind; two projections may share one id.
fn bindings(targets: &[Target]) -> Vec<&Ident> {
    let mut bound: Vec<&Ident> = Vec::new();
    for target in targets {
        if !bound.contains(&&target.field) {
            bound.push(&target.field);
        }
    }
    bound
}

/// One arm per annotated variant. The catch-all is emitted only when some
/// variant is unannotated, so an exhaustive enum stays warning-free.
fn expand_enum(data: &DataEnum, owner: &Ident) -> Result<TokenStream> {
    let mut arms = Vec::new();
    for variant in &data.variants {
        let Some(attr) = invalidate_attr(&variant.attrs)? else {
            continue;
        };
        let targets = parse_targets(attr)?;
        check_fields(&targets, &variant.fields, &variant.ident)?;

        let name = &variant.ident;
        let bound = bindings(&targets);
        let keys = key_calls(&targets, |field| quote!(#field));
        arms.push(quote! {
            Self::#name { #(#bound,)* .. } => ::std::vec![#(#keys),*],
        });
    }

    if arms.is_empty() {
        return Err(Error::new_spanned(
            owner,
            "no `#[invalidate(...)]` on any variant; the impl would drop nothing",
        ));
    }
    let fallback = if arms.len() == data.variants.len() {
        quote!()
    } else {
        quote!(_ => ::std::vec::Vec::new(),)
    };
    Ok(quote! {
        match self {
            #(#arms)*
            #fallback
        }
    })
}

/// A single-event struct: ids come straight off `self`.
fn expand_struct(input: &DeriveInput, fields: &Fields) -> Result<TokenStream> {
    let Some(attr) = invalidate_attr(&input.attrs)? else {
        return Err(Error::new_spanned(
            &input.ident,
            "missing `#[invalidate(...)]` attribute",
        ));
    };
    let targets = parse_targets(attr)?;
    check_fields(&targets, fields, &input.ident)?;

    let keys = key_calls(&targets, |field| quote!(&self.#field));
    Ok(quote! { ::std::vec![#(#keys),*] })
}

/// Emits the `CacheInvalidation` impl over an event enum or a single event
/// struct.
pub fn expand(input: &DeriveInput) -> Result<TokenStream> {
    if let Some(param) = input.generics.params.first() {
        return Err(Error::new_spanned(
            param,
            "`CacheInvalidation` expects a concrete type",
        ));
    }

    let body = match &input.data {
        Data::Enum(data) => expand_enum(data, &input.ident)?,
        Data::Struct(data) => expand_struct(input, &data.fields)?,
        Data::Union(_) => {
            return Err(Error::new_spanned(
                &input.ident,
                "`CacheInvalidation` expects an enum or a struct",
            ));
        }
    };

    let event = &input.ident;
    Ok(quote! {
        impl ::application::cache::CacheInvalidation for #event {
            fn invalidation_keys(&self) -> ::std::vec::Vec<::std::string::String> {
                #body
            }
        }
    })
}
