//! Derive macros for RUPA. Use them through the `rupa` crate.
//!
//! - `#[derive(Entity)]`: table mapping (`Entity`, `FromRow`), and the
//!   capabilities named in `#[entity(..)]`. No read-by-id or write surface
//!   without them.
//!   `insert` and `update` also make the entity its own whole-row write shape.
//! - `#[derive(Insertable)]`, `#[derive(Updatable)]`: separate write shapes,
//!   one trait impl each. Inserting needs a shape and the entity's `insert`
//!   capability.
//!
//! - `#[derive(EnumValue)]`: an enum without data as a column type, stored
//!   as its variants' labels.
//! - `#[derive(Composite)]`: a struct as a PostgreSQL composite column
//!   type, stored field by field.
//!
//! - `table!`: a typed table snapshot with no row type (`Relation`).
//! - `schema_change!`: a migration written as steps (`PlannedMigration`).
//!
//! Generated code refers to `::rupa`. Every macro takes another root:
//! `#[rupa(crate = path)]` on a derive's item, before `table!`'s marker and
//! before `on!`'s condition; `crate = path` in the arguments of
//! `#[repository]`, `#[query]` and `#[function]`.

use proc_macro::TokenStream;
use syn::{DeriveInput, parse_macro_input};

mod capability;
mod column;
mod composite;
mod dsl;
mod dsl_fn;
mod entity;
mod enum_value;
mod filter;
mod foreign_key;
mod model;
mod on;
mod query;
mod read_model;
mod relation;
mod repository;
mod schema_change;
mod table;

fn run(
    input: TokenStream,
    f: fn(DeriveInput) -> syn::Result<proc_macro2::TokenStream>,
) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    f(input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

#[doc = include_str!("doc/derive_entity.md")]
#[proc_macro_derive(Entity, attributes(entity, id, column, rupa))]
pub fn derive_entity(input: TokenStream) -> TokenStream {
    run(input, entity::derive)
}

#[doc = include_str!("doc/derive_insertable.md")]
#[proc_macro_derive(Insertable, attributes(insertable, id, column, rupa))]
pub fn derive_insertable(input: TokenStream) -> TokenStream {
    run(input, capability::insertable)
}

#[doc = include_str!("doc/derive_updatable.md")]
#[proc_macro_derive(Updatable, attributes(updatable, id, column, rupa))]
pub fn derive_updatable(input: TokenStream) -> TokenStream {
    run(input, capability::updatable)
}

#[doc = include_str!("doc/query.md")]
#[proc_macro_attribute]
pub fn query(attr: TokenStream, item: TokenStream) -> TokenStream {
    query::query_fn(attr.into(), item.into())
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

#[doc = include_str!("doc/repository.md")]
#[proc_macro_attribute]
pub fn repository(attr: TokenStream, item: TokenStream) -> TokenStream {
    let item: proc_macro2::TokenStream = item.into();
    repository::repository(attr.into(), item.clone())
        .unwrap_or_else(|e| {
            let mut out = e.into_compile_error();
            out.extend(repository::strip_query_attrs(item));
            out
        })
        .into()
}

#[doc = include_str!("doc/derive_filter.md")]
#[proc_macro_derive(Filter, attributes(filter, rupa))]
pub fn derive_filter(input: TokenStream) -> TokenStream {
    run(input, filter::derive)
}

#[doc = include_str!("doc/derive_enum_value.md")]
#[proc_macro_derive(EnumValue, attributes(enum_value, rupa))]
pub fn derive_enum_value(input: TokenStream) -> TokenStream {
    run(input, enum_value::derive)
}

#[doc = include_str!("doc/derive_composite.md")]
#[proc_macro_derive(Composite, attributes(composite, rupa))]
pub fn derive_composite(input: TokenStream) -> TokenStream {
    run(input, composite::derive)
}

#[doc = include_str!("doc/derive_model.md")]
#[proc_macro_derive(
    Model,
    attributes(
        model,
        from,
        group_by,
        count,
        count_distinct,
        sum,
        avg,
        min,
        max,
        inner_join,
        left_join,
        loaded,
        id,
        rupa
    )
)]
pub fn derive_model(input: TokenStream) -> TokenStream {
    run(input, read_model::derive)
}

#[doc = include_str!("doc/on.md")]
#[proc_macro]
pub fn on(input: TokenStream) -> TokenStream {
    on::on(input.into())
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

#[doc = include_str!("doc/table.md")]
#[proc_macro]
pub fn table(input: TokenStream) -> TokenStream {
    table::table(input.into())
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// A migration written as steps: the whole of one migration file.
///
/// ```ignore
/// //! Create the tags table.
/// use rupa::VarChar;
///
/// rupa::schema_change! {
///     pub CreateTags;
///
///     up {
///         /// Labels attached to notes.
///         #[derive(serde::Serialize)]
///         create_table "tags" {
///             #[id(generated)] id: i64,
///             #[column(references = "notes"."id", on_delete = cascade)] note_id: i64,
///             #[comment = "Shown in lists"] label: VarChar<64>,
///         }
///         create_unique_index "tags_note_label" on "tags" (note_id, label);
///         alter_table "notes" {
///             add slug: Option<String>;
///             rename body to content;
///         }
///     }
///
///     down { drop_table "tags"; }
/// }
/// ```
///
/// It expands to the struct, which is a `PlannedMigration`: each step is one
/// call of a `Plan` builder, so a plan written by hand has the same checksum.
/// Without `down` the migration can't be reverted. `rupa-build` reads the
/// same file, so the entities it generates follow without a build of the
/// migration.
///
/// The steps, each ended with `;` or a block:
///
/// | Step | |
/// |---|---|
/// | `create_table "t" { .. }`, `drop_table "t"`, `rename_table "t" to "u"` | columns as the fields of `table!` |
/// | `alter_table "t" { add c: T; rename c to d; drop c; }` | |
/// | `create_index "i" on "t" (c, d)`, `create_unique_index ..`, `drop_index "i" on "t"` | |
/// | `add_unique "u" on "t" (c, d)` | a unique constraint |
/// | `create_type "t" enum E { A, B }`, `create_type "t" struct S { f: Option<T> }` | `E` and `S` are types of later steps |
/// | `alter_type "t" { .. }`, `rename_type enum "t" to "u"`, `drop_type enum "t"` | |
/// | `sql ".."` | |
/// | `transaction { .. }` | the steps commit together; those outside a block form transactions of their own |
///
/// A name in quotes may have a schema: `"app"."tags"`. A column's type is a
/// Rust type rupa knows by its name (an alias doesn't compile), an enum or
/// struct the migration created before, or a type the database has:
/// `type "order_status"`, `set "order_status"`.
///
/// Columns take `#[id]`, `#[id(generated)]`, `#[comment = ".."]` and
/// `#[column(name, json, default, references, on_delete)]`. A default is SQL
/// in quotes, or `default = now`: the time of the insert in UTC, on a
/// `NaiveDate`, `NaiveTime`, `NaiveDateTime` or `DateTime<Utc>`.
/// `default = verbatim("..")` is SQL that SQLite doesn't refuse, for a raw
/// `CURRENT_TIMESTAMP` in a migration that is already applied. All other
/// attributes and doc comments, on tables, columns and types, go to the
/// entities and types generated from the schema, where their paths resolve;
/// `#[entity(..)]` takes the table's capabilities. They are
/// `ENTITY_ATTRIBUTES` on the struct and no part of the checksum. A doc
/// comment on any other step, `alter_table` among them, is about the step
/// and goes nowhere.
///
/// `#[rupa(crate = path)]` before the name takes another crate root.
#[proc_macro]
pub fn schema_change(input: TokenStream) -> TokenStream {
    schema_change::expand(input.into())
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// A dialect-aware DSL function; use as `#[rupa::dsl::function]`.
/// See the `dsl_fn` module docs for the generated items.
#[proc_macro_attribute]
pub fn function(attr: TokenStream, item: TokenStream) -> TokenStream {
    dsl_fn::function(attr.into(), item.into())
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}
