//! `#[derive(JwtClaims)]` expansion.

use proc_macro2::{Span, TokenStream};
use quote::quote;
use syn::{
    Data, DeriveInput, Error, Fields, Ident, LitInt, LitStr, Result, Token, bracketed,
    meta::ParseNestedMeta, punctuated::Punctuated,
};

/// Registered claims `jsonwebtoken` enforces in `required_spec_claims`; it
/// silently skips every other name, so listing one is a no-op worth rejecting.
const SPEC_CLAIMS: [&str; 5] = ["exp", "nbf", "aud", "iss", "sub"];

/// `Algorithm` variants, matched by their JWT `alg` name.
const ALGORITHMS: [&str; 12] = [
    "HS256", "HS384", "HS512", "ES256", "ES384", "RS256", "RS384", "RS512", "PS256", "PS384",
    "PS512", "EdDSA",
];

/// Resolves an `alg` literal to its `Algorithm` variant.
fn algorithm_variant(lit: &LitStr) -> Result<Ident> {
    let name = lit.value();
    if ALGORITHMS.contains(&name.as_str()) {
        return Ok(Ident::new(&name, lit.span()));
    }
    Err(Error::new_spanned(
        lit,
        format!(
            "unknown JWT algorithm `{name}`; expected one of {}",
            ALGORITHMS.join(", ")
        ),
    ))
}

/// Parses `require = ["exp", "sub"]`.
fn parse_require(meta: &ParseNestedMeta) -> Result<Vec<LitStr>> {
    let value = meta.value()?;
    let content;
    bracketed!(content in value);
    let listed = Punctuated::<LitStr, Token![,]>::parse_terminated(&content)?;

    let mut claims: Vec<LitStr> = Vec::new();
    for claim in listed {
        let name = claim.value();
        if !SPEC_CLAIMS.contains(&name.as_str()) {
            return Err(Error::new_spanned(
                &claim,
                format!(
                    "`{name}` is not a registered claim, so jsonwebtoken would ignore it; \
                     expected one of {}. A non-Option field is already required by serde.",
                    SPEC_CLAIMS.join(", ")
                ),
            ));
        }
        if claims.iter().any(|seen| seen.value() == name) {
            return Err(Error::new_spanned(
                &claim,
                format!("duplicate required claim `{name}`"),
            ));
        }
        claims.push(claim);
    }
    Ok(claims)
}

/// Parsed `#[jwt(...)]` contents.
struct Args {
    algorithm: Ident,
    require: Vec<LitStr>,
    leeway: u64,
}

/// Reads the one `#[jwt(...)]` attribute off the type. Defaults mirror the JWT
/// spec minimum (`exp` required) but drop jsonwebtoken's 60s skew allowance.
fn parse_args(input: &DeriveInput) -> Result<Args> {
    let mut jwt_attr = None;
    for attr in &input.attrs {
        if !attr.path().is_ident("jwt") {
            continue;
        }
        if jwt_attr.is_some() {
            return Err(Error::new_spanned(
                attr,
                "duplicate `#[jwt(...)]` attribute",
            ));
        }
        jwt_attr = Some(attr);
    }
    let Some(attr) = jwt_attr else {
        return Err(Error::new_spanned(
            &input.ident,
            "missing `#[jwt(alg = \"...\")]` attribute",
        ));
    };

    let mut algorithm = None;
    let mut require = None;
    let mut leeway = None;
    attr.parse_nested_meta(|meta| {
        if meta.path.is_ident("alg") {
            if algorithm.is_some() {
                return Err(meta.error("duplicate `alg`"));
            }
            algorithm = Some(algorithm_variant(&meta.value()?.parse::<LitStr>()?)?);
        } else if meta.path.is_ident("require") {
            if require.is_some() {
                return Err(meta.error("duplicate `require`"));
            }
            require = Some(parse_require(&meta)?);
        } else if meta.path.is_ident("leeway") {
            if leeway.is_some() {
                return Err(meta.error("duplicate `leeway`"));
            }
            leeway = Some(meta.value()?.parse::<LitInt>()?.base10_parse::<u64>()?);
        } else {
            return Err(meta.error("unknown `jwt` option; expected `alg`, `require`, or `leeway`"));
        }
        Ok(())
    })?;

    let Some(algorithm) = algorithm else {
        return Err(Error::new_spanned(
            attr,
            "`#[jwt(...)]` needs `alg = \"...\"`",
        ));
    };
    Ok(Args {
        algorithm,
        require: require.unwrap_or_else(|| vec![LitStr::new("exp", Span::call_site())]),
        leeway: leeway.unwrap_or(0),
    })
}

/// Claims serialize to a JSON object and decode into a concrete owned type.
fn check_shape(input: &DeriveInput) -> Result<()> {
    let Data::Struct(data) = &input.data else {
        return Err(Error::new_spanned(
            &input.ident,
            "`JwtClaims` expects a struct",
        ));
    };
    if !matches!(data.fields, Fields::Named(_)) {
        return Err(Error::new_spanned(
            &input.ident,
            "`JwtClaims` expects named fields; claims serialize to a JSON object",
        ));
    }
    if let Some(param) = input.generics.params.first() {
        return Err(Error::new_spanned(
            param,
            "`JwtClaims` expects a concrete type; decoding needs `DeserializeOwned`",
        ));
    }
    Ok(())
}

/// Emits the inherent JWT surface. Signing and verification both read the same
/// pinned algorithm, so the two cannot drift apart.
pub fn expand(input: &DeriveInput) -> Result<TokenStream> {
    check_shape(input)?;
    let args = parse_args(input)?;

    let claims = &input.ident;
    let algorithm = &args.algorithm;
    let require = args.require.iter();
    let leeway = args.leeway;

    Ok(quote! {
        impl #claims {
            /// The only algorithm this type is signed or verified under.
            pub const JWT_ALGORITHM: ::jsonwebtoken::Algorithm =
                ::jsonwebtoken::Algorithm::#algorithm;

            /// Signing header, pinned to [`Self::JWT_ALGORITHM`].
            pub fn jwt_header() -> ::jsonwebtoken::Header {
                ::jsonwebtoken::Header::new(Self::JWT_ALGORITHM)
            }

            /// Verification rules: the pinned algorithm alone, the configured
            /// clock leeway, and the listed registered claims.
            pub fn jwt_validation() -> ::jsonwebtoken::Validation {
                let mut validation = ::jsonwebtoken::Validation::new(Self::JWT_ALGORITHM);
                validation.leeway = #leeway;
                validation.required_spec_claims = [#(#require),*]
                    .into_iter()
                    .map(::std::string::String::from)
                    .collect();
                validation
            }

            /// Signs `self` with `key`.
            pub fn jwt_encode(
                &self,
                key: &::jsonwebtoken::EncodingKey,
            ) -> ::std::result::Result<::std::string::String, ::jsonwebtoken::errors::Error> {
                ::jsonwebtoken::encode(&Self::jwt_header(), self, key)
            }

            /// Checks signature and `validation`, then returns the claims.
            pub fn jwt_decode(
                token: &str,
                key: &::jsonwebtoken::DecodingKey,
                validation: &::jsonwebtoken::Validation,
            ) -> ::std::result::Result<Self, ::jsonwebtoken::errors::Error> {
                ::jsonwebtoken::decode::<Self>(token, key, validation).map(|data| data.claims)
            }
        }
    })
}
