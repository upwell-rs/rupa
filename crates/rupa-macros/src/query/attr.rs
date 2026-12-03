//! The `#[query(..)]` attribute grammar.

use std::collections::BTreeSet;

use proc_macro2::Span;
use syn::ext::IdentExt;
use syn::parse::{Parse, ParseStream};
use syn::{Ident, LitInt, LitStr, Token, Type};

use crate::dsl::{self, Expr};

pub enum Count {
    Param(Ident),
    Lit(LitInt),
}

pub struct OrderKey {
    /// `Entity` of `Entity::field`, in joins.
    pub(crate) entity: Option<syn::Path>,
    pub(crate) field: Ident,
    /// `count(Book::id)`: an aggregate call, in an aggregate query; `field`
    /// is then the function's name.
    pub(crate) call: Option<Expr>,
    pub(crate) desc: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum JoinKind {
    Inner,
    Left,
}

/// How a join finds its condition.
pub enum JoinOn {
    /// `on <expr>`
    Expr(Expr),
    /// `via Entity::relation`: a declared relation, by accessor.
    Via(syn::Path),
    /// Neither: the one declared relation to an earlier source.
    Inferred,
}

pub struct JoinSpec {
    pub(crate) kind: JoinKind,
    pub(crate) entity: syn::Path,
    /// `as name`: how fields of this source are written (`name::field`).
    pub(crate) alias: Option<Ident>,
    pub(crate) on: JoinOn,
}

/// A CRUD operation declared with a flag: `#[query(get)]`, `#[query(insert)]` ..
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Crud {
    Get,
    Insert,
    Update,
    Delete,
    Upsert,
}

/// What an upsert's conflict is on: `on = field | (a, b)` or
/// `on_constraint = "name"`.
pub enum UpsertTarget {
    Fields(Vec<Ident>),
    Constraint(LitStr),
}

/// What an upsert does with a conflicting row: `update = field | (a, b)` or
/// `do_nothing`.
pub enum UpsertAction {
    Update(Vec<Ident>),
    Nothing,
}

/// The most fields `on = (..)` or `update = (..)` takes: the largest tuple
/// of column handles the upsert builder accepts.
const MAX_FIELDS: usize = 8;

/// `field` or `(a, b, ..)`: one to [`MAX_FIELDS`] distinct fields.
fn parse_fields(input: ParseStream) -> syn::Result<Vec<Ident>> {
    if !input.peek(syn::token::Paren) {
        return Ok(vec![input.parse()?]);
    }

    let content;
    let paren = syn::parenthesized!(content in input);
    let fields = syn::punctuated::Punctuated::<Ident, Token![,]>::parse_terminated(&content)?;
    if fields.is_empty() {
        return Err(syn::Error::new(
            paren.span.join(),
            "expected at least one field",
        ));
    }

    let mut seen = BTreeSet::new();
    for (n, field) in fields.iter().enumerate() {
        if n == MAX_FIELDS {
            return Err(syn::Error::new(
                field.span(),
                format!("at most {MAX_FIELDS} fields"),
            ));
        }

        if !seen.insert(field) {
            return Err(syn::Error::new(
                field.span(),
                format!("`{field}` given twice"),
            ));
        }
    }

    Ok(fields.into_iter().collect())
}

#[derive(Default)]
pub struct QueryAttr {
    pub crud: Option<(Crud, Span)>,
    pub returning: bool,
    pub filter: Option<Expr>,
    /// `having = ..`: a condition on the groups of an aggregate query.
    pub having: Option<Expr>,
    /// `aggregate`: the rows are a `#[derive(Aggregate)]` struct, one per
    /// group; implied by `having`.
    pub aggregate: bool,
    /// `count`: the query returns the number of matching rows, an `i64`.
    pub count: Option<Span>,
    pub order_by: Vec<OrderKey>,
    pub limit: Option<Count>,
    pub offset: Option<Count>,
    /// `page = $p`: a `Page`, its limit and offset.
    pub page: Option<Ident>,
    /// `batches = n|$p`: the size of a streamed result's `Vec<T>` batches,
    /// with the key's span.
    pub batches: Option<(Count, Span)>,
    /// `after = $cursor`: where a `CursorPage` starts.
    pub after: Option<Ident>,
    pub sql: Option<LitStr>,
    pub entity: Option<Type>,
    /// `entity = T as name`: an alias for the first source of a join.
    pub entity_alias: Option<Ident>,
    pub joins: Vec<JoinSpec>,
    /// An upsert's `on` or `on_constraint`, with the key's span.
    pub upsert_target: Option<(UpsertTarget, Span)>,
    /// An upsert's `update` or `do_nothing`, with the key's span.
    pub upsert_action: Option<(UpsertAction, Span)>,
    /// Span of the whole attribute, for errors about combinations.
    pub span: Option<Span>,
    /// `crate = path`: the crate root of a free `#[query]` function.
    pub krate: Option<syn::Path>,
}

/// `as name`, if present.
pub(crate) fn parse_alias(input: ParseStream) -> syn::Result<Option<Ident>> {
    if input.peek(Token![as]) {
        input.parse::<Token![as]>()?;
        Ok(Some(input.parse()?))
    } else {
        Ok(None)
    }
}

/// `$param`.
fn parse_param(input: ParseStream, key: &str) -> syn::Result<Ident> {
    input.parse::<Token![$]>().map_err(|e| {
        syn::Error::new(
            e.span(),
            format!("`{key}` takes a parameter: `{key} = $param`"),
        )
    })?;

    input.parse()
}

pub(crate) fn parse_count(input: ParseStream) -> syn::Result<Count> {
    if input.peek(Token![$]) {
        input.parse::<Token![$]>()?;
        Ok(Count::Param(input.parse()?))
    } else {
        Ok(Count::Lit(input.parse().map_err(|e| {
            syn::Error::new(e.span(), "expected an integer literal or `$param`")
        })?))
    }
}

impl Parse for QueryAttr {
    /// A flag: a CRUD operation or `returning`.
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let mut attr = QueryAttr {
            span: Some(input.span()),
            ..Default::default()
        };
        let mut seen = BTreeSet::new();
        while !input.is_empty() {
            if input.peek(Token![crate]) {
                let key: Token![crate] = input.parse()?;

                input.parse::<Token![=]>()?;

                if attr.krate.is_some() {
                    return Err(syn::Error::new(key.span, "`crate` given twice"));
                }

                attr.krate = Some(input.parse()?);

                if !input.is_empty() {
                    input.parse::<Token![,]>()?;
                }

                continue;
            }

            let key: Ident = input.parse()?;
            let name = key.to_string();
            if !input.peek(Token![=]) {
                let crud = match name.as_str() {
                    "get" => Some(Crud::Get),
                    "insert" => Some(Crud::Insert),
                    "update" => Some(Crud::Update),
                    "delete" => Some(Crud::Delete),
                    "upsert" => Some(Crud::Upsert),
                    "aggregate" => {
                        if attr.aggregate {
                            return Err(syn::Error::new(key.span(), "`aggregate` given twice"));
                        }

                        attr.aggregate = true;
                        None
                    }
                    "count" => {
                        if attr.count.replace(key.span()).is_some() {
                            return Err(syn::Error::new(key.span(), "`count` given twice"));
                        }

                        None
                    }
                    "returning" => {
                        if attr.returning {
                            return Err(syn::Error::new(key.span(), "`returning` given twice"));
                        }

                        attr.returning = true;
                        None
                    }
                    "do_nothing" => {
                        match &attr.upsert_action {
                            Some((UpsertAction::Nothing, _)) => {
                                return Err(syn::Error::new(
                                    key.span(),
                                    "`do_nothing` given twice",
                                ));
                            }
                            Some((UpsertAction::Update(_), _)) => {
                                return Err(syn::Error::new(
                                    key.span(),
                                    "only one of `update = ..` and `do_nothing`",
                                ));
                            }
                            None => {}
                        }

                        attr.upsert_action = Some((UpsertAction::Nothing, key.span()));
                        None
                    }
                    _ => {
                        return Err(syn::Error::new(
                            key.span(),
                            "unknown `query` flag; expected `get`, `insert`, `update`, `delete`, `upsert`, \
                             `returning`, `do_nothing`, `aggregate` or `count` (or a `key = value`)",
                        ));
                    }
                };
                if let Some(c) = crud {
                    if attr.crud.is_some() {
                        return Err(syn::Error::new(
                            key.span(),
                            "only one of `get`, `insert`, `update`, `delete`, `upsert`",
                        ));
                    }

                    attr.crud = Some((c, key.span()));
                }

                if !input.is_empty() {
                    input.parse::<Token![,]>()?;
                }

                continue;
            }

            input.parse::<Token![=]>()?;
            let repeatable = matches!(name.as_str(), "order_by" | "inner_join" | "left_join");
            if !repeatable && !seen.insert(name.clone()) {
                return Err(syn::Error::new(key.span(), format!("`{name}` given twice")));
            }

            match name.as_str() {
                "filter" => attr.filter = Some(dsl::parse_expr(input)?),
                "having" => attr.having = Some(dsl::parse_expr(input)?),
                "inner_join" | "left_join" => {
                    let kind = if name == "inner_join" {
                        JoinKind::Inner
                    } else {
                        JoinKind::Left
                    };
                    let entity = input.call(syn::Path::parse_mod_style)?;
                    let alias = parse_alias(input)?;
                    let on = if dsl::peek_keyword(input, "on") {
                        input.call(Ident::parse_any)?;
                        JoinOn::Expr(dsl::parse_expr(input)?)
                    } else if dsl::peek_keyword(input, "via") {
                        input.call(Ident::parse_any)?;
                        JoinOn::Via(input.call(syn::Path::parse_mod_style)?)
                    } else {
                        JoinOn::Inferred
                    };
                    attr.joins.push(JoinSpec {
                        kind,
                        entity,
                        alias,
                        on,
                    });
                }
                "order_by" => {
                    let fork = input.fork();
                    let mut path = fork.call(syn::Path::parse_mod_style)?;
                    let call = if fork.peek(syn::token::Paren) {
                        Some(dsl::parse_expr(input)?)
                    } else {
                        input.call(syn::Path::parse_mod_style)?;
                        None
                    };
                    let field = path.segments.pop().expect("a path").into_value().ident;
                    path.segments.pop_punct();
                    let entity = (!path.segments.is_empty() && call.is_none()).then_some(path);
                    let desc = if input.peek(Ident) && !input.peek2(Token![=]) {
                        let dir: Ident = input.parse()?;
                        match dir.to_string().as_str() {
                            "asc" => false,
                            "desc" => true,
                            _ => {
                                return Err(syn::Error::new(
                                    dir.span(),
                                    "expected `asc` or `desc`",
                                ));
                            }
                        }
                    } else {
                        false
                    };
                    attr.order_by.push(OrderKey {
                        entity,
                        field,
                        call,
                        desc,
                    });
                }
                "limit" => attr.limit = Some(parse_count(input)?),
                "offset" => attr.offset = Some(parse_count(input)?),
                "page" => attr.page = Some(parse_param(input, "page")?),
                "batches" => attr.batches = Some((parse_count(input)?, key.span())),
                "after" => attr.after = Some(parse_param(input, "after")?),
                "sql" => attr.sql = Some(input.parse()?),
                "entity" => {
                    attr.entity = Some(input.parse()?);
                    attr.entity_alias = parse_alias(input)?;
                }
                "on" | "on_constraint" => {
                    if attr.upsert_target.is_some() {
                        return Err(syn::Error::new(
                            key.span(),
                            "only one of `on = ..` and `on_constraint = ..`",
                        ));
                    }

                    let target = if name == "on" {
                        UpsertTarget::Fields(parse_fields(input)?)
                    } else {
                        UpsertTarget::Constraint(input.parse()?)
                    };
                    attr.upsert_target = Some((target, key.span()));
                }
                "update" => {
                    if attr.upsert_action.is_some() {
                        return Err(syn::Error::new(
                            key.span(),
                            "only one of `update = ..` and `do_nothing`",
                        ));
                    }

                    attr.upsert_action =
                        Some((UpsertAction::Update(parse_fields(input)?), key.span()));
                }
                _ => {
                    return Err(syn::Error::new(
                        key.span(),
                        "unknown `query` key; expected `filter`, `having`, `inner_join`, `left_join`, `order_by`, \
                         `limit`, `offset`, `page`, `after`, `batches`, `sql`, `entity`, `on`, `on_constraint`, `update` or `crate`",
                    ));
                }
            }

            if !input.is_empty() {
                input.parse::<Token![,]>()?;
            }
        }

        attr.aggregate |= attr.having.is_some();
        if let Some(span) = attr.count
            && (attr.aggregate
                || !attr.order_by.is_empty()
                || attr.limit.is_some()
                || attr.offset.is_some()
                || attr.page.is_some()
                || attr.after.is_some())
        {
            return Err(syn::Error::new(
                span,
                "`count` returns the number of matching rows; it cannot be combined with `aggregate`, `having`, `order_by`, `limit`, `offset`, `page` or `after`",
            ));
        }

        if let Some(after) = &attr.after
            && attr.aggregate
        {
            return Err(syn::Error::new(
                after.span(),
                "a cursor page reads rows of the entity; an aggregate query pages with `page`, or `limit` and `offset`",
            ));
        }

        if let Some(call) = attr.order_by.iter().find_map(|k| k.call.as_ref())
            && !attr.aggregate
        {
            return Err(syn::Error::new(
                call.span(),
                "`order_by` takes a function call in an aggregate query (`aggregate`, or `having = ..`) only",
            ));
        }

        if attr.sql.is_some()
            && (attr.filter.is_some()
                || attr.aggregate
                || attr.count.is_some()
                || !attr.order_by.is_empty()
                || attr.limit.is_some()
                || attr.offset.is_some()
                || attr.page.is_some()
                || attr.after.is_some()
                || !attr.joins.is_empty())
        {
            return Err(syn::Error::new(
                attr.span.unwrap(),
                "`sql` is a complete query; it cannot be combined with `filter`, `having`, `aggregate`, `count`, joins, `order_by`, `limit` or `offset`",
            ));
        }
        if let Some(page) = &attr.page
            && (attr.limit.is_some() || attr.offset.is_some())
        {
            return Err(syn::Error::new(
                page.span(),
                "`page` gives the limit and the offset; drop `limit` and `offset`",
            ));
        }

        if let Some(after) = &attr.after
            && (attr.offset.is_some() || attr.page.is_some())
        {
            return Err(syn::Error::new(
                after.span(),
                "a cursor page starts after its cursor; it takes `limit`, not `offset` or `page`",
            ));
        }

        if let (Some(alias), true) = (&attr.entity_alias, attr.joins.is_empty()) {
            return Err(syn::Error::new(
                alias.span(),
                "an alias names a source of a join; this query has no joins",
            ));
        }

        if attr.crud.is_some() && !attr.joins.is_empty() {
            return Err(syn::Error::new(
                attr.span.unwrap(),
                "`get`, `insert`, `update`, `delete` and `upsert` work on one entity; joins are for selects",
            ));
        }

        validate_crud(&attr)?;
        Ok(attr)
    }
}

pub(crate) fn validate_crud(attr: &QueryAttr) -> syn::Result<()> {
    let span = attr.span.unwrap();
    let has_select_keys = !attr.order_by.is_empty()
        || attr.aggregate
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
        None if attr.returning => Err(syn::Error::new(
            span,
            "`returning` applies to `insert` and `upsert`",
        )),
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
            } else if attr.returning && c != Crud::Insert {
                Err(syn::Error::new(s, "`returning` applies to `insert`"))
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
