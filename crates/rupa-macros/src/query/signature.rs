//! The declared signature: parameters and the result shape.

use super::{Count, QueryAttr};
use proc_macro2::Span;
use syn::spanned::Spanned;
use syn::{FnArg, GenericArgument, Ident, Pat, PathArguments, ReturnType, Type, TypeParamBound};

/// What the declared result type asks for.
pub(crate) enum Shape {
    /// `Vec<T>`, `Option<T>`, `T`, `CursorPage<T>`, `Paged<T>`: rows of
    /// entity `T`.
    Rows {
        entity: Box<Type>,
    },
    Bool,
    U64,
}

pub(crate) fn single_generic<'a>(ty: &'a Type, name: &str) -> Option<&'a Type> {
    let Type::Path(p) = ty else { return None };
    let last = p.path.segments.last()?;
    if last.ident != name {
        return None;
    }

    let syn::PathArguments::AngleBracketed(a) = &last.arguments else {
        return None;
    };
    match (a.args.len(), a.args.first()?) {
        (1, syn::GenericArgument::Type(t)) => Some(t),
        _ => None,
    }
}

pub(crate) fn is_ident(ty: &Type, name: &str) -> bool {
    matches!(ty, Type::Path(p) if p.qself.is_none() && p.path.is_ident(name))
}

pub(crate) fn shape_of(ret: &Type) -> Shape {
    if is_ident(ret, "bool") {
        Shape::Bool
    } else if is_ident(ret, "u64") {
        Shape::U64
    } else {
        let entity = single_generic(ret, "Vec")
            .or_else(|| single_generic(ret, "Option"))
            .or_else(|| single_generic(ret, "CursorPage"))
            .or_else(|| single_generic(ret, "Paged"))
            .unwrap_or(ret)
            .clone();
        Shape::Rows {
            entity: Box::new(entity),
        }
    }
}

/// How a streamed result is read: the trait its `impl` names.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reader {
    /// `impl Iterator`: read by a sync connection.
    Iterator,
    /// `impl Stream`: read by an async connection.
    Stream,
}

impl Reader {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Reader::Iterator => "Iterator",
            Reader::Stream => "Stream",
        }
    }
}

/// How a streamed result's items group its rows.
pub(crate) enum Grouping {
    /// `T`: one row per item.
    Row,
    /// `Vec<T>`: batches of a size given at run time, `batches = ..`.
    Runtime,
    /// `Batch<N, T>`: batches of `N` rows.
    Fixed(Box<GenericArgument>),
}

/// A streamed result: `impl Iterator<Item = X>` or `impl Stream<Item = X>`.
pub(crate) struct Streamed {
    pub grouping: Grouping,
    /// The row type the items hold.
    pub entity: Type,
    /// The span of the declared item type.
    pub span: Span,
}

/// `impl Iterator<Item = X>` or `impl Stream<Item = X>`: the reader and `X`.
/// Other bounds (`Send`, lifetimes, `use<..>`) are allowed and ignored.
pub(crate) fn streamed_return(ty: &Type) -> Option<(Reader, &Type)> {
    let Type::ImplTrait(imp) = ty else {
        return None;
    };

    imp.bounds.iter().find_map(|bound| {
        let TypeParamBound::Trait(t) = bound else {
            return None;
        };
        let last = t.path.segments.last()?;
        let reader = if last.ident == "Iterator" {
            Reader::Iterator
        } else if last.ident == "Stream" {
            Reader::Stream
        } else {
            return None;
        };
        let PathArguments::AngleBracketed(args) = &last.arguments else {
            return None;
        };

        args.args.iter().find_map(|arg| match arg {
            GenericArgument::AssocType(a) if a.ident == "Item" => Some((reader, &a.ty)),
            _ => None,
        })
    })
}

impl Streamed {
    /// Reads `item`: `Vec<T>`, `Batch<N, T>` or `T`.
    pub(crate) fn new(item: &Type) -> Self {
        let (grouping, entity) = if let Some(t) = single_generic(item, "Vec") {
            (Grouping::Runtime, t.clone())
        } else if let Some((n, t)) = batch_args(item) {
            (Grouping::Fixed(Box::new(n.clone())), t.clone())
        } else {
            (Grouping::Row, item.clone())
        };

        Streamed {
            grouping,
            entity,
            span: item.span(),
        }
    }
}

/// `Batch<N, T>`: `N` and `T`.
fn batch_args(ty: &Type) -> Option<(&GenericArgument, &Type)> {
    let Type::Path(p) = ty else { return None };
    let last = p.path.segments.last()?;
    if last.ident != "Batch" {
        return None;
    }

    let PathArguments::AngleBracketed(a) = &last.arguments else {
        return None;
    };
    match (a.args.len(), a.args.first()?, a.args.last()?) {
        (2, n, GenericArgument::Type(t)) => Some((n, t)),
        _ => None,
    }
}

/// A declared query function: its parameters and result type.
pub struct Signature {
    pub params: Vec<(Ident, Type)>,
    /// `R` of `Query<R>`; `Vec<T>` for a streamed result, which the query is
    /// built as first.
    pub result: Type,
    pub result_span: Span,
    /// The streamed result, when the function returns one.
    pub streamed: Option<Streamed>,
    /// The parameter `batches = $p` names: used outside the statement.
    pub batches: Option<Ident>,
    /// Whether the statement is built once: each `$param` is then a
    /// `Placeholder` of its slot, its position among `params`.
    pub slots: bool,
}

impl Signature {
    /// Reads parameters and the result type. `-> R` and `-> Query<R>` both
    /// mean `Query<R>`. A receiver is skipped (repository methods have one).
    /// `attr` names the parameter, if any, that sizes streamed batches.
    pub fn from_sig(sig: &syn::Signature, attr: &QueryAttr) -> syn::Result<Self> {
        let mut params = Vec::new();
        for arg in &sig.inputs {
            match arg {
                FnArg::Receiver(_) => {}
                FnArg::Typed(pt) => match &*pt.pat {
                    Pat::Ident(pi) => params.push((pi.ident.clone(), (*pt.ty).clone())),
                    other => {
                        return Err(syn::Error::new_spanned(
                            other,
                            "query parameters must be plain names",
                        ));
                    }
                },
            }
        }

        let ReturnType::Type(_, ret) = &sig.output else {
            return Err(syn::Error::new_spanned(
                sig,
                "a query must declare its result type: `Vec<T>`, `Option<T>`, `T`, `bool` or `u64`",
            ));
        };
        let result = single_generic(ret, "Query").unwrap_or(ret);
        let mut signature = Signature {
            result_span: ret.span(),
            params,
            result: result.clone(),
            streamed: None,
            batches: match &attr.batches {
                Some((Count::Param(p), _)) => Some(p.clone()),
                _ => None,
            },
            slots: false,
        };
        if let Some((_, item)) = streamed_return(result) {
            signature.stream(item);
        }

        Ok(signature)
    }

    /// Makes the result a streamed one, of items `item`: the query is built
    /// as `Vec<T>` of the items' row type `T`.
    pub(crate) fn stream(&mut self, item: &Type) {
        let streamed = Streamed::new(item);
        let entity = &streamed.entity;

        self.result = syn::parse_quote!(Vec<#entity>);
        self.streamed = Some(streamed);
    }
}
