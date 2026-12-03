//! `#[dsl::function]`: a dialect-aware SQL function usable from the typed
//! builder and from `#[query]`.
//!
//! ```ignore
//! #[dsl::function]                                  // runtime-checked
//! fn ilike(dialect: &dyn Dialect, s: Expr<String>, p: Expr<String>) -> Result<Expr<bool>, DslError> {
//!     match dialect.id() { .. }
//! }
//!
//! #[dsl::function(requires = JsonContainment, eval = eval_contains)]   // statically gated
//! fn json_contains(doc: Expr<serde_json::Value>, part: Expr<serde_json::Value>) -> Expr<bool> {
//!     Expr::raw_op("@>", doc, part)
//! }
//! ```
//!
//! The body is the function's *lowering*: it runs when a query is rendered,
//! with the target dialect, turning the call into SQL-level IR. Its
//! parameters are expressions (bound parameters when they carry data), so it
//! cannot interpolate values.
//!
//! A function may take type parameters, each with a default, to give back
//! a type that follows its inputs:
//!
//! ```ignore
//! #[dsl::function]
//! fn lower<T: Text = String>(s: Expr<T>) -> Expr<T> {
//!     Expr::call("lower", [s])
//! }
//! ```
//!
//! They type the builder only. Every instantiation shares one definition
//! (one lowering, one statement-cache and checksum identity), whose body
//! runs at the defaults: a lowering sees nodes, never Rust types.
//!
//! Generated, all under the function's name:
//! - `fn name<.., A0: IntoExpr<T0>, ..>(args: A0, ..) -> Expr<R, S>`: builds
//!   the (un-lowered) call, of scope `S` merged from its arguments' scopes, so
//!   a call over one table's columns stays an expression over that table. The
//!   body works with `Expr<T>` (unscoped) and does not change;
//! - `struct name {}`: a marker type (types and values live in separate
//!   namespaces, so `use path::name` imports both). It implements
//!   `DslAvailable<D>` for the dialects the function supports: every dialect,
//!   or those with the `requires` capabilities. `#[repository]` adds that
//!   bound to its implementation, so a statically gated function fails to
//!   compile against a dialect without the capability.

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::parse::Parser;
use syn::{
    FnArg, GenericArgument, GenericParam, Generics, Ident, ItemFn, LitStr, Pat, PathArguments,
    ReturnType, Type,
};

/// `Some(T)` if `ty` is `Name<T>` (last path segment `Name`).
fn generic_arg<'a>(ty: &'a Type, name: &str) -> Option<&'a Type> {
    let Type::Path(p) = ty else { return None };
    let last = p.path.segments.last()?;
    if last.ident != name {
        return None;
    }

    let PathArguments::AngleBracketed(a) = &last.arguments else {
        return None;
    };
    match a.args.first()? {
        GenericArgument::Type(t) => Some(t),
        _ => None,
    }
}

/// `generics` without their defaults, and the defaults, in order: the
/// builder is generic, and the one shared lowering runs at the defaults.
fn type_parameters(generics: &Generics) -> syn::Result<(Generics, Vec<Type>)> {
    let mut builder = generics.clone();
    let mut defaults = Vec::with_capacity(generics.params.len());

    for param in &mut builder.params {
        let GenericParam::Type(ty) = param else {
            return Err(syn::Error::new_spanned(
                param,
                "a DSL function's parameters are types with defaults, as in `T: Text = String`; \
                 it is lowered at render time with the target dialect as `&dyn Dialect`",
            ));
        };
        let Some(default) = ty.default.take() else {
            return Err(syn::Error::new_spanned(
                &*ty,
                "a DSL function's type parameter needs a default, as in `T: Text = String`: \
                 one lowering serves every instantiation and runs at the defaults; \
                 gate dialects statically with `requires = Capability`",
            ));
        };

        ty.eq_token = None;
        defaults.push(default);
    }

    Ok((builder, defaults))
}

fn is_dyn_dialect(ty: &Type) -> bool {
    let Type::Reference(r) = ty else { return false };
    matches!(&*r.elem, Type::TraitObject(t) if t.bounds.iter().any(|b| matches!(
        b, syn::TypeParamBound::Trait(tb) if tb.path.segments.last().is_some_and(|s| s.ident == "Dialect")
    )))
}

/// Parameters: optional leading `dialect: &dyn Dialect`, then `name: Expr<T>`.
///
/// Return: `Expr<R>` or `Result<Expr<R>, DslError>`.
///
/// The user's body, kept as an inner function with its own signature.
pub fn function(args: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    let mut requires: Vec<Ident> = Vec::new();
    let mut eval: Option<syn::Path> = None;
    let mut name: Option<LitStr> = None;
    let mut krate: Option<syn::Path> = None;
    let parser = syn::meta::parser(|m| {
        if m.path.is_ident("requires") {
            let v = m.value()?;
            if v.peek(syn::token::Bracket) {
                let content;
                syn::bracketed!(content in v);
                requires.extend(content.parse_terminated(Ident::parse, syn::Token![,])?);
            } else {
                requires.push(v.parse()?);
            }
        } else if m.path.is_ident("eval") {
            eval = Some(m.value()?.parse()?);
        } else if m.path.is_ident("name") {
            name = Some(m.value()?.parse()?);
        } else if m.path.is_ident("crate") {
            krate = Some(m.value()?.parse()?);
        } else {
            return Err(m.error(
                "unknown option; expected `requires = Capability`, `eval = path`, `name = \"..\"` or `crate = path`",
            ));
        }

        Ok(())
    });
    parser.parse2(args)?;
    use syn::parse::Parse as _;
    let ms = crate::model::macro_support(krate.as_ref());

    let func: ItemFn = syn::parse2(item)?;
    let sig = &func.sig;
    let (generics, defaults) = type_parameters(&sig.generics)?;
    let (type_params, _, where_clause) = generics.split_for_impl();

    if let Some(a) = &sig.asyncness {
        return Err(syn::Error::new_spanned(
            a,
            "a DSL function's lowering is synchronous",
        ));
    }

    let fname = &sig.ident;
    let display = name.map(|n| n.value()).unwrap_or_else(|| fname.to_string());
    let vis = &func.vis;
    let attrs = &func.attrs;

    let mut inputs = sig.inputs.iter().peekable();
    let mut takes_dialect = false;
    if let Some(FnArg::Typed(pt)) = inputs.peek()
        && is_dyn_dialect(&pt.ty)
    {
        takes_dialect = true;
        inputs.next();
    }

    let mut params: Vec<(Ident, Type)> = Vec::new();
    for arg in inputs {
        let FnArg::Typed(pt) = arg else {
            return Err(syn::Error::new_spanned(
                arg,
                "a DSL function takes no receiver",
            ));
        };
        let Pat::Ident(pi) = &*pt.pat else {
            return Err(syn::Error::new_spanned(
                &pt.pat,
                "parameters must be plain names",
            ));
        };
        let Some(inner) = generic_arg(&pt.ty, "Expr") else {
            return Err(syn::Error::new_spanned(
                &pt.ty,
                "DSL function parameters are expressions: `Expr<T>` (the dialect, if needed, comes first as `&dyn Dialect`)",
            ));
        };
        params.push((pi.ident.clone(), inner.clone()));
    }

    let ReturnType::Type(_, ret) = &sig.output else {
        return Err(syn::Error::new_spanned(
            sig,
            "a DSL function returns `Expr<R>` or `Result<Expr<R>, DslError>`",
        ));
    };
    let (out, fallible) = if let Some(r) = generic_arg(ret, "Expr") {
        (r.clone(), false)
    } else if let Some(inner) = generic_arg(ret, "Result").and_then(|ok| generic_arg(ok, "Expr")) {
        (inner.clone(), true)
    } else {
        return Err(syn::Error::new_spanned(
            ret,
            "a DSL function returns `Expr<R>` or `Result<Expr<R>, DslError>`",
        ));
    };

    let body = &func.block;
    let inner_inputs = &sig.inputs;
    let inner_output = &sig.output;
    let arity = params.len();
    let arg_names: Vec<_> = params.iter().map(|(n, _)| n).collect();
    let dialect_arg = if takes_dialect {
        quote!(dialect,)
    } else {
        quote!()
    };
    let instance = if defaults.is_empty() {
        quote!()
    } else {
        quote!(::<#(#defaults),*>)
    };
    let call = quote!(__rupa_body #instance (#dialect_arg #(#arg_names),*));
    let lowered = if fallible {
        quote!(#call.map(#ms::Expr::into_node))
    } else {
        quote!(::core::result::Result::Ok(#call.into_node()))
    };
    let capability_check = requires.iter().map(|cap| {
        quote! {
            if !dialect.supports(<#ms::caps::#cap as #ms::CapabilityMarker>::CAP) {
                return ::core::result::Result::Err(#ms::DslError::unsupported(#display, dialect.id()));
            }
        }
    });
    let eval_field = match &eval {
        Some(p) => quote!(::core::option::Option::Some(#p)),
        None => quote!(::core::option::Option::None),
    };
    let available = if requires.is_empty() {
        quote!(impl<D: #ms::Dialect> #ms::DslAvailable<D> for #fname {})
    } else {
        quote!(impl<D: #ms::Dialect #(+ #ms::Supports<#ms::caps::#requires>)*> #ms::DslAvailable<D> for #fname {})
    };
    let lower_fn = format_ident!("__rupa_lower");
    let arg_types: Vec<Ident> = (0..arity).map(|i| format_ident!("__RupaArg{i}")).collect();
    let builder_args = params
        .iter()
        .zip(&arg_types)
        .map(|((n, _), a)| quote!(#n: #a));
    let builder_nodes = params
        .iter()
        .zip(&arg_types)
        .map(|((n, t), a)| quote!(<#a as #ms::IntoExpr<#t>>::into_node(#n)));
    let mut scope = quote!(#ms::Free);
    let mut scope_bounds = Vec::with_capacity(arity);
    for ((_, t), a) in params.iter().zip(&arg_types) {
        let arg_scope = quote!(<#a as #ms::IntoExpr<#t>>::Scope);
        scope_bounds.push(quote!(#scope: #ms::Merge<#arg_scope>));
        scope = quote!(#ms::Merged<#scope, #arg_scope>);
    }

    let arg_params = params
        .iter()
        .zip(&arg_types)
        .map(|((_, t), a)| quote!(#a: #ms::IntoExpr<#t>));
    let builder_generics = generics.params.iter();
    let builder_predicates = where_clause.into_iter().flat_map(|w| &w.predicates);

    Ok(quote! {
        #[doc = concat!("Marker type of the DSL function [`", stringify!(#fname), "()`]; see `DslAvailable`.")]
        #[allow(non_camel_case_types)]
        #vis struct #fname {}

        impl #fname {
            #[doc(hidden)]
            #vis fn __rupa_def() -> &'static #ms::DslFnDef {
                #[allow(unused_variables, clippy::needless_return)]
                fn #lower_fn(
                    dialect: &dyn #ms::Dialect,
                    args: ::std::vec::Vec<#ms::ExprNode>,
                ) -> ::core::result::Result<#ms::ExprNode, #ms::DslError> {
                    #[allow(unused_variables)]
                    fn __rupa_body #type_params (#inner_inputs) #inner_output #where_clause #body

                    #(#capability_check)*
                    if args.len() != #arity {
                        return ::core::result::Result::Err(#ms::DslError::Arity {
                            function: #display,
                            expected: #arity,
                            got: args.len(),
                        });
                    }

                    let mut args = args.into_iter();
                    #(let #arg_names = #ms::Expr::from_node(args.next().unwrap());)*
                    #lowered
                }
                static DEF: #ms::DslFnDef = #ms::DslFnDef { name: #display, lower: #lower_fn, eval: #eval_field };
                &DEF
            }
        }

        #available

        #(#attrs)*
        #vis fn #fname <#(#builder_generics,)* #(#arg_params),*> (#(#builder_args),*) -> #ms::Expr<#out, #scope>
        where
            #(#builder_predicates,)*
            #(#scope_bounds,)*
        {
            #ms::Expr::dsl(#fname::__rupa_def(), ::std::vec![#(#builder_nodes),*])
        }
    })
}
