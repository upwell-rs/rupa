//! The columns by which a row refers to another one a write adds with it, for
//! the checks `#[derive(Model)]` makes in constants: a model's own row to one
//! it joins, and a listed row to the model's. Generated code's; not public API.

use crate::column::__private::{holds_field, is_supplied, refers_with};
use crate::column::ColumnMeta;
use crate::join::{Fwd, JoinTo, Rel, Rev};

/// The columns of a relation, paired: the joined row's first.
pub(super) type Joined = [(&'static str, &'static str)];

/// The columns of the one declared relation by which a row of `E` refers to
/// one of `J`, each of `J` with its `E` one.
pub const fn joined_link<J, E, R>() -> &'static Joined
where
    J: JoinTo<E, Rev, R>,
{
    J::LINK
}

/// [`joined_link`] through the relation `rel` names.
pub const fn joined_link_via<J, E, R>(rel: Rel<R>) -> &'static Joined
where
    J: JoinTo<E, Rev, R>,
{
    let _ = rel;

    J::LINK
}

/// The columns of the one declared relation by which a row of `C`, a listed
/// one, refers to one of `P`, each of `C` with its `P` one.
pub const fn list_link<C, P, R>() -> &'static [(&'static str, &'static str)]
where
    C: JoinTo<P, Fwd, R>,
{
    C::LINK
}

/// [`list_link`] through the relation `rel` names.
pub const fn list_link_via<C, P, R>(rel: Rel<R>) -> &'static [(&'static str, &'static str)]
where
    C: JoinTo<P, Fwd, R>,
{
    let _ = rel;

    C::LINK
}

/// Whether a row that one of `joined` joins supplies a column that a list
/// fills: the first of a pair of `list`, its [`list_link`].
pub const fn joins_fill(list: &[(&str, &str)], joined: &[&Joined]) -> bool {
    let mut i = 0;

    while i < list.len() {
        let mut j = 0;

        while j < joined.len() {
            if refers_with(joined[j], list[i].0) {
                return true;
            }

            j += 1;
        }

        i += 1;
    }

    false
}

/// Whether the row that `link` joins supplies the column of the field `field`
/// of the entity with `columns`.
pub const fn links_supply(link: &Joined, columns: &[ColumnMeta], field: &str) -> bool {
    is_supplied(&[link], columns, field)
}

/// Whether the rows that `a` and `b` join both supply a column.
pub const fn links_overlap(a: &Joined, b: &Joined) -> bool {
    let mut i = 0;

    while i < a.len() {
        if refers_with(b, a[i].1) {
            return true;
        }

        i += 1;
    }

    false
}

/// Whether every one of `columns` that `link` refers with can be `NULL`, as
/// it is when no row is joined.
pub const fn null_links(link: &Joined, columns: &[ColumnMeta]) -> bool {
    let mut i = 0;

    while i < columns.len() {
        if !columns[i].nullable && links_supply(link, columns, columns[i].field) {
            return false;
        }

        i += 1;
    }

    true
}

/// Whether an insert of the entity fields `fields`, and of the rows that
/// `inserted` join, writes every one of `columns` that `link` refers with.
pub const fn holds_links(
    link: &Joined,
    columns: &[ColumnMeta],
    fields: &[&str],
    inserted: &[&Joined],
) -> bool {
    let mut i = 0;

    while i < columns.len() {
        let field = columns[i].field;

        if links_supply(link, columns, field)
            && !holds_field(fields, field)
            && !is_supplied(inserted, columns, field)
        {
            return false;
        }

        i += 1;
    }

    true
}
