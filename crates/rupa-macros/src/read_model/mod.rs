//! `#[derive(Model)]`: a struct read from a base table, its joins and
//! joined entities or models, in one `SELECT`; with `insert` and `update`,
//! also written to that table.

mod expand;
mod parse;
mod write;

use proc_macro2::TokenStream;
use syn::DeriveInput;

use parse::ReadModel;

pub fn derive(input: DeriveInput) -> syn::Result<TokenStream> {
    let model = ReadModel::parse(input)?;
    let mut code = model.expand()?;

    code.extend(model.expand_writes()?);

    Ok(code)
}
