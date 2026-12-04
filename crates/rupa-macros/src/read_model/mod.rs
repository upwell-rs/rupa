//! `#[derive(Model)]`: a struct read from a base table, its joins and
//! joined entities or models, in one `SELECT`.

mod expand;
mod parse;

use proc_macro2::TokenStream;
use syn::DeriveInput;

use parse::ReadModel;

pub fn derive(input: DeriveInput) -> syn::Result<TokenStream> {
    Ok(ReadModel::parse(input)?.expand())
}
