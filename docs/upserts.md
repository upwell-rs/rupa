# Upserts

An upsert is one statement that inserts a row, or handles the conflict when a
row with the same unique key already exists. It is atomic at every isolation
level: of two writers racing on one key, one inserts and the other updates
(or skips). PostgreSQL and SQLite render `INSERT .. ON CONFLICT`; MySQL
renders `INSERT .. ON DUPLICATE KEY UPDATE`.

## Don't read first and then write

```rust
// Wrong: two writers can both see `None` and both insert. One then fails on
// the unique key. With a counter, an increment is lost.
match select::<Setting>().filter(..).one().execute(&db)? {
    None => insert::<Setting>().values(&row).affected().execute(&db)?,
    Some(_) => update::<Setting>().set(..).filter(..).build().execute(&db)?,
};
```

Use an upsert in its place. The database checks the key and writes the row in
one step. The conformance suite runs concurrent writers against PostgreSQL
and MySQL to show that no write is lost and no duplicate-key error escapes
(`rupa_conformance::run_concurrent_upserts`).

## The builder

```rust
use rupa::prelude::*;
use rupa::excluded;

insert::<Setting>()
    .values(&row)                               // borrows the row, as `insert` does
    .on_conflict((Setting::STACK, Setting::KEY)) // or .on_constraint("settings_stack_key")
    .do_update((Setting::VALUE, Setting::UPDATED_AT))
    .affected();

insert::<Setting>()
    .values(&row)
    .on_conflict((Setting::STACK, Setting::KEY))
    .do_update_set([
        Setting::VALUE.to(excluded(Setting::VALUE)), // the proposed value
        Setting::HITS.to(0_i64),                     // a bound value
    ])
    .outcome();                                      // Query<Upserted>

insert::<Setting>().values(&row).on_conflict(Setting::KEY).do_nothing().returning_one();
```

- **The target** is one column of the entity, a tuple of columns, or a named
  unique constraint. A column of another entity does not compile. A conflict
  on any other unique key is still an error.
- **`do_update(cols)`** overwrites those columns with the proposed values.
  **`do_update_set(..)`** takes assignments (`E::FIELD.to(value)`). The value
  can be another column (the existing row), `excluded(E::FIELD)` (the
  proposed row) or a bound value, all of the field's type. JSON columns of
  either form (`Json<T>`, `#[column(json)]`) work the same way:
  `Doc::BODY.to(excluded(Doc::BODY))`. `excluded` of one is a document, so a
  text column is never set to it, nor a JSON column to `excluded` of a text one
  ([JSON columns](migrations.md#json-columns)). Each assignment sees
  the row as it was before the update. Both need the table's `update_columns` capability
  (`#[entity(update_columns)]`); every upsert needs `insert`.
- **`do_nothing()`** keeps the existing row.
- `excluded(..)` is accepted only in an upsert's update, and only for a column
  the insert sets. Any other use fails with a typed `ConflictError`.

## What comes back

| terminal | PostgreSQL, memory | SQLite | MySQL |
|---|---|---|---|
| `affected()` / `build::<u64>()` | 1 per inserted or updated row, 0 per skipped | same | 1 per inserted, skipped or unchanged row, 2 per updated |
| `build::<bool>()` | whether any row was written | same | `do_update`: always true; `do_nothing`: refused |
| `outcome()` → `Upserted` | `Inserted`, `Updated` or `Skipped` | `do_nothing`: `Inserted` or `Skipped`; `do_update`: refused | refused |
| `returning_one()` / `returning_all()` | the stored rows (none for a skipped one) | same | refused: no `RETURNING` |

The count is dialect-specific: it is the raw number the driver reports,
and rupa does not normalise it. A `bool` means "was a row written". A MySQL
`do_nothing` counts a skipped row 1, so its `bool` would read a skip as
written; rupa refuses it with `ConflictError::OutcomeUnknown` before it
runs.

PostgreSQL tells an inserted row from an updated one by `RETURNING (xmax = 0)`.
SQLite has no such column, so `outcome()` of a `do_update` upsert fails there
with `ConflictError::OutcomeUnknown` before it runs. rupa does not guess
which one happened; use `affected()` instead. MySQL reports only the affected-row count. rupa's
MySQL drivers connect with `CLIENT_FOUND_ROWS`, so an unchanged row counts 1
rather than 0. A count of 1 therefore means either inserted or left
unchanged, and the emulated `do_nothing` always counts 1, so `outcome()` is
refused on MySQL with `ConflictError::OutcomeUnknown`. `outcome()` covers exactly one row and returns nothing else: an insert of
several values has no such method, and a hand-built clause of several rows, or
one that also asks for `RETURNING` rows (`ConflictError::ReportWithReturning`),
is refused before it runs.

## Dialect rules

- **PostgreSQL** is the reference. The target table is aliased
  (`INSERT INTO "s"."t" AS "rupa_existing"`) and the existing row's columns
  are qualified by that alias, because `EXCLUDED` has the same columns. A
  table named `excluded` therefore works. SQLite renders the same alias.
- **SQLite** cannot name a constraint, so `on_constraint` fails with
  `ConflictError::ConstraintTarget`.
- **MySQL** has no conflict target: `ON DUPLICATE KEY UPDATE` fires on *any*
  unique key. rupa renders it only when the target is provably the only key
  the row can conflict on. Otherwise it fails with
  `ConflictError::AmbiguousTarget` and does not guess. "Provably" means two
  things. First, the entity declares its unique keys:
  `#[entity(unique_keys("settings_stack_key" = (stack, key)))]`, or
  `Relation::UNIQUE_KEYS` by hand. That list promises it is complete; an
  empty `unique_keys()` promises the primary key is the only key, which
  makes a composite primary key a provable target:
  `.on_conflict((Entry::STACK, Entry::KEY))` for `#[id] stack, #[id] key`,
  the parts in any order. Second,
  after the primary key is set aside (when it is a generated identity the
  insert leaves out), exactly one key remains, and it is the target. The
  proof is checked when the statement renders, against the insert as it is
  then: a clause moved onto another table's insert, or an insert that has
  since gained a key column, is refused like an unproven one.
  - The form is the row alias:
    `INSERT .. VALUES (..) AS rupa_excluded ON DUPLICATE KEY UPDATE c = rupa_excluded.c`.
    It needs MySQL 8.0.19, rupa's minimum MySQL version. rupa does not
    render the older `VALUES(c)` form, which is deprecated since 8.0.20.
  - MySQL applies assignments left to right, each one seeing the ones before.
    PostgreSQL's all see the old row. An assignment that reads a column an
    earlier assignment set would give a different result, so it is refused
    with `ConflictError::AssignmentOrder`.
  - MySQL cannot alias the target, so the existing row's columns are
    qualified by the table name. A table named `rupa_excluded` would collide
    with the row alias; it is refused with `ConflictError::ReservedTable`.
  - `do_nothing` is rendered as `first_column = table.first_column`, which leaves the row unchanged.
  - With several unique indexes on the table, concurrent upserts can
    deadlock on MySQL's gap locks (error 1213, `ER_LOCK_DEADLOCK`). The
    database rolls the victim statement back; retry it. The conformance
    suite retries a deadlocked statement a bounded number of times.
- **Memory** follows PostgreSQL. It enforces the declared unique keys
  (`NULL` never conflicts). `MemoryDb::unique_key` adds one to a table
  created by hand. Like PostgreSQL, an upsert that would update the same row
  twice fails. `on_constraint` names only a declared unique key: the
  backend does not infer a database's own names, such as PostgreSQL's
  `<table>_pkey`, and fails with `ConflictError::UnknownTarget`.

The statement cache keys on the whole conflict clause: target, action,
assignments, and whether MySQL may render it.

## Repositories

```rust
#[repository]
pub trait Settings {
    #[query(upsert, entity = Setting, on = (stack, key), update = value)]
    fn put(&self, s: &NewSetting) -> Result<u64, DatabaseError>;

    #[query(upsert, entity = Setting, on_constraint = "settings_stack_key", do_nothing)]
    fn put_if_absent(&self, s: &NewSetting) -> Result<Upserted, DatabaseError>;

    #[query(upsert, on = (stack, key), update = (value, hits), returning)]
    fn save(&self, s: &Setting) -> Result<Option<Setting>, DatabaseError>;
}
```

- Use `on = field | (a, b)` or `on_constraint = "name"`, and `update = field | (a, b)` or
  `do_nothing`. Each list takes at most 8 distinct fields.
- The entity is `entity = T`, or the parameter's type when that is the
  entity. A companion struct (an `Insertable` for the entity) needs
  `entity = T`.
- Results: `u64` or `bool` (affected rows, as above), `Upserted` (`outcome()`, for one
  row and without `returning`), or with `returning` the stored row(s). The
  parameter is borrowed (`&Row`, `&[Row]`).
