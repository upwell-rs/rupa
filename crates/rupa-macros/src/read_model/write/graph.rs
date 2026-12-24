//! A model as rows of the runtime's write graph: what
//! `insert::<E>().model(&m)` and `update::<E>().model(&m)` run.

use proc_macro2::TokenStream;
use quote::quote;
use syn::Generics;

use crate::read_model::parse::ReadModel;

/// How a model is inserted.
#[derive(Clone, Copy)]
pub(super) enum InsertAs {
    /// On its own, or under a parent.
    Own,
    /// Only under a parent, which supplies columns the model lacks.
    Nested,
}

impl ReadModel {
    /// `NestedInsert<Base>`, inserting `values` in the columns the constants
    /// `__RUPA_COLUMNS` name; and `InsertModel<Base>` for a model inserted
    /// as its [`Own`](InsertAs::Own). `generics` bound both.
    pub(super) fn graph_insert(
        &self,
        generics: &Generics,
        values: TokenStream,
        inserted: InsertAs,
    ) -> TokenStream {
        let (ms, base, ident) = (&self.ms, &self.base, &self.ident);
        let (impl_generics, ty_generics, where_clause) = generics.split_for_impl();
        let marker = match inserted {
            InsertAs::Own => Some(quote! {
                impl #impl_generics #ms::InsertModel<#base> for #ident #ty_generics #where_clause {}
            }),
            InsertAs::Nested => None,
        };

        quote! {
            impl #impl_generics #ms::NestedInsert<#base> for #ident #ty_generics #where_clause {
                fn insert_into(
                    &self,
                    graph: &mut #ms::Graph,
                    links: &[#ms::Link],
                ) -> #ms::Result<#ms::NodeId, #ms::ResultError> {
                    let values = ::core::iter::Iterator::zip(
                        ::core::iter::IntoIterator::into_iter(__RUPA_COLUMNS),
                        #values,
                    );

                    #ms::Result::Ok(graph.insert::<#base>(values, links))
                }
            }

            #marker
        }
    }

    /// `UpdateModel<Base>`, updating the row as the model's `Updatable`
    /// shape, which `generics` bound, names and sets it.
    pub(super) fn graph_update(&self, generics: &Generics) -> TokenStream {
        let (ms, base, ident) = (&self.ms, &self.base, &self.ident);
        let (impl_generics, ty_generics, where_clause) = generics.split_for_impl();
        let shape = quote!(<Self as #ms::Updatable<#base>>);

        quote! {
            impl #impl_generics #ms::UpdateModel<#base> for #ident #ty_generics #where_clause {
                fn update_in(
                    &self,
                    graph: &mut #ms::Graph,
                    links: &[#ms::Link],
                ) -> #ms::Result<#ms::NodeId, #ms::ResultError> {
                    let set = ::core::iter::Iterator::filter_map(
                        ::core::iter::Iterator::zip(
                            ::core::iter::IntoIterator::into_iter(__RUPA_COLUMNS),
                            #shape::update_values(self),
                        ),
                        |(column, value)| #ms::Option::map(value, |value| (column, value)),
                    );

                    graph.update::<#base>(|key| #shape::write_key(self, key), set, links)
                }
            }
        }
    }
}
