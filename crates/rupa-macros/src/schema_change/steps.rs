//! The call of a `Plan` builder each step is.

use proc_macro2::TokenStream;
use quote::quote;
use rupa_schema_syntax::{
    Column, CreateIndex, CreateTable, CreateType, Created, OnDelete, Position, References, Step,
    TypeChange,
};
use syn::LitStr;

use super::columns;
use super::names::{Paths, unknown};

/// The call `step` is, `.` included.
pub fn call(step: &Step, paths: &Paths) -> syn::Result<TokenStream> {
    let schema = &paths.schema;

    Ok(match step {
        Step::CreateTable(table) => create_table(table, paths)?,
        Step::DropTable(table) => {
            let table = paths.table(table);

            quote!(.drop_table(#table))
        }
        Step::RenameTable { table, to, .. } => {
            let table = paths.table(table);

            quote!(.rename_table(#table, #to))
        }
        Step::CommentTable { table, comment, .. } => {
            let table = paths.table(table);

            quote!(.comment_table(#table, ::core::option::Option::Some(#comment)))
        }
        Step::AddColumn { table, column, .. } => {
            let table = paths.table(table);
            let column = columns::def(column, paths)?;

            quote!(.add_column_to(#table, #column))
        }
        Step::DropColumn { table, column, .. } => {
            let table = paths.table(table);

            quote!(.drop_column(#table, #column))
        }
        Step::RenameColumn {
            table, from, to, ..
        } => {
            let table = paths.table(table);

            quote!(.rename_column(#table, #from, #to))
        }
        Step::CreateIndex(index) => create_index(index, paths),
        Step::DropIndex { name, table, .. } => {
            let table = paths.table(table);

            quote!(.drop_index(#table, #name))
        }
        Step::AddUnique {
            name,
            table,
            columns,
            ..
        } => {
            let table = paths.table(table);
            let columns = untyped(columns, paths);

            quote!(.add_constraint(#table, #schema::Unique::new(#name, #columns)))
        }
        Step::CreateType(ty) => create_type(ty, paths)?,
        Step::AlterType { ty, change, .. } => {
            let ty = paths.ty(ty);
            let change = type_change(change, paths)?;

            quote!(.alter_type(#ty, #schema::TypeChange::#change))
        }
        Step::RenameType { ty, kind, to, .. } => {
            let ty = paths.ty(ty);
            let kind = paths.kind(*kind)?;

            quote!(.rename_type(#ty, #kind, #to))
        }
        Step::DropType { ty, kind, .. } => {
            let ty = paths.ty(ty);
            let kind = paths.kind(*kind)?;

            quote!(.drop_type(#ty, #kind))
        }
        Step::Sql(sql) => quote!(.sql(#sql)),
        Step::Commit => quote!(.commit()),
        _ => return Err(unknown("step")),
    })
}

fn create_table(table: &CreateTable, paths: &Paths) -> syn::Result<TokenStream> {
    let schema = &paths.schema;
    let name = paths.table(&table.name);
    let columns = table
        .columns
        .iter()
        .map(|column| columns::def(column, paths))
        .collect::<syn::Result<Vec<_>>>()?;
    let keys: Vec<&LitStr> = table
        .columns
        .iter()
        .filter(|column| column.key.is_some())
        .map(|column| &column.name)
        .collect();
    let primary_key = (!keys.is_empty()).then(|| quote!(.primary_key([#(#keys),*])));
    let foreign_keys = table
        .columns
        .iter()
        .filter_map(|column| Some(foreign_key(column, column.references.as_ref()?, paths)))
        .collect::<syn::Result<Vec<_>>>()?;
    let comment = table
        .comment
        .as_ref()
        .map(|comment| quote!(.comment(#comment)));

    Ok(quote! {
        .create_table(
            #schema::Table::at(#name)
                #(.column(#columns))*
                #primary_key
                #(.foreign_key(#foreign_keys))*
                #comment
        )
    })
}

fn foreign_key(
    column: &Column,
    references: &References,
    paths: &Paths,
) -> syn::Result<TokenStream> {
    let Paths { root, schema, .. } = paths;
    let own = &column.name;
    let table = paths.table(&references.table);
    let other = &references.column;
    let on_delete = references
        .on_delete
        .map(|action| {
            let action = match action {
                OnDelete::NoAction => quote!(NoAction),
                OnDelete::Restrict => quote!(Restrict),
                OnDelete::Cascade => quote!(Cascade),
                OnDelete::SetNull => quote!(SetNull),
                _ => return Err(unknown("`on_delete` action")),
            };

            Ok(quote!(.on_delete(#schema::ReferentialAction::#action)))
        })
        .transpose()?;

    Ok(quote! {
        #schema::ForeignKey::new(
            [#own],
            #root::__macro_support::Reference { table: #table, columns: &[#other] },
        ) #on_delete
    })
}

fn create_index(index: &CreateIndex, paths: &Paths) -> TokenStream {
    let schema = &paths.schema;
    let name = &index.name;
    let table = paths.table(&index.table);
    let columns = untyped(&index.columns, paths);
    let unique = index.unique.then(|| quote!(.unique()));

    quote!(.create_index(#schema::Index::new(#name, #table, #columns) #unique))
}

/// `columns` as the parts of a key, whose types the steps before tell.
fn untyped(columns: &[LitStr], paths: &Paths) -> TokenStream {
    let schema = &paths.schema;

    quote!([#(#schema::IndexColumn::untyped(#columns)),*])
}

fn create_type(ty: &CreateType, paths: &Paths) -> syn::Result<TokenStream> {
    let root = &paths.root;
    let ident = &ty.item.ident;
    let derived = match ty.created {
        Created::Enum(_) => quote!(EnumValue),
        Created::Composite(_) => quote!(Composite),
        _ => return Err(unknown("kind of type")),
    };

    Ok(quote!(.create_type(<#ident as #root::__macro_support::#derived>::TYPE)))
}

/// The variant of `TypeChange` that `change` is.
fn type_change(change: &TypeChange, paths: &Paths) -> syn::Result<TokenStream> {
    let schema = &paths.schema;

    Ok(match change {
        TypeChange::AddValue {
            value, position, ..
        } => {
            let position = match position {
                Position::Last => quote!(Last),
                Position::Before(label) => quote!(Before(#label)),
                Position::After(label) => quote!(After(#label)),
                _ => return Err(unknown("position")),
            };

            quote! {
                AddValue { value: #value, position: #schema::ValuePosition::#position }
            }
        }
        TypeChange::RenameValue { from, to, .. } => {
            quote!(RenameValue { from: #from, to: #to })
        }
        TypeChange::AddField { name, ty, .. } => {
            let ty = columns::column_type(ty, paths)?;

            quote!(AddAttribute { name: #name, ty: #ty })
        }
        TypeChange::RenameField { from, to, .. } => {
            quote!(RenameAttribute { from: #from, to: #to })
        }
        TypeChange::DropField(name) => quote!(DropAttribute { name: #name }),
        TypeChange::ChangeField { name, ty, .. } => {
            let ty = columns::column_type(ty, paths)?;

            quote!(AlterAttribute { name: #name, ty: #ty })
        }
        _ => return Err(unknown("change of a type")),
    })
}
