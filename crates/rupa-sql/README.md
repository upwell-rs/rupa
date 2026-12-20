# rupa-sql

## Role

Renders `rupa-core` IR to SQL text plus bound parameters for Postgres, MySQL
and SQLite. Values are never interpolated. SQL text is static, except for what
`raw().ident(..)` (quoted) and `raw().sql_unchecked(..)` (written as it is) add
to raw SQL at run time.

## Usage

Drivers call `render_cached(statement, dialect)` and send the SQL with its
parameters; `render_tx` renders transaction control. When the result's `keep` is
`Keep::Once`, its text was made at run time: prepare it without keeping the
statement.

Upserts render as `ON CONFLICT .. DO UPDATE SET c = EXCLUDED.c` on
PostgreSQL and SQLite. On MySQL (8.0.19+, the minimum) they use the row-alias form,
`ON DUPLICATE KEY UPDATE c = rupa_excluded.c`. MySQL renders only a target
the builder proved to be the sole unique key; any other target fails with
`ConflictError::AmbiguousTarget` (see `docs/upserts.md`).

Aggregates render with one result type on every dialect: an integer `SUM`
is cast back to `bigint` on PostgreSQL (MySQL's `DECIMAL` sum is checked
when read), and `AVG` casts its values to `double precision`. A
`Statement::Count` (the count of a grouped select's groups) renders as
`SELECT COUNT(*) FROM (..) AS "counted"`. See `docs/aggregates.md`.

## Internal role

- `writer` is the dialect-neutral renderer, parameterized by a `Syntax` per
  dialect (`postgres`, `mysql`, `sqlite`).
- `cache` caches rendered SQL by statement shape (never by value), in a
  sharded LRU (`hashlink`). See `docs/design/caching.md`.
- `ddl` renders each `rupa_core::schema` operation to one DDL script per
  dialect, with typed `SchemaError`s for what a dialect cannot express. The
  script is one statement, plus a `COMMENT ON` per comment on PostgreSQL.
- `script` tokenizes SQL scripts per dialect and splits them into borrowed
  statement slices (`Script::parse`, then `statements()`), validating the
  whole script first. MySQL drivers split `script` input with it, and
  `rupa-migrate` layers its statement rules on its tokens. What cannot be
  split exactly is a typed `SplitError`, never guessed; on SQLite that is
  any `CREATE TRIGGER`, whose body holds unquoted `;`.
- `driver_error!` declares the error enum every SQL driver shares.

## Feature flags

None.
