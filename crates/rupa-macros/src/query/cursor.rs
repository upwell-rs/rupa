//! The compile-time check of a cursor page over joins or groups: what the
//! sort keys and join conditions say, as constants `cursor_unique` reads.
//! Whatever this cannot see is left to the check when the query is built.

use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote, quote_spanned};
use syn::{Ident, Type};

use super::JoinKind;
use super::JoinOn;
use super::JoinSpec;
use super::KnownSource;
use super::OrderKey;
use super::path_key;
use crate::dsl::{CmpOp, Expr};
use crate::model::column_path;

/// The sources of a `#[query]`, as `Entity::field` finds them.
pub(crate) enum Scope<'a> {
    /// One entity.
    One(&'a Type),
    /// Joined sources, in join order.
    Joined(&'a [KnownSource]),
}

/// A condition's equalities and the columns it reads, as tokens.
#[derive(Default)]
struct Condition {
    equalities: Vec<TokenStream>,
    reads: Vec<TokenStream>,
}

impl Scope<'_> {
    /// The position and entity of the source `entity` names: its alias, or
    /// the one source of that entity without one.
    fn source(&self, entity: &syn::Path) -> Option<(usize, TokenStream)> {
        let key = path_key(&quote!(#entity));

        match self {
            Scope::One(ty) => (path_key(&quote!(#ty)) == key).then(|| (0, quote!(#ty))),
            Scope::Joined(known) => {
                let by_alias = known
                    .iter()
                    .position(|s| s.alias.as_ref().is_some_and(|a| *a == key));
                let mut by_entity = known
                    .iter()
                    .enumerate()
                    .filter(|(_, s)| s.alias.is_none() && s.key == key);
                let at = match (by_alias, by_entity.next(), by_entity.next()) {
                    (Some(n), ..) | (None, Some((n, _)), None) => n,
                    _ => return None,
                };

                Some((at, known[at].entity.clone()))
            }
        }
    }

    /// `SourceColumn` of `entity::field`.
    fn column(&self, ms: &TokenStream, entity: &syn::Path, field: &Ident) -> Option<TokenStream> {
        let (at, entity) = self.source(entity)?;
        let at = u16::try_from(at).ok()?;
        let column = column_path(&entity, field);

        Some(quote!(#ms::SourceColumn::new(#at, #column.name())))
    }

    /// The `GroupKey` of a sort key.
    fn key(&self, ms: &TokenStream, key: &OrderKey) -> Option<TokenStream> {
        match (&key.call, &key.entity) {
            (Some(_), _) => Some(quote!(#ms::GroupKey::Aggregate)),
            (None, Some(entity)) => {
                let column = self.column(ms, entity, &key.field)?;

                Some(quote!(#ms::GroupKey::Column(#column)))
            }
            (None, None) => {
                let name = key.field.to_string();
                let name = name.trim_start_matches("r#");

                Some(quote!(#ms::GroupKey::Field(#name)))
            }
        }
    }

    /// The equalities `condition` requires through `&&`, and every column
    /// it reads; `None` when a column or a condition is out of sight.
    fn condition(&self, ms: &TokenStream, expr: &Expr, out: &mut Condition) -> Option<()> {
        match expr {
            Expr::And(a, b) => {
                self.condition(ms, a, out)?;
                self.condition(ms, b, out)
            }
            Expr::Cmp(CmpOp::Eq, a, b, _) => {
                let (l, r) = (self.side(ms, a)?, self.side(ms, b)?);

                out.equalities.push(quote!((#l, #r)));
                self.reads(ms, expr, out)
            }
            _ => self.reads(ms, expr, out),
        }
    }

    /// A side of an equality: a column, a bound value, or anything else.
    fn side(&self, ms: &TokenStream, expr: &Expr) -> Option<TokenStream> {
        Some(match expr {
            Expr::Qualified(entity, path) if path.len() == 1 => {
                let column = self.column(ms, entity, &path[0])?;

                quote!(#ms::Side::Column(#column))
            }
            Expr::Param(_) | Expr::Lit(_) => quote!(#ms::Side::Value),
            _ => quote!(#ms::Side::Other),
        })
    }

    /// Every column `expr` reads; `None` when one is out of sight, or a
    /// parameter stands for a condition.
    fn reads(&self, ms: &TokenStream, expr: &Expr, out: &mut Condition) -> Option<()> {
        match expr {
            Expr::Or(a, b) | Expr::And(a, b) => {
                self.reads(ms, a, out)?;
                self.reads(ms, b, out)
            }
            Expr::Not(a, _) => self.reads(ms, a, out),
            Expr::IsNull(a, _) => self.operand(ms, a, out),
            Expr::Cmp(_, a, b, _) | Expr::In(a, b, _) | Expr::Like(a, b, _) => {
                self.operand(ms, a, out)?;
                self.operand(ms, b, out)
            }
            Expr::Qualified(entity, path) => {
                let column = self.column(ms, entity, &path[0])?;

                out.reads.push(column);

                Some(())
            }
            Expr::Call(_, args) => args.iter().try_for_each(|a| self.operand(ms, a, out)),
            Expr::Lit(_) => Some(()),
            Expr::Param(_) | Expr::Field(_) => None,
        }
    }

    /// The columns an operand reads; a parameter there is a value.
    fn operand(&self, ms: &TokenStream, expr: &Expr, out: &mut Condition) -> Option<()> {
        match expr {
            Expr::Param(_) => Some(()),
            _ => self.reads(ms, expr, out),
        }
    }

    /// The source entities.
    fn entities(&self) -> Vec<TokenStream> {
        match self {
            Scope::One(ty) => vec![quote!(#ty)],
            Scope::Joined(known) => known.iter().map(|s| s.entity.clone()).collect(),
        }
    }
}

/// `const _: () = ..`: a compile error unless sort keys `keys` tell any two
/// rows of `kind` apart over the sources of `scope`, joined by `joins`.
/// Nothing when a sort key is out of sight.
pub(crate) fn cursor_check(
    ms: &TokenStream,
    scope: &Scope<'_>,
    joins: &[JoinSpec],
    kind: &TokenStream,
    keys: &[OrderKey],
    span: Span,
) -> TokenStream {
    let Some(keys) = keys
        .iter()
        .map(|key| scope.key(ms, key))
        .collect::<Option<Vec<_>>>()
    else {
        return TokenStream::new();
    };
    let entities = scope.entities();
    let width = entities.len();
    let mut conditions = Vec::new();
    let shapes: Vec<_> = joins
        .iter()
        .enumerate()
        .map(|(j, join)| {
            let (n, left) = (j + 1, join.kind == JoinKind::Left);

            match &join.on {
                JoinOn::Via(rel) => quote!(#ms::JoinShape::via(SOURCES, #n, #left, #rel())),
                JoinOn::Inferred => quote!(#ms::JoinShape::declared(SOURCES, #n, #left)),
                JoinOn::Expr(expr) => {
                    let mut condition = Condition::default();

                    if scope.condition(ms, expr, &mut condition).is_none() {
                        return quote!(#ms::JoinShape::unknown(#left));
                    }

                    let (eq, read) = (format_ident!("EQ{j}"), format_ident!("READ{j}"));
                    let Condition { equalities, reads } = condition;

                    conditions.push(quote! {
                        const #eq: &[(#ms::Side<'static>, #ms::Side<'static>)] = &[#(#equalities),*];
                        const #read: &[#ms::SourceColumn<'static>] = &[#(#reads),*];
                    });

                    quote!(#ms::JoinShape::condition(#left, #eq, #read))
                }
            }
        })
        .collect();

    quote_spanned! {span=>
        const _: () = {
            const SOURCES: &[#ms::SourceKeys] = &[#(#ms::SourceKeys::of::<#entities>()),*];
            #(#conditions)*
            const JOINS: &[#ms::JoinShape<'static>] = &[#(#shapes),*];
            const KEYS: &[#ms::GroupKey<'static>] = &[#(#keys),*];
            let mut rows = [false; #width];
            let mut pins = [#ms::FixedColumn::EMPTY; #ms::fixed_width(JOINS, KEYS.len())];
            ::core::assert!(
                #ms::cursor_unique(SOURCES, JOINS, #kind, KEYS, &mut rows, &mut pins),
                "a cursor page needs `order_by` keys that hold the primary key or a unique key of NOT NULL columns of every source, or reach it through a join on that key; over groups, every grouping key",
            );
        };
    }
}
