//! The columns by which a model's own row refers to a row it joins, for the
//! checks `#[derive(Model)]` makes in constants. Generated code's; not public
//! API.

use crate::column::__private::{holds_field, is_supplied};
use crate::column::ColumnMeta;
use crate::custom::str_eq;
use crate::join::{JoinTo, Rel, Rev};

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

/// Whether the row that `link` joins supplies the column of the field `field`
/// of the entity with `columns`.
pub const fn links_supply(link: &Joined, columns: &[ColumnMeta], field: &str) -> bool {
    is_supplied(&[link], columns, field)
}

/// Whether the rows that `a` and `b` join both supply a column.
pub const fn links_overlap(a: &Joined, b: &Joined) -> bool {
    let mut i = 0;

    while i < a.len() {
        let mut j = 0;

        while j < b.len() {
            if str_eq(a[i].1, b[j].1) {
                return true;
            }

            j += 1;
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
/// One that an insert can't do without counts as written, since the check of
/// the required fields asks for it.
pub const fn holds_links(
    link: &Joined,
    columns: &[ColumnMeta],
    fields: &[&str],
    inserted: &[&Joined],
) -> bool {
    let mut i = 0;

    while i < columns.len() {
        let field = columns[i].field;
        let is_optional = columns[i].nullable || columns[i].generated.is_some();

        if is_optional
            && links_supply(link, columns, field)
            && !holds_field(fields, field)
            && !is_supplied(inserted, columns, field)
        {
            return false;
        }

        i += 1;
    }

    true
}
