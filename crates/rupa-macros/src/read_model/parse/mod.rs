//! `#[derive(Model)]` input: the base, the global joins and the fields.

mod field;
mod join;
mod loaded;

use proc_macro2::TokenStream;
use quote::ToTokens;
use syn::parse::ParseStream;
use syn::{
    Attribute, Data, DeriveInput, Fields, GenericParam, Generics, Ident, LitBool, LitInt, Path,
    Token, Type, Visibility,
};

use crate::dsl;
use crate::model::{self, option_inner};
use crate::query::{JoinKind, JoinOn, JoinSpec, OrderKey};

use self::field::field_kind;
use self::join::aliased;

/// A parsed `#[derive(Model)]` struct.
pub(super) struct ReadModel {
    pub(super) ident: Ident,
    /// How the generated functions name the model: `Self` for a generic
    /// one, whose name needs its parameters; its name otherwise.
    pub(super) this: Ident,
    /// The name of its handle struct: see [`model::handles_ident`].
    pub(super) handles: Ident,
    pub(super) vis: Visibility,
    pub(super) ms: TokenStream,
    /// The struct's type parameters and where clause.
    pub(super) generics: Generics,
    /// The names of its type parameters, which a field's type may mention.
    pub(super) params: Vec<Ident>,
    /// `entity = Base`: the table the rows are read from.
    pub(super) base: Path,
    /// `inner_join = ..` and `left_join = ..`, in order: sources `1..`.
    pub(super) joins: Vec<JoinSpec>,
    /// `snapshot = false`: whether a query of the rows that loads their
    /// `#[loaded]` fields runs in one snapshot.
    pub(super) snapshot: Option<LitBool>,
    pub(super) fields: Vec<ModelField>,
}

/// One field of the struct.
pub(super) struct ModelField {
    pub(super) vis: Visibility,
    pub(super) ident: Ident,
    pub(super) ty: Type,
    pub(super) kind: FieldKind,
    /// `#[group_by(..)]`: a column field that is a grouping key.
    pub(super) group: bool,
}

/// Where a field's value comes from.
pub(super) enum FieldKind {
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
    /// the one declared relation.
    Join { kind: JoinKind, on: JoinOn },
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

/// A `#[loaded(via = .., filter = .., order_by = .., limit = ..)]` field.
pub(super) struct Loaded {
    /// The attribute's path, for errors about the field.
    pub(super) span: proc_macro2::Span,
    /// `via = Child::relation`: the relation, when the child has several
    /// to the model's base.
    pub(super) via: Option<Path>,
    /// `filter = <condition>`, over the child's fields.
    pub(super) filter: Option<dsl::Expr>,
    /// `order_by = key [asc|desc]`, repeatable.
    pub(super) order_by: Vec<OrderKey>,
    /// `limit = n`: at most `n` children per parent.
    pub(super) limit: Option<LitInt>,
    /// The child: the field's `Vec` or `Option` element.
    pub(super) child: Type,
    /// Whether the field is an `Option` (a reverse to-one).
    pub(super) one: bool,
}

impl ReadModel {
    pub(super) fn parse(input: DeriveInput) -> syn::Result<Self> {
        type_params_only(&input.generics)?;

        let ms = model::support_path(&input)?;
        let generics = input.generics.clone();
        let params = model::type_params(&generics);
        let (base, joins, snapshot) = model_attr(&input)?;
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
            fields,
        })
    }
}

impl ModelField {
    /// Whether the field is `Option<..>` as written: a field of a
    /// left-joined column, or a joined field that may be missing.
    pub(super) fn optional(&self) -> bool {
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

/// `#[model(entity = Base, inner_join = .., left_join = .., snapshot = ..)]`.
fn model_attr(input: &DeriveInput) -> syn::Result<(Path, Vec<JoinSpec>, Option<LitBool>)> {
    let mut base = None;
    let mut joins = Vec::new();
    let mut snapshot = None;
    let attrs: Vec<&Attribute> = input
        .attrs
        .iter()
        .filter(|a| a.path().is_ident("model"))
        .collect();

    for attr in &attrs {
        attr.parse_args_with(|input: ParseStream| {
            while !input.is_empty() {
                let key: Ident = input.parse()?;

                input.parse::<Token![=]>()?;

                match key.to_string().as_str() {
                    "entity" if base.is_some() => {
                        return Err(syn::Error::new(key.span(), "`entity` given twice"));
                    }
                    "entity" => base = Some(input.call(Path::parse_mod_style)?),
                    "inner_join" => joins.push(JoinSpec::parse(input, JoinKind::Inner)?),
                    "left_join" => joins.push(JoinSpec::parse(input, JoinKind::Left)?),
                    "snapshot" if snapshot.is_some() => {
                        return Err(syn::Error::new(key.span(), "`snapshot` given twice"));
                    }
                    "snapshot" => snapshot = Some(input.parse()?),
                    _ => {
                        return Err(syn::Error::new(
                            key.span(),
                            "unknown `model` option; expected `entity`, `inner_join`, `left_join` or `snapshot`",
                        ));
                    }
                }

                if !input.is_empty() {
                    input.parse::<Token![,]>()?;
                }
            }

            Ok(())
        })?;
    }

    let base = base.ok_or_else(|| {
        syn::Error::new_spanned(
            &input.ident,
            "a model names the table it reads: `#[model(entity = Base)]`",
        )
    })?;

    Ok((base, joins, snapshot))
}
