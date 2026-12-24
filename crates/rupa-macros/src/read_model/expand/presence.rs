//! The presence columns, which tell whether a joined row was found.

use proc_macro2::{Literal, TokenStream};
use quote::quote;

use crate::query::JoinKind;
use crate::read_model::parse::{FieldKind, ReadModel};

use super::Locals;
use super::joins::part_type;

impl ReadModel {
    /// The presence columns: the base's key, then those of each source
    /// joined inner (the global joins, then the joined fields that are not
    /// `Option`), the check that they are all there, and the value of
    /// `Part::PRESENT`, which checks at compile time that each has a
    /// presence column.
    pub(super) fn presence(&self) -> (TokenStream, TokenStream, TokenStream) {
        let ms = &self.ms;
        let table = &self.base;
        let Locals {
            plan,
            base,
            row,
            at,
            ..
        } = Locals::new();
        let mut plans = vec![quote!(#plan.presence::<#table>(#base);)];
        let mut checks = vec![quote!(#ms::present::<#table>(#row, #at))];
        let mut evaluated = vec![quote!(#ms::presence_check::<#table>();)];
        let mut offset = quote!(1usize);
        let mut start = {
            let first = Literal::u16_unsuffixed(self.first_field_source());

            quote!(#first)
        };

        for (i, join) in self.joins.iter().enumerate() {
            let (entity, n) = (&join.entity, Literal::u16_unsuffixed(i as u16 + 1));

            if join.kind == JoinKind::Inner {
                plans.push(quote!(#plan.presence::<#entity>(#ms::SourceId(#base.0 + #n));));
                checks.push(quote!(#ms::present::<#entity>(#row, #at + #offset)));
                evaluated.push(quote!(#ms::presence_check::<#entity>();));
                offset = quote!(#offset + 1);
            }
        }

        for field in &self.fields {
            let FieldKind::Join { kind, .. } = &field.kind else {
                continue;
            };
            let part = part_type(field);

            if *kind == JoinKind::Inner && !field.optional() {
                let source = quote!(#ms::SourceId(#base.0 + (#start)));

                plans.push(quote!(<#part as #ms::Part>::presence(#plan, #source);));
                checks.push(quote!(<#part as #ms::Part>::present(#row, #at + #offset)));
                evaluated.push(quote!(let () = <#part as #ms::Part>::PRESENT;));
                offset = quote!(#offset + <#part as #ms::Part>::PRESENCE);
            }

            start = quote!(#start + <#part as #ms::Part>::SOURCES);
        }

        let present = match checks.len() {
            1 => checks.swap_remove(0),
            _ => quote!(#ms::Result::Ok(#(#checks?)&&*)),
        };

        (quote!(#(#plans)*), present, quote!({ #(#evaluated)* }))
    }
}
