//! Which keys of a `#[query]` go with `get`, `insert`, `update`, `delete`
//! and `upsert`.

use super::attr::{Crud, QueryAttr};

/// Why `returning` is refused on a query that writes no rows.
const RETURNING_REFUSED: &str = "`returning` applies to `insert`, `update` and `upsert`";

/// Refuses the keys that the statement `attr` asks for does not take.
pub(super) fn validate_crud(attr: &QueryAttr) -> syn::Result<()> {
    let span = attr.span.unwrap();
    let has_select_keys = !attr.order_by.is_empty()
        || attr.having.is_some()
        || attr.count.is_some()
        || attr.limit.is_some()
        || attr.offset.is_some()
        || attr.page.is_some()
        || attr.after.is_some()
        || attr.sql.is_some();
    let upsert = matches!(attr.crud, Some((Crud::Upsert, _)));
    if !upsert {
        let stray = attr
            .upsert_target
            .as_ref()
            .map(|(_, s)| *s)
            .or(attr.upsert_action.as_ref().map(|(_, s)| *s));
        if let Some(s) = stray {
            return Err(syn::Error::new(
                s,
                "`on`, `on_constraint`, `update = ..` and `do_nothing` apply to `upsert`",
            ));
        }
    }

    match attr.crud {
        None if attr.returning => Err(syn::Error::new(span, RETURNING_REFUSED)),
        Some((Crud::Upsert, s)) => {
            if has_select_keys || attr.filter.is_some() {
                Err(syn::Error::new(
                    s,
                    "`upsert` cannot be combined with `filter`, `order_by`, `limit`, `offset` or `sql`",
                ))
            } else if attr.upsert_target.is_none() {
                Err(syn::Error::new(
                    s,
                    "an `upsert` names its conflict target: `on = field`, `on = (a, b)` or \
                     `on_constraint = \"name\"`",
                ))
            } else if attr.upsert_action.is_none() {
                Err(syn::Error::new(
                    s,
                    "an `upsert` says what a conflict does: `update = field`, `update = (a, b)` or \
                     `do_nothing`",
                ))
            } else {
                Ok(())
            }
        }
        None => Ok(()),
        Some((Crud::Delete, s)) => {
            if has_select_keys || attr.returning {
                Err(syn::Error::new(
                    s,
                    "`delete` takes `entity` and optionally `filter`; nothing else",
                ))
            } else if attr.filter.is_some() && attr.entity.is_none() {
                Err(syn::Error::new(
                    s,
                    "a filtered `delete` names its entity: `#[query(delete, entity = T, filter = ..)]`",
                ))
            } else {
                Ok(())
            }
        }
        Some((c, s)) => {
            let name = match c {
                Crud::Get => "get",
                Crud::Insert => "insert",
                Crud::Update => "update",
                Crud::Delete | Crud::Upsert => unreachable!(),
            };
            if has_select_keys || attr.filter.is_some() {
                Err(syn::Error::new(
                    s,
                    format!(
                        "`{name}` cannot be combined with `filter`, `order_by`, `limit`, `offset` or `sql`"
                    ),
                ))
            } else if attr.returning && c == Crud::Get {
                Err(syn::Error::new(s, RETURNING_REFUSED))
            } else if attr.entity.is_some() && c != Crud::Insert {
                Err(syn::Error::new(
                    s,
                    format!("`{name}` takes its entity from the signature"),
                ))
            } else {
                Ok(())
            }
        }
    }
}
