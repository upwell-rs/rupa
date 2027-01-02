//! What the parts of the expansion share: the names of the generated
//! functions' locals, and the code each field adds.

use proc_macro2::{Ident, Span, TokenStream};

/// The parameters of the generated functions, and the one local they
/// bind, all `Span::mixed_site()`: a join condition, written by the user
/// and emitted in `Part::plan`, resolves its own names (a DSL function
/// `left`, a table `Plan`) and never these.
pub(super) struct Locals {
    pub(super) plan: Ident,
    pub(super) base: Ident,
    pub(super) left: Ident,
    pub(super) row: Ident,
    pub(super) at: Ident,
}

impl Locals {
    pub(super) fn new() -> Self {
        let local = |name| Ident::new(name, Span::mixed_site());

        Self {
            plan: local("plan"),
            base: local("base"),
            left: local("left"),
            row: local("row"),
            at: local("at"),
        }
    }
}

/// What one field adds to each generated item.
#[derive(Default)]
pub(super) struct Emitted {
    pub(super) members: Vec<TokenStream>,
    pub(super) inits: Vec<TokenStream>,
    pub(super) plans: Vec<TokenStream>,
    pub(super) reads: Vec<TokenStream>,
    pub(super) sources: Vec<TokenStream>,
    pub(super) widths: Vec<TokenStream>,
    pub(super) presence: Vec<TokenStream>,
    pub(super) checks: Vec<TokenStream>,
    pub(super) loads: Vec<TokenStream>,
}
