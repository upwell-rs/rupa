//! The checks of what the write options and `#[id]` need of the model.

use proc_macro2::{Span, TokenStream};
use quote::{quote, quote_spanned};
use syn::Ident;
use syn::spanned::Spanned;

use crate::capability::{id_check, ids_message};
use crate::read_model::parse::{FieldKind, ModelField, ReadModel, WriteOption};

use super::field::{BaseField, may_be_base};

/// Const checks of a model. An item can't name a type parameter, so a check
/// that does is made inside the method that writes the model, where the
/// parameter is known. `cargo build` reports one that fails, and `cargo check`
/// does not.
///
/// A model of any customer, which its insert and its update both add:
///
/// ```
/// # use rupa::core::model::Part;
/// # use rupa::prelude::*;
/// # use rupa_driver_memory::MemoryDb;
/// # #[derive(Entity)]
/// # #[entity(table = "customers", insert)]
/// # struct Customer { #[id(generated)] id: i64, region: String }
/// # #[derive(Entity)]
/// # #[entity(table = "orders", insert)]
/// # struct Order { #[id(generated)] id: i64, #[column(references = Customer)] customer_id: i64 }
/// #[derive(Model)]
/// #[model(entity = Customer, insert, update)]
/// struct Whole { #[id] id: Option<i64>, region: String }
///
/// #[derive(Model)]
/// #[model(entity = Customer, insert(parent = region))]
/// struct Regional { #[id] id: Option<i64> }
///
/// #[derive(Model)]
/// #[model(entity = Order, insert, update)]
/// struct AnyOrder<C: Part<Base = Customer>> {
///     #[id] id: Option<i64>,
///     #[inner_join(via = Order::customer, insert)] customer: C,
/// }
///
/// let mut db = MemoryDb::new();
/// db.register::<Customer>();
/// db.register::<Order>();
/// let new = || Whole { id: None, region: "north".into() };
/// let mut order = AnyOrder { id: None, customer: new() };
/// order.id = Some(insert::<Order>().values(&order).execute(&db).expect("inserts"));
/// order.customer = new();
/// update::<Order>().values(&order).execute(&db).expect("updates");
/// ```
///
/// The same model of a customer that needs a parent fails to build, for the
/// insert:
///
/// ```compile_fail,E0080
/// # use rupa::core::model::Part;
/// # use rupa::prelude::*;
/// # use rupa_driver_memory::MemoryDb;
/// # #[derive(Entity)]
/// # #[entity(table = "customers", insert)]
/// # struct Customer { #[id(generated)] id: i64, region: String }
/// # #[derive(Entity)]
/// # #[entity(table = "orders", insert)]
/// # struct Order { #[id(generated)] id: i64, #[column(references = Customer)] customer_id: i64 }
/// #[derive(Model)]
/// #[model(entity = Customer, insert, update)]
/// struct Whole { #[id] id: Option<i64>, region: String }
///
/// #[derive(Model)]
/// #[model(entity = Customer, insert(parent = region))]
/// struct Regional { #[id] id: Option<i64> }
///
/// #[derive(Model)]
/// #[model(entity = Order, insert, update)]
/// struct AnyOrder<C: Part<Base = Customer>> {
///     #[id] id: Option<i64>,
///     #[inner_join(via = Order::customer, insert)] customer: C,
/// }
///
/// let order = AnyOrder { id: None, customer: Regional { id: None } };
/// let _ = insert::<Order>().values(&order).execute(&MemoryDb::new());
/// ```
///
/// and for the update:
///
/// ```compile_fail,E0080
/// # use rupa::core::model::Part;
/// # use rupa::prelude::*;
/// # use rupa_driver_memory::MemoryDb;
/// # #[derive(Entity)]
/// # #[entity(table = "customers", insert)]
/// # struct Customer { #[id(generated)] id: i64, region: String }
/// # #[derive(Entity)]
/// # #[entity(table = "orders", insert)]
/// # struct Order { #[id(generated)] id: i64, #[column(references = Customer)] customer_id: i64 }
/// #[derive(Model)]
/// #[model(entity = Customer, insert, update)]
/// struct Whole { #[id] id: Option<i64>, region: String }
///
/// #[derive(Model)]
/// #[model(entity = Customer, insert(parent = region))]
/// struct Regional { #[id] id: Option<i64> }
///
/// #[derive(Model)]
/// #[model(entity = Order, insert, update)]
/// struct AnyOrder<C: Part<Base = Customer>> {
///     #[id] id: Option<i64>,
///     #[inner_join(via = Order::customer, insert)] customer: C,
/// }
///
/// let order = AnyOrder { id: Some(1), customer: Regional { id: None } };
/// let _ = update::<Order>().values(&order).execute(&MemoryDb::new());
/// ```
///
/// A model with a list of any line, whose insert adds the order and its lines:
///
/// ```
/// # use rupa::core::model::Part;
/// # use rupa::prelude::*;
/// # use rupa_driver_memory::MemoryDb;
/// # #[derive(Entity)]
/// # #[entity(table = "orders", insert)]
/// # struct Order { #[id(generated)] id: i64, note: String }
/// # #[derive(Entity)]
/// # #[entity(table = "lines", insert)]
/// # struct Line { #[id(generated)] id: i64, #[column(references = Order)] order_id: i64, sku: String }
/// #[derive(Model)]
/// #[model(entity = Line, insert(parent = order_id))]
/// struct Plain { sku: String }
///
/// #[derive(Model)]
/// #[model(entity = Order, insert)]
/// struct OrderNote { note: String }
///
/// #[derive(Model)]
/// #[model(entity = Line, insert)]
/// struct Noted { sku: String, #[inner_join(insert)] order: OrderNote }
///
/// #[derive(Model)]
/// #[model(entity = Order, insert)]
/// struct AnyLines<L: Part<Base = Line>> {
///     note: String,
///     #[loaded(insert)] lines: Vec<L>,
/// }
///
/// let mut db = MemoryDb::new();
/// db.register::<Order>();
/// db.register::<Line>();
/// let line = Plain { sku: "pen".into() };
/// let order = AnyLines { note: "first".into(), lines: vec![line] };
/// insert::<Order>().values(&order).execute(&db).expect("inserts");
/// ```
///
/// The same list of a line that inserts its order through the column the list
/// fills fails to build:
///
/// ```compile_fail,E0080
/// # use rupa::core::model::Part;
/// # use rupa::prelude::*;
/// # use rupa_driver_memory::MemoryDb;
/// # #[derive(Entity)]
/// # #[entity(table = "orders", insert)]
/// # struct Order { #[id(generated)] id: i64, note: String }
/// # #[derive(Entity)]
/// # #[entity(table = "lines", insert)]
/// # struct Line { #[id(generated)] id: i64, #[column(references = Order)] order_id: i64, sku: String }
/// #[derive(Model)]
/// #[model(entity = Line, insert(parent = order_id))]
/// struct Plain { sku: String }
///
/// #[derive(Model)]
/// #[model(entity = Order, insert)]
/// struct OrderNote { note: String }
///
/// #[derive(Model)]
/// #[model(entity = Line, insert)]
/// struct Noted { sku: String, #[inner_join(insert)] order: OrderNote }
///
/// #[derive(Model)]
/// #[model(entity = Order, insert)]
/// struct AnyLines<L: Part<Base = Line>> {
///     note: String,
///     #[loaded(insert)] lines: Vec<L>,
/// }
///
/// let mut db = MemoryDb::new();
/// db.register::<Order>();
/// db.register::<Line>();
/// let line = Noted { sku: "pen".into(), order: OrderNote { note: "second".into() } };
/// let order = AnyLines { note: "first".into(), lines: vec![line] };
/// insert::<Order>().values(&order).execute(&db).expect("inserts");
/// ```
#[derive(Default)]
pub(super) struct Checks {
    pub(super) items: TokenStream,
    pub(super) inline: TokenStream,
}

impl Checks {
    pub(super) fn add(&mut self, is_generic: bool, check: TokenStream) {
        match is_generic {
            true => self.inline.extend(quote!(const { #check };)),
            false => self.items.extend(quote!(const _: () = #check;)),
        }
    }
}

/// The const expression that panics with `message`, at `span`, unless `holds`.
pub(super) fn assertion(span: Span, holds: &TokenStream, message: &str) -> TokenStream {
    quote_spanned!(span=> ::core::assert!(#holds, "{}", #message))
}

impl ReadModel {
    /// The const checks, each reported at the table's path, that the
    /// `#[from(Table::column)]` fields a write leaves out belong to joined
    /// tables. Only the compiler can tell that an alias or a longer path is
    /// the base, whose columns are all written.
    pub(super) fn foreign_check(&self) -> TokenStream {
        self.fields
            .iter()
            .filter(|field| self.base_column(&field.kind).is_none())
            .filter_map(|field| match &field.kind {
                FieldKind::From {
                    table,
                    column,
                    source,
                } if may_be_base(source.as_ref()) => Some((field, table, column, source)),
                _ => None,
            })
            .map(|(field, table, column, source)| {
                let found = self.source_of(table, source.as_ref(), &self.admits(field));
                let message = format!(
                    "`{column}` is a column of the model's own table, named through another path \
                     than `entity`'s: write `#[from({column})]`, so that it is written too"
                );

                quote_spanned! {table.span()=>
                    const _: () = ::core::assert!(#found != 0, #message);
                }
            })
            .collect()
    }

    /// Whether the model says which row of the base it is: it has `#[id]`
    /// fields and its rows are not groups.
    pub(super) fn keyed_model(&self, fields: &[BaseField<'_>]) -> bool {
        self.grouped_by().is_none() && fields.iter().any(|f| f.field.id.is_some())
    }

    /// The field that makes the model's rows groups of the base's, and what
    /// it is.
    fn grouped_by(&self) -> Option<(&ModelField, &'static str)> {
        self.fields.iter().find_map(|field| match field.kind {
            FieldKind::Aggregate { .. } => Some((field, "an aggregate")),
            _ if field.group => Some((field, "a `#[group_by]` key")),
            _ => None,
        })
    }

    /// Refuses `option` on a model whose rows are groups of the base's.
    pub(super) fn writes_rows(&self, option: &WriteOption, span: Span) -> syn::Result<()> {
        match self.grouped_by() {
            None => Ok(()),
            Some((field, what)) => Err(syn::Error::new(
                span,
                format!(
                    "`{}` writes rows of the table, but `{}` is {what}: the model's rows are \
                     groups, which no table row stands for",
                    option.keyword(),
                    field.ident,
                ),
            )),
        }
    }

    /// The const check that the `#[id]` fields are the base's key, reported
    /// at the first of them.
    pub(super) fn id_check(&self, fields: &[BaseField<'_>]) -> TokenStream {
        let mut ids = fields.iter().filter(|f| f.field.id.is_some()).peekable();
        let Some(span) = ids.peek().and_then(|f| f.field.id) else {
            return TokenStream::new();
        };
        let names = ids.map(BaseField::name);
        let check = id_check(&self.ms, &self.base, names, &ids_message(&self.ident), span);

        quote!(const _: () = { #check };)
    }

    /// The const checks, each reported at its column, that the base has the
    /// columns `parent` supplies.
    pub(super) fn parent_columns(&self, parent: &[Ident]) -> TokenStream {
        let base = &self.base;

        parent
            .iter()
            .map(|column| {
                let handle = self.handle(&quote!(#base), column);

                quote_spanned!(column.span()=> const _: () = { let _ = #handle; };)
            })
            .collect()
    }
}

/// Refuses two fields of one column: a statement names a column once, and
/// the fields may hold different values.
pub(super) fn written_once(fields: &[BaseField<'_>]) -> syn::Result<()> {
    for (n, f) in fields.iter().enumerate() {
        if let Some(earlier) = fields[..n].iter().find(|e| e.name() == f.name()) {
            return Err(syn::Error::new(
                f.column.span(),
                format!(
                    "`{}` and `{}` both hold the column `{}`, so a write has two values for it; \
                     keep one",
                    earlier.field.ident,
                    f.field.ident,
                    f.name(),
                ),
            ));
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests;
