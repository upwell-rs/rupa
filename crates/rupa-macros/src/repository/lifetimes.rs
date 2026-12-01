//! The one lifetime, `'rupa`, of an async repository method: every elided
//! input lifetime becomes `'rupa`, and every named one outlives it, so the
//! returned `RepoFuture<'rupa, ..>` may hold the receiver and the arguments.

use proc_macro2::Span;
use syn::punctuated::Punctuated;
use syn::token::Plus;
use syn::{
    FnArg, GenericArgument, GenericParam, Lifetime, LifetimeParam, Path, PathArguments, Signature,
    Type, TypeParamBound,
};

/// `'rupa`, the lifetime of the future an async repository method returns.
pub fn rupa() -> Lifetime {
    Lifetime::new("'rupa", Span::call_site())
}

/// Declares `'rupa` first on `sig`, ties every elided input lifetime to it,
/// and bounds every named lifetime by it (`'x: 'rupa`). Query methods have no
/// type or const parameters: `generic::refuse` turns them away.
///
/// Lifetimes inside `fn` pointer types and `Fn(..)` bounds belong to those
/// types, so they are left alone.
pub fn unify(sig: &mut Signature) {
    let rupa = rupa();

    for input in &mut sig.inputs {
        match input {
            FnArg::Receiver(r) => {
                if let Some((_, lifetime)) = &mut r.reference {
                    elided(lifetime, &rupa);
                }

                ty(&mut r.ty, &rupa);
            }
            FnArg::Typed(t) => ty(&mut t.ty, &rupa),
        }
    }

    for lifetime in sig.generics.lifetimes_mut() {
        lifetime.bounds.push(rupa.clone());
    }

    sig.generics
        .params
        .insert(0, GenericParam::Lifetime(LifetimeParam::new(rupa)));
}

/// `'rupa` for an elided or `'_` lifetime.
fn elided(lifetime: &mut Option<Lifetime>, rupa: &Lifetime) {
    match lifetime {
        None => *lifetime = Some(rupa.clone()),
        Some(l) => anonymous(l, rupa),
    }
}

/// `'rupa` for `'_`.
fn anonymous(lifetime: &mut Lifetime, rupa: &Lifetime) {
    if lifetime.ident == "_" {
        *lifetime = rupa.clone();
    }
}

fn ty(t: &mut Type, rupa: &Lifetime) {
    match t {
        Type::Reference(r) => {
            elided(&mut r.lifetime, rupa);
            ty(&mut r.elem, rupa);
        }
        Type::Path(p) => {
            if let Some(q) = &mut p.qself {
                ty(&mut q.ty, rupa);
            }

            path(&mut p.path, rupa);
        }
        Type::Array(a) => ty(&mut a.elem, rupa),
        Type::Slice(s) => ty(&mut s.elem, rupa),
        Type::Paren(p) => ty(&mut p.elem, rupa),
        Type::Group(g) => ty(&mut g.elem, rupa),
        Type::Ptr(p) => ty(&mut p.elem, rupa),
        Type::Tuple(t) => t.elems.iter_mut().for_each(|e| ty(e, rupa)),
        Type::TraitObject(o) => bounds(&mut o.bounds, rupa),
        _ => {}
    }
}

/// The `'_` and type arguments of a path's `<..>` segments; `Fn(..)`
/// arguments keep their own lifetimes.
fn path(p: &mut Path, rupa: &Lifetime) {
    for segment in &mut p.segments {
        let PathArguments::AngleBracketed(args) = &mut segment.arguments else {
            continue;
        };

        for arg in &mut args.args {
            match arg {
                GenericArgument::Lifetime(l) => anonymous(l, rupa),
                GenericArgument::Type(t) => ty(t, rupa),
                GenericArgument::AssocType(a) => ty(&mut a.ty, rupa),
                _ => {}
            }
        }
    }
}

fn bounds(bounds: &mut Punctuated<TypeParamBound, Plus>, rupa: &Lifetime) {
    for bound in bounds {
        match bound {
            TypeParamBound::Lifetime(l) => anonymous(l, rupa),
            TypeParamBound::Trait(t) => path(&mut t.path, rupa),
            _ => {}
        }
    }
}
