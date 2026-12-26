//! A parsed `#[derive(Model)]` struct and its fields.

use proc_macro2::{Span, TokenStream};
use quote::ToTokens;
use syn::{
    Data, DeriveInput, Fields, GenericParam, Generics, Ident, LitBool, LitInt, Path, Type,
    Visibility,
};

use crate::dsl;
use crate::model::{self, option_inner};
use crate::query::{JoinKind, JoinOn, JoinSpec, OrderKey};

use super::attr::{ModelAttr, model_attr};
use super::field::field_kind;
use super::flags::FieldWrites;
use super::join::aliased;
use super::write::{WriteOptions, id_attr};

/// A parsed `#[derive(Model)]` struct.
pub(in crate::read_model) struct ReadModel {
    pub(in crate::read_model) ident: Ident,
    /// How the generated functions name the model: `Self` for a generic
    /// one, whose name needs its parameters; its name otherwise.
    pub(in crate::read_model) this: Ident,
    /// The name of its handle struct: see [`model::handles_ident`].
    pub(in crate::read_model) handles: Ident,
    pub(in crate::read_model) vis: Visibility,
    pub(in crate::read_model) ms: TokenStream,
    /// The struct's type parameters and where clause.
    pub(in crate::read_model) generics: Generics,
    /// The names of its type parameters, which a field's type may mention.
    pub(in crate::read_model) params: Vec<Ident>,
    /// `entity = Base`: the table the rows are read from.
    pub(in crate::read_model) base: Path,
    /// `inner_join = ..` and `left_join = ..`, in order: sources `1..`.
    pub(in crate::read_model) joins: Vec<JoinSpec>,
    /// `snapshot = false`: whether a query of the rows that loads their
    /// `#[loaded]` fields runs in one snapshot.
    pub(in crate::read_model) snapshot: Option<LitBool>,
    /// `insert` and `update`: how the model writes its base.
    pub(in crate::read_model) writes: WriteOptions,
    pub(in crate::read_model) fields: Vec<ModelField>,
}

/// One field of the struct.
pub(in crate::read_model) struct ModelField {
    pub(in crate::read_model) vis: Visibility,
    pub(in crate::read_model) ident: Ident,
    pub(in crate::read_model) ty: Type,
    pub(in crate::read_model) kind: FieldKind,
    /// `#[group_by(..)]`: a column field that is a grouping key.
    pub(in crate::read_model) group: bool,
    /// `#[id]`: a column field that is part of the key, with the span of
    /// the attribute.
    pub(in crate::read_model) id: Option<Span>,
}

/// Where a field's value comes from.
pub(in crate::read_model) enum FieldKind {
    /// No attribute, or `#[from(column)]`: a column of the base.
    Base { column: Ident },
    /// `#[from(Table::column[, source = N])]`: a column of the base or a
    /// global join, found by type.
    From {
        table: Path,
        column: Ident,
        source: Option<LitInt>,
    },
    /// `#[inner_join]` / `#[left_join]`: a whole entity or nested model,
    /// joined `via = Entity::relation`, `on = <condition>`, or through
    /// the one declared relation. With `insert` or `update` the row is
    /// written too, and `on` is never a condition.
    Join {
        kind: JoinKind,
        on: JoinOn,
        writes: FieldWrites,
    },
    /// `#[count]`, `#[sum(column)]`, ..: an aggregate over the rows of the
    /// group, `function` of the column `arg` reads (a `Base` or a `From`),
    /// or of every row (`#[count]`, as `count_all`).
    Aggregate {
        function: Ident,
        arg: Option<Box<FieldKind>>,
    },
    /// `#[loaded]`: the rows of an entity or model that refer to the row,
    /// read by one more statement.
    Loaded(Box<Loaded>),
}

/// A `#[loaded(via = .., filter = .., order_by = .., limit = .., insert,
/// update, delete)]` field.
pub(in crate::read_model) struct Loaded {
    /// The attribute's path, for errors about the field.
    pub(in crate::read_model) span: Span,
    /// `via = Child::relation`: the relation, when the child has several
    /// to the model's base.
    pub(in crate::read_model) via: Option<Path>,
    /// `filter = <condition>`, over the child's fields.
    pub(in crate::read_model) filter: Option<dsl::Expr>,
    /// `order_by = key [asc|desc]`, repeatable.
    pub(in crate::read_model) order_by: Vec<OrderKey>,
    /// `limit = n`: at most `n` children per parent.
    pub(in crate::read_model) limit: Option<LitInt>,
    pub(in crate::read_model) writes: FieldWrites,
    /// The child: the field's `Vec` or `Option` element.
    pub(in crate::read_model) child: Type,
    /// Whether the field is an `Option` (a reverse to-one).
    pub(in crate::read_model) one: bool,
}

impl ReadModel {
    pub(in crate::read_model) fn parse(input: DeriveInput) -> syn::Result<Self> {
        type_params_only(&input.generics)?;

        let ms = model::support_path(&input)?;
        let generics = input.generics.clone();
        let params = model::type_params(&generics);
        let ModelAttr {
            base,
            joins,
            snapshot,
            writes,
        } = model_attr(&input)?;
        let handles = model::handles_ident(&input.ident, input.to_token_stream());
        let DeriveInput {
            ident, vis, data, ..
        } = input;
        let Data::Struct(data) = data else {
            return Err(syn::Error::new_spanned(
                &ident,
                "Model can only be derived for structs",
            ));
        };
        let Fields::Named(named) = data.fields else {
            return Err(syn::Error::new_spanned(
                &ident,
                "Model needs a struct with named fields: each field's name is its column or alias",
            ));
        };
        let fields = named
            .named
            .into_iter()
            .map(|f| {
                let ident = f.ident.expect("a named field");
                let (mut kind, group) = field_kind(&ident, &f.attrs, &f.ty)?;
                let id = id_attr(&f.attrs, &kind)?;

                aliased(&mut kind, &joins)?;

                if matches!(kind, FieldKind::Aggregate { .. }) && model::mentions_param(&f.ty, &params)
                {
                    return Err(syn::Error::new_spanned(
                        &f.ty,
                        "an aggregate field has the aggregate's type, which its column fixes: \
                         give it a concrete type",
                    ));
                }

                if matches!(kind, FieldKind::Join { kind: JoinKind::Left, .. })
                    && option_inner(&f.ty).is_none()
                {
                    return Err(syn::Error::new_spanned(
                        &f.ty,
                        "a `#[left_join]` field must be an `Option`: the join may find no match for a row",
                    ));
                }

                Ok(ModelField {
                    vis: f.vis,
                    ident,
                    ty: f.ty,
                    kind,
                    group,
                    id,
                })
            })
            .collect::<syn::Result<_>>()?;

        let this = match params.is_empty() {
            true => ident.clone(),
            false => Ident::new("Self", ident.span()),
        };

        Ok(Self {
            ident,
            this,
            handles,
            vis,
            ms,
            generics,
            params,
            base,
            joins,
            snapshot,
            writes,
            fields,
        })
    }
}

impl ModelField {
    /// Whether the field is `Option<..>` as written: a field of a
    /// left-joined column, or a joined field that may be missing.
    pub(in crate::read_model) fn optional(&self) -> bool {
        option_inner(&self.ty).is_some()
    }
}

/// Refuses lifetimes and const parameters: a model owns what it decodes
/// from a row, and its type parameters are the types of its fields.
fn type_params_only(generics: &Generics) -> syn::Result<()> {
    match generics
        .params
        .iter()
        .find(|p| !matches!(p, GenericParam::Type(_)))
    {
        None => Ok(()),
        Some(param) => Err(syn::Error::new_spanned(
            param,
            "a Model takes type parameters only: it owns what it decodes from a row, so it borrows \
             nothing, and its fields' types are what its parameters stand for",
        )),
    }
}
