//! A model as rows of the runtime's write graph: what writes it nested in
//! another model, or with the rows nested in it.

use proc_macro2::{Span, TokenStream};
use quote::{quote, quote_spanned};
use syn::Generics;
use syn::spanned::Spanned;

use crate::capability::write_key_fn;
use crate::read_model::parse::ReadModel;

use super::children::local;
use super::field::BaseField;
use super::flat::{InsertAs, WriteKind};

impl ReadModel {
    /// `KeyedModel<Base>`: the `#[id]` ones of `fields`, which are in the
    /// key's order, and whether an unset key tells a new row.
    pub(super) fn graph_keyed(&self, fields: &[BaseField<'_>]) -> TokenStream {
        let (ms, base, ident) = (&self.ms, &self.base, &self.ident);
        let generics = self.key_bounds(self.generics.clone(), fields, WriteKind::Update);
        let (impl_generics, ty_generics, where_clause) = generics.split_for_impl();
        let ids = || fields.iter().filter(|f| f.field.id.is_some());
        let parts = ids().map(|f| {
            let (fi, ty) = (&f.field.ident, &f.field.ty);
            let handle = self.typed_handle(&quote!(#base), f.column, ty);
            let value = quote!(&self.#fi);

            let key = local("key", ty.span());

            quote_spanned!(ty.span()=> #ms::write_key_field::<#ty, _, _, _>(&#handle, #value, #key)?;)
        });
        let write_key = write_key_fn(ms, parts);
        let marks = ids().map(|f| {
            let ty = &f.field.ty;
            let handle = self.typed_handle(&quote!(#base), f.column, ty);
            let generated = self.generated(f);

            quote_spanned!(ty.span()=> (!#generated || #ms::optional_key::<#ty, _, _, _>(&#handle)))
        });

        quote! {
            const _: () = {
                impl #impl_generics #ms::KeyedModel<#base> for #ident #ty_generics #where_clause {
                    const KEYS_MARK_NEW: bool = #(#marks)&&*;

                    #write_key
                }
            };
        }
    }

    /// `NestedInsert<Base>`, inserting the joined rows with `insert`, then
    /// `values` in the columns the constants `__RUPA_COLUMNS` name, then the
    /// rows of the lists with `insert`. `generics` bound it, and `checks` are
    /// made where its type parameters are known.
    pub(super) fn graph_insert(
        &self,
        generics: &Generics,
        inserted: InsertAs,
        checks: &TokenStream,
        values: TokenStream,
    ) -> TokenStream {
        let (ms, base, ident) = (&self.ms, &self.base, &self.ident);
        let (impl_generics, ty_generics, where_clause) = generics.split_for_impl();
        let (joined, links) = self.joined_inserts();
        let children = self.child_inserts();
        let needs_parent = match inserted {
            InsertAs::Own => None,
            InsertAs::Nested => Some(quote!(
                const NEEDS_PARENT: bool = true;
            )),
        };

        quote! {
            impl #impl_generics #ms::NestedInsert<#base> for #ident #ty_generics #where_clause {
                #needs_parent

                fn insert_into(
                    &self,
                    graph: &mut #ms::Graph,
                    links: &[#ms::Link],
                ) -> #ms::Result<#ms::NodeId, #ms::ResultError> {
                    #checks
                    #joined

                    let values = #ms::with_values(__RUPA_COLUMNS, #values);
                    let node = graph.insert::<#base>(values, #links);

                    #children

                    #ms::Result::Ok(node)
                }
            }
        }
    }

    /// `InsertValue<Base>` of a model that is no `Insertable`: inserting it
    /// gives a `Write` of all its rows. `generics` bound it as they do its
    /// `NestedInsert`; what the base lacks for it is reported at `span`, the
    /// `insert` option.
    pub(super) fn insert_value(&self, generics: &Generics, span: Span) -> TokenStream {
        let (ms, base, ident) = (&self.ms, &self.base, &self.ident);
        let (impl_generics, ty_generics, where_clause) = generics.split_for_impl();
        let id = quote_spanned!(span=> <#base as #ms::Entity>::Id);

        quote! {
            impl #impl_generics #ms::InsertValue<#base> for #ident #ty_generics #where_clause {
                type Insert = #ms::Write<#id, #ms::InsertOf<#base, Self>>;

                type InsertAll = #ms::Write<#ms::Vec<#id>, #ms::InsertOf<#base, Self, #ms::Many>>;

                fn insert(value: &Self) -> Self::Insert {
                    #ms::insert_nested(value)
                }

                fn insert_all<'__rupa>(
                    values: impl ::core::iter::IntoIterator<Item = &'__rupa Self>,
                ) -> Self::InsertAll
                where
                    Self: '__rupa,
                {
                    #ms::insert_all_nested(values)
                }
            }
        }
    }

    /// `UpdateValue<Base>` of a model that is no `Updatable`: updating it
    /// gives a `Write` of all its rows. `generics` bound it as they do its
    /// `NestedUpdate`.
    pub(super) fn update_value(&self, generics: &Generics) -> TokenStream {
        let (ms, base, ident) = (&self.ms, &self.base, &self.ident);
        let (impl_generics, ty_generics, where_clause) = generics.split_for_impl();

        quote! {
            impl #impl_generics #ms::UpdateValue<#base> for #ident #ty_generics #where_clause {
                type Update = #ms::Write<(), #ms::UpdateOf<#base, Self>>;

                type UpdateAll = #ms::Write<(), #ms::UpdateOf<#base, Self, #ms::Many>>;

                fn update(value: &Self) -> Self::Update {
                    #ms::update_nested(value)
                }

                fn update_all<'__rupa>(
                    values: impl ::core::iter::IntoIterator<Item = &'__rupa Self>,
                ) -> Self::UpdateAll
                where
                    Self: '__rupa,
                {
                    #ms::update_all_nested(values)
                }
            }
        }
    }

    /// `NestedUpdate<Base>`, setting `values`, an `Option` for each column
    /// the constants `__RUPA_COLUMNS` name, on the row the model's key names,
    /// then writing the rows of its fields. `generics` bound it, and `checks`
    /// are made where its type parameters are known.
    pub(super) fn graph_update(
        &self,
        generics: &Generics,
        checks: &TokenStream,
        values: TokenStream,
    ) -> TokenStream {
        let (ms, base, ident) = (&self.ms, &self.base, &self.ident);
        let (impl_generics, ty_generics, where_clause) = generics.split_for_impl();
        let joined = self.joined_updates();
        let children = self.child_updates();

        quote! {
            impl #impl_generics #ms::NestedUpdate<#base> for #ident #ty_generics #where_clause {
                fn update_in(
                    &self,
                    graph: &mut #ms::Graph,
                    links: &[#ms::Link],
                ) -> #ms::Result<#ms::NodeId, #ms::ResultError> {
                    #checks

                    let set = ::core::iter::Iterator::filter_map(
                        #ms::with_values(__RUPA_COLUMNS, #values),
                        |(column, value)| #ms::Option::map(value, |value| (column, value)),
                    );
                    let updated = graph.update::<#base>(
                        |key| <Self as #ms::KeyedModel<#base>>::write_key(self, key),
                        set,
                        links,
                    )?;
                    let node = updated;

                    #joined
                    #children

                    #ms::Result::Ok(updated)
                }
            }
        }
    }
}
