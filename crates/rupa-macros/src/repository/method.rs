//! [`Method`]: one `#[query]` method of the trait, read from it and checked
//! against the others.

use syn::{FnArg, ItemTrait, ReturnType, TraitItem, TraitItemFn, Type};

use crate::query::{QueryAttr, Reader};

use super::mode::Mode;
use super::streamed;

/// One `#[query]` method of the trait.
pub(super) struct Method {
    pub(super) item: TraitItemFn,
    pub(super) attr: QueryAttr,
    pub(super) is_async: bool,
    /// How a streamed method's result is read; `None` for the rest.
    pub(super) stream: Option<Reader>,
    /// `R` and `E` of `Result<R, E>`: of the items, for a streamed method.
    pub(super) ok: Type,
    pub(super) err: Type,
    /// `O` of a streamed method's `Result<impl Iterator<..>, O>` or
    /// `Result<impl Stream<..>, O>`: what calling or awaiting it fails with
    /// when the result can't be opened.
    pub(super) opens: Option<Type>,
}

/// `R` and `E` of a `Result<R, E>` type.
pub(crate) fn result_parts(ty: &Type) -> Option<(Type, Type)> {
    let Type::Path(p) = ty else { return None };
    let last = p.path.segments.last()?;

    if last.ident != "Result" {
        return None;
    }

    let syn::PathArguments::AngleBracketed(args) = &last.arguments else {
        return None;
    };
    let mut types = args.args.iter().filter_map(|a| match a {
        syn::GenericArgument::Type(t) => Some(t.clone()),
        _ => None,
    });

    match (types.next(), types.next(), types.next()) {
        (Some(ok), Some(err), None) => Some((ok, err)),
        _ => None,
    }
}

/// The `#[query]` method `f`, with its attribute removed from the trait.
/// `None` for a method with a default body and no `#[query]`.
fn take_method(f: &mut TraitItemFn) -> syn::Result<Option<Method>> {
    let Some(pos) = f.attrs.iter().position(|a| a.path().is_ident("query")) else {
        if f.default.is_none() {
            return Err(syn::Error::new_spanned(
                &f.sig,
                "a repository method needs `#[query(..)]`, or a default body",
            ));
        }

        return Ok(None);
    };
    let attr: QueryAttr = f.attrs.remove(pos).parse_args()?;

    if let Some(krate) = &attr.krate {
        return Err(syn::Error::new_spanned(
            krate,
            "a repository method uses its repository's crate root; write `#[repository(crate = path)]`",
        ));
    }

    if f.default.is_some() {
        return Err(syn::Error::new_spanned(
            &f.sig,
            "a `#[query]` method must not have a body",
        ));
    }

    match f.sig.inputs.first() {
        Some(FnArg::Receiver(r)) if r.reference.is_some() && r.mutability.is_none() => {}
        _ => {
            return Err(syn::Error::new_spanned(
                &f.sig,
                "a repository query method takes `&self`; the repository holds its connection",
            ));
        }
    }
    let ReturnType::Type(_, ret) = &f.sig.output else {
        return Err(syn::Error::new_spanned(
            &f.sig,
            "a repository method returns `Result<R, E>`",
        ));
    };

    if let Some(streamed::Parts {
        reader,
        ok,
        err,
        opens,
    }) = streamed::parts(f, ret)?
    {
        return Ok(Some(Method {
            is_async: f.sig.asyncness.is_some(),
            stream: Some(reader),
            ok,
            err,
            opens,
            attr,
            item: f.clone(),
        }));
    }

    let (ok, err) = result_parts(ret).ok_or_else(|| {
        syn::Error::new_spanned(
            ret,
            "a repository method returns `Result<R, E>`, with `E: From<executor error>` (e.g. `rupa::DatabaseError`)",
        )
    })?;

    Ok(Some(Method {
        is_async: f.sig.asyncness.is_some(),
        stream: None,
        ok,
        err,
        opens: None,
        attr,
        item: f.clone(),
    }))
}

/// Every `#[query]` method of `tr`, stripping their attributes.
pub(super) fn collect_methods(tr: &mut ItemTrait) -> syn::Result<Vec<Method>> {
    let mut methods = Vec::new();

    for it in &mut tr.items {
        let TraitItem::Fn(f) = it else { continue };

        methods.extend(take_method(f)?);
    }

    Ok(methods)
}

/// Rejects plain `fn` methods without the `sync` feature, async methods
/// without the `async` feature, and a plain `fn` beside an `async fn`: an
/// async repository never blocks. A streamed method may be a plain `fn`
/// in either mode (`streamed::check_reader` checks its reader).
pub(super) fn check_methods(ident: &syn::Ident, methods: &[Method], mode: Mode) -> syn::Result<()> {
    if mode == Mode::Sync {
        if !cfg!(feature = "sync") {
            return Err(syn::Error::new_spanned(
                ident,
                "plain fn repositories need rupa's `sync` feature",
            ));
        }

        return Ok(());
    }

    if !cfg!(feature = "async") {
        let span = methods
            .iter()
            .find_map(|m| m.item.sig.asyncness.map(|a| a.span))
            .unwrap_or_else(|| ident.span());

        return Err(syn::Error::new(
            span,
            "async fn repositories need rupa's `async` feature",
        ));
    }

    match methods.iter().find(|m| !m.is_async && m.stream.is_none()) {
        Some(m) => Err(syn::Error::new_spanned(
            m.item.sig.fn_token,
            "an async repository takes only `async fn` methods: write `async fn`, \
             or make every method a plain `fn` for a sync repository over a sync connection",
        )),
        None => Ok(()),
    }
}

/// The names of `{Trait}Repo`'s own methods, which a query method would
/// collide with (or, on `tx`, the trait's provided method).
const RESERVED: [&str; 7] = [
    "new",
    "connection",
    "into_connection",
    "tx",
    "open_tx",
    "commit",
    "rollback",
];

/// Rejects a query method named like one of the repository type's own.
pub(super) fn check_reserved(trait_ident: &syn::Ident, methods: &[Method]) -> syn::Result<()> {
    let Some(name) = methods
        .iter()
        .map(|m| &m.item.sig.ident)
        .find(|name| RESERVED.iter().any(|r| *name == r))
    else {
        return Ok(());
    };

    Err(syn::Error::new_spanned(
        name,
        format!(
            "`{name}` is reserved: `{trait_ident}Repo` has its own `{name}`; rename this query method"
        ),
    ))
}
