//! A statement that names a column of a table it does not read is refused
//! before it is rendered, on every dialect and through the render cache,
//! also when that table has a column of the same name. The compiler refuses
//! such a column first; `.unscoped()` opts out of that check, leaving the
//! run-time one these tests cover.

#[path = "../../rupa-core/tests/fixtures/mod.rs"]
mod fixtures;

use fixtures::User;
use rupa_core::dialect::{MySql, Postgres, Sqlite};
use rupa_core::ir::{SourceId, TableRef};
use rupa_core::prelude::*;
use rupa_core::{Column, Dialect, Scalar, SourceError};
use rupa_sql::{RenderCache, RenderError, render_query};

const ACCOUNTS: TableRef = TableRef::with_schema("billing", "accounts");
const DIALECTS: [&dyn Dialect; 3] = [&Postgres, &MySql, &Sqlite];

/// Another table with columns named like `User`'s.
struct Account;

impl Account {
    const ID: Column<Account, i64, Scalar> = Column::scalar_in(ACCOUNTS, "id");
    const EMAIL: Column<Account, String, Scalar> = Column::scalar_in(ACCOUNTS, "email");
}

impl Relation for Account {
    const TABLE: TableRef = ACCOUNTS;
    const ID_COLUMNS: &'static [&'static str] = &[];
    const COLUMNS: &'static [rupa_core::ColumnMeta] = &[];
}

/// A relation whose handles record no table.
struct Anonymous;

impl Relation for Anonymous {
    const TABLE: TableRef = TableRef::new("anonymous");
    const ID_COLUMNS: &'static [&'static str] = &[];
    const COLUMNS: &'static [rupa_core::ColumnMeta] = &[];
}

impl Anonymous {
    const ID: Column<Anonymous, i64, Scalar> = Column::scalar("id");
}

fn account(column: &'static str) -> SourceError {
    SourceError::ForeignColumn {
        column,
        table: ACCOUNTS,
        row_source: SourceId(0),
        sources: Box::new([User::TABLE]),
    }
}

/// Renders `query` on every dialect, uncached and twice through a cache
/// (miss, then hit), and returns the one outcome they all agree on.
fn render_everywhere<R>(query: &Query<R>) -> Result<(), SourceError> {
    let mut outcomes = Vec::new();

    for dialect in DIALECTS {
        let cache = RenderCache::new(8);

        outcomes.push(render_query(query, dialect).map(drop));
        outcomes.push(cache.render(query.statement(), dialect).map(drop));
        outcomes.push(cache.render(query.statement(), dialect).map(drop));
    }

    let outcomes: Vec<Result<(), SourceError>> = outcomes
        .into_iter()
        .map(|outcome| {
            outcome.map_err(|error| match error {
                RenderError::Source(error) => *error,
                other => panic!("expected a source refusal, got {other:?}"),
            })
        })
        .collect();
    let first = outcomes[0].clone();

    assert!(
        outcomes.iter().all(|outcome| *outcome == first),
        "{outcomes:?}"
    );

    first
}

#[test]
fn a_select_filtered_on_another_tables_column_is_refused() {
    let own = select::<User>().filter(User::ID.eq(5)).all();
    let foreign = select::<User>().filter(Account::ID.eq(5).unscoped()).all();
    let ordered = select::<User>()
        .order_by(Account::ID.asc().unscoped())
        .all();
    let exists = select::<User>()
        .filter(Account::EMAIL.eq("a").unscoped())
        .exists();

    assert_eq!(render_everywhere(&own), Ok(()));
    assert_eq!(render_everywhere(&foreign), Err(account("id")));
    assert_eq!(render_everywhere(&ordered), Err(account("id")));
    assert_eq!(render_everywhere(&exists), Err(account("email")));
}

#[test]
fn an_update_with_another_tables_column_is_refused() {
    let own = update::<User>()
        .set_expr(User::NICKNAME, User::EMAIL)
        .filter(User::ID.eq(5))
        .affected();
    let assigned = update::<User>()
        .set_expr(User::EMAIL, Account::EMAIL.unscoped())
        .filter(User::ID.eq(5))
        .affected();
    let filtered = update::<User>()
        .set(User::ACTIVE, &false)
        .filter(Account::ID.eq(5).unscoped())
        .affected();

    assert_eq!(render_everywhere(&own), Ok(()));
    assert_eq!(render_everywhere(&assigned), Err(account("email")));
    assert_eq!(render_everywhere(&filtered), Err(account("id")));
}

#[test]
fn a_delete_filtered_on_another_tables_column_is_refused() {
    let own = delete::<User>().filter(User::ID.eq(5)).affected();
    let foreign = delete::<User>()
        .filter(Account::ID.eq(5).unscoped())
        .affected();

    assert_eq!(render_everywhere(&own), Ok(()));
    assert_eq!(render_everywhere(&foreign), Err(account("id")));
}

#[test]
fn an_upsert_assigning_another_tables_column_is_refused() {
    let sample = User::sample();
    let upsert = |assignment| {
        insert::<User>()
            .values(&sample)
            .on_conflict(User::ID)
            .do_update_set(assignment)
            .affected()
    };
    let own = upsert(User::EMAIL.to(excluded(User::EMAIL)));
    let foreign = upsert(User::EMAIL.to(Account::EMAIL.unscoped()));

    assert_eq!(render_query(&own, &Postgres).map(drop).unwrap(), ());
    let rendered = render_query(&foreign, &Postgres).map(drop);
    assert!(
        matches!(&rendered, Err(RenderError::Source(e)) if *e == Box::new(account("email"))),
        "{rendered:?}"
    );
}

#[test]
fn a_dynamic_column_is_checked_by_the_table_it_records() {
    let own = select::<User>()
        .filter(Column::dynamic::<i64>(User::TABLE, "id").eq(5).unscoped())
        .all();
    let foreign = select::<User>()
        .filter(Column::dynamic::<i64>(ACCOUNTS, "id").eq(5).unscoped())
        .all();

    assert_eq!(render_everywhere(&own), Ok(()));
    assert_eq!(render_everywhere(&foreign), Err(account("id")));
}

#[test]
fn a_column_that_records_no_table_belongs_to_the_source_it_names() {
    let query = select::<User>()
        .filter(Anonymous::ID.eq(5).unscoped())
        .all();

    assert_eq!(render_everywhere(&query), Ok(()));
}

#[test]
fn a_refused_statement_leaves_the_cache_untouched() {
    let cache = RenderCache::new(8);
    let foreign = select::<User>().filter(Account::ID.eq(5).unscoped()).all();
    let refused = cache.render(foreign.statement(), &Postgres);
    let stats = cache.stats();

    assert!(refused.is_err());
    assert_eq!(
        (stats.hits, stats.misses, stats.bypassed, stats.entries),
        (0, 0, 0, 0)
    );
}
