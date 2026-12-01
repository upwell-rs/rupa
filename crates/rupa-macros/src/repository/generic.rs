//! Refuses generic query methods: a type or const parameter, or an `impl
//! Trait` argument, would make the repository trait non-dyn-compatible, and
//! `#[repository]` always implements `DynRepository` for `dyn Trait`.

use syn::visit::Visit;
use syn::{GenericParam, TypeImplTrait};

use super::Method;

const MESSAGE: &str = "repository methods can't be generic: the trait must stay dyn-compatible; \
                       take a concrete type such as `&[i64]`";

/// Rejects the first type or const parameter, or `impl Trait` argument, of
/// a query method. Lifetime parameters stay allowed.
pub fn refuse(methods: &[Method]) -> syn::Result<()> {
    for m in methods {
        let sig = &m.item.sig;

        if let Some(param) = sig
            .generics
            .params
            .iter()
            .find(|p| !matches!(p, GenericParam::Lifetime(_)))
        {
            return Err(syn::Error::new_spanned(param, MESSAGE));
        }

        let mut found = ImplTrait(None);

        sig.inputs
            .iter()
            .for_each(|input| found.visit_fn_arg(input));

        if let Some(ty) = found.0 {
            return Err(syn::Error::new_spanned(ty, MESSAGE));
        }
    }

    Ok(())
}

/// The first `impl Trait` type a visit meets.
struct ImplTrait<'a>(Option<&'a TypeImplTrait>);

impl<'a> Visit<'a> for ImplTrait<'a> {
    fn visit_type_impl_trait(&mut self, ty: &'a TypeImplTrait) {
        self.0.get_or_insert(ty);
    }
}
