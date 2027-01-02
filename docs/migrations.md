# Migrations

Enable `migrations` and a supported driver: `sqlite` (bundled SQLite),
`sqlite-unbundled` (system SQLite), `postgres-sync` (the sync `postgres`
crate), `mysql` (the sync `mysql` crate), `postgres` (async, tokio-postgres) or
an async sqlx driver (`sqlx-postgres`, `sqlx-mysql`, `sqlx-sqlite`,
`sqlx-sqlite-unbundled`). Sync drivers need neither async nor runtime driver
selection.

`rupa-build` can also generate your entities from the migrations: see
[schema generation](schema-generation.md).

Every driver of an engine runs that engine's one session protocol
(`rupa_migrate::protocol`, which drivers implement through a small IO trait):
the same lock identity, reserved tables, checks and policies. So a native and
a sqlx runner on one database exclude each other and continue each other's
history, in either mode.

## Execution modes

Execution comes in two modes with identical names, selected by import, as
with Diesel's sync and async query traits: `rupa::migrate::sync` (feature
`sync`) and `rupa::migrate::asynchronous` (feature `async`). Each holds
`Session`, `Migration`, `Context`, `Apply`, `Inspect` and `Recover`; catalogs, plans, metadata,
errors and reports are shared at `rupa::migrate`. Neither mode is a default:
sync-only drivers (`sqlite`, `sqlite-unbundled`, `postgres-sync`, `mysql`)
enable `sync`, async drivers enable `async`, and a crate that only owns
migrations enables the mode its Rust bodies are written for.

```rust,ignore
use rupa::migrate::sync::Apply;

let report = catalog.apply(SqliteExecutor::open("app.db")?)?;
```

```rust,ignore
use rupa::migrate::asynchronous::Apply;

let report = catalog.apply(connection).await?;
```

With exactly one mode enabled, its six names are also re-exported at
`rupa::migrate` and the facade prelude brings `Apply`, `Inspect`, `Recover` and
`Session` into scope.
With both enabled, neither is re-exported, so the two `apply` methods can never
be ambiguous; import from the mode module. Because Cargo unifies features
across a build, a dependency that enables the other mode removes the root
names: libraries, and code built in workspaces that enable both, should import
from the mode modules.

Planned and SQL migrations (`Planned<T>`) and `migration_catalog!` catalogs
implement every enabled mode. A scripted Rust body implements the mode it is
written for; implementing both is the same body with `.await` added.
`Blocking(connection)` runs any sync session through the async contracts with
no added locking, for async applications on sync-only drivers.

```sh
cargo run -p rupa-example-app -- primary apply
cargo run -p rupa-example-app -- primary apply --url app.db
```

The example in [`examples/migrations`](../examples/migrations) is split like an
application: `db` owns entities and two migration directories, and `app` runs
the generated catalogs through the [operator commands](#operator-commands).
The numbered `migrations/` directory holds a SQL file, a single-file Rust
migration that normalizes titles through typed queries, a directory migration
with a private helper, and a planned migration that creates a table from a
shared entity. The timestamped `reporting/` stream holds a SQL file and an
imperative Rust migration. Passing a file makes history persist; a second
invocation skips installed work.

## Discovering a directory

`rupa-build` generates the catalog from file names at build time, so adding a
migration means adding a file:

```rust,ignore
// db/build.rs
fn main() -> Result<(), rupa_build::Error> {
    rupa_build::Migrations::new("primary").compile()
}

// db/src/lib.rs
pub mod migrations {
    rupa::migrate::include_migrations!("primary");
}

// app: the catalog is engine-independent and can be applied from any crate
use rupa::migrate::sync::Apply;
db::migrations::catalog()?.apply(SqliteExecutor::open("app.db")?)?;
```

| Entry | Meaning |
|---|---|
| `0001_create_notes.sql` | Planned SQL migration, version `1` |
| `0001_create_notes.down.sql` | Its down script, which makes it [reversible](#reverting) |
| `0002_normalize_titles.rs` | Scripted Rust migration; exports a unit struct `NormalizeTitles` implementing `Migration<S>` |
| `0003_add_slugs/mod.rs` (+ helpers) | Scripted Rust migration with private helper files beside its root |
| `0004_create_tags.rs` | Planned Rust migration; `CreateTags` implements `PlannedMigration` |
| `0005_pin_notes.rs` | Planned migration [written as steps](#schema_change) with `rupa::schema_change!`; it declares `PinNotes` |
| `snapshots/0003_notes_with_slugs.sql` | [Snapshot](#initializing-from-a-snapshot) at version `3`; `0003_notes_with_slugs.snapshot.sql` beside the incrementals is the same |
| `down/0001_create_notes.sql` | Down script of `0001_create_notes.sql`, the same as `0001_create_notes.down.sql` |

A down script lives beside its migration as `.down.sql` or in `down/` with
the migration's own file name; giving one migration both fails the build. It
pairs with the SQL migration of the same version and name,
and both files are inputs of one artifact, so editing either changes its
checksum. It may start with a description header, but not with frontmatter:
the migration's settings apply to both directions. A down file without its SQL
migration, or beside a Rust migration (which declares `down` in code), fails
the build. A scripted Rust migration is reversible when its `Migration` impl
defines `down`, and a planned one when its `PlannedMigration` impl does.

A snapshot is any migration shape (SQL, single-file Rust or directory) either
in `snapshots/` or named `.snapshot.sql` or `.snapshot.rs`. Its version may be
that of an incremental, but two snapshots may not share one, and a snapshot
has no down script.

Leading zeros are dropped for numbered versions, so `1_a.sql` and `001_b.sql`
collide at build time. Leading `--` (SQL) or `//!` (Rust) lines are the
description; they are excluded from the hashed and executed body, so rewording
them never changes a checksum. Without a header, the name (`create notes`) is
used.

From its first line starting with `rupa:`, the header is YAML frontmatter
instead of description, with the comment markers removed:

```sql
-- Index titles without blocking writes.
-- rupa:
--   policy: nontransactional
```

The flow form `-- rupa: { policy: nontransactional }` is the same document.
`policy` is `transactional` (the default) or `nontransactional` (see
[nontransactional migrations](#nontransactional-migrations)), and is part of
the checksum. Unknown keys or values and malformed YAML fail the build with the
parser's location. Only the migration root (its `.sql` file, `.rs` file or
`mod.rs`) declares frontmatter: a scripted directory migration's `.rs` helper
with a `rupa:` header fails the build, and a planned directory migration's
helpers and non-Rust helpers are never header-parsed. Unrecognized entries
fail the build; dotfiles are ignored. The build reruns
when the directory changes, so added or removed files never leave a stale catalog.

### What the checksum covers

Every migration's checksum covers its stream, version scheme, kind, version,
policy and whether it has a down body. What else it covers depends on the
migration:

| Migration | Checksum also covers | Editing an applied one |
|---|---|---|
| SQL (`.sql`, `.down.sql`) | its script and down script, after the description header | refused as `Changed` |
| Planned Rust (`PlannedMigration`) | the evaluated plan and down plan, which is exactly what runs | refused when the plan changes; refactors that keep the plan are fine |
| Scripted Rust (`Migration<S>`) | nothing: its code is never checksummed | allowed; changing its policy or adding a `down` is still refused |

A scripted migration is imperative code that can depend on anything when it
runs: the environment, `env!`, the clock, I/O or the database's state. Hashing
its source proved little, so, as with Flyway's Java migrations, `rupa-build`
identifies it by its metadata alone. Fixing a typo in an applied scripted
migration therefore never blocks `apply` or `validate`. The edit does not run
again on databases that already applied it, so keeping scripted code correct
for fresh databases is up to its developers. `status` marks such an entry
`code not checksummed`, and its JSON entry carries `"body_checksummed": false`.

Run-time behaviour is never covered, for any kind: a checksum identifies what
an artifact declares, not what its code does when it runs. Descriptions are
never covered either. A hand-written scripted migration that declares
`Metadata.inputs` still has those inputs hashed (see
[authoring](#authoring)).

### Scripted and planned Rust migrations

A Rust migration is one of two kinds, decided by the trait its type
implements:

- **Scripted** (`sync::Migration<S>` or `asynchronous::Migration<S>`):
  imperative code with arbitrary steps between queries. It is opaque, and its
  code is not checksummed: its metadata identifies it.
- **Planned** (`PlannedMigration`): a pure `plan()` returning SQL scripts and
  [schema operations](#schema-operations). The plan is evaluated once when the
  catalog is built; its checksum covers the plan itself, and exactly that plan
  is executed.

A migration is frozen history, but application entities keep changing. If a
scripted migration 2 queried the crate's `Note` and migration 7 later added a
column to it, migration 2 would select a column that does not yet exist on
every fresh database, and no checksum would notice, since a scripted
migration's code is never checksummed. `rupa-build` therefore rejects scripted
migrations that reach outside their own files:
`crate::` paths, `super::` above the migration root, `#[path]`, out-of-line
modules in single-file migrations, any `include*!` in a single-file migration,
and includes that leave a directory migration. Symbolic links are refused for
the same reason. Other files inside a directory migration, binary files
included, may be included freely. Hidden files and directories may not:
discovery skips them, so it can't refuse a symbolic link among them.
Attribute and macro arguments are checked at every depth too:
`#[derive(crate::Entity)]`, `format!("{}", include_str!(..))`,
`#[doc = include_str!(..)]` and `#[cfg_attr(.., path = ..)]` are refused like
their top-level forms, as is renaming an include macro (`use std::include_str
as seed;`). Declare
the tables a scripted migration needs locally with
[`rupa::table!`](#typed-tables-without-entities), and keep helpers inside a
directory migration. A migration that must read rows declares its table with
[`rupa::table!(.. as Row { .. })`](#typed-tables-without-entities), which also
emits the row type.

Planned migrations may use shared entities (`Table::of::<crate::Tag>()`), so
they are not checked. Drift is caught instead of prevented: if an entity
change alters an applied migration's plan, its checksum no longer matches and
`apply` refuses to continue. Declare the table locally with `rupa::table!`
instead, or replace the entity reference with the literal definition it used to
produce (`Table::named`, `ColumnDef::new`); the same plan keeps the same
checksum, whatever source produced it.

### `schema_change!`

A planned migration can also be written as steps. The macro makes the struct
and its `PlannedMigration` impl, one call to a file:

```rust,ignore
//! Let a note be pinned to the top of the list.

rupa::schema_change! {
    /// Adds `notes.pinned`.
    pub PinNotes;

    up {
        alter_table "notes" {
            /// Whether the note stays at the top of the list.
            #[column(default = "0")]
            add pinned: bool;
        }
    }

    down {
        alter_table "notes" {
            drop pinned;
        }
    }
}
```

Each step is one call of a `Plan` builder, so it has the checksum of the same
plan written by hand. Doc comments and attributes for generated code are not in
the checksum. Unlike other planned migrations, `rupa-build` can read it without
running it, to [generate entities](schema-generation.md#schema_change), where
the steps are listed.

### Typed tables without entities

`rupa::table!` declares a table snapshot with typed column handles and no row
struct. It is the recommended way for a migration to name a table, because the
snapshot is written inside the migration and never follows the application's
entity:

```rust,ignore
rupa::table!(Accounts = "main"."accounts" {
    #[id(generated)]
    id: i64,
    #[column(references = Owners)]
    owner_id: i64,
    nick: Option<VarChar<64>>,
    #[column(json)]
    prefs: Prefs,
});

impl PlannedMigration for BackfillNicks {
    fn plan(&self) -> Plan {
        Plan::new()
            .create_table(Table::of::<Accounts>())
            .create_index(Index::on("accounts_nick", Accounts::NICK).unique())
            .add_constraint(
                Accounts::TABLE,
                Check::on::<Accounts>("owner_known", Accounts::OWNER_ID.gt(0_i64)),
            )
    }
}
```

The grammar is `[#[doc]]* [vis] Marker = ["schema" .] "table" [as Row] { field, .. }`.
A field is `[attribute]* name: Type`, with the attributes of `#[derive(Entity)]`:
`#[id]`, `#[id(generated)]` and `#[column(name = "..", scalar, json, generated,
references = Other)]`, parsed by the same code as the derive (`references` needs a
target with exactly one id of the field's SQL type, checked at compile time; an
entity references a composite key with `#[entity(foreign_key(..))]`), so a table
snapshot and the entity it was copied from describe identical columns, and
`Table::of` of either has the same checksum. Several `#[id]` fields declare a
composite key. Anything else (`#[unique]`, `#[column(relation = ..)]`, which
needs a row type) is a compile error.

The macro emits a unit marker implementing `Relation` (the table, its id
columns and its `ColumnMeta`s, which `Entity` extends with row decoding) and
one handle constant per column, named like the derive's (`Accounts::NICK`).
Everything that only needs identity and columns takes a `Relation`:
`Table::of`, `ColumnDef::of`, `Index::on`, `Check::on`, `Unique::on`,
`ForeignKey::to`, `Plan::add_column`, and the `update`, `delete` and `insert`
builders. So a backfill is typed too, without a row struct:

```rust,ignore
update::<Accounts>()
    .set(Accounts::NICK, &Some(VarChar::new("anon")?))
    .filter(Accounts::NICK.is_null())
    .affected()
    .execute(context)?;

delete::<Accounts>().filter(Accounts::OWNER_ID.eq(0)).affected().execute(context)?;
```

A plain marker has no row to read, so `select` and `get` need a row type (see
`as Row` below). It
writes through input structs like an entity does: an `Insertable`
(`#[insertable(entity = Accounts)]`) inserts into it, and an `Updatable` patch
(`#[updatable(entity = Accounts)]`) is applied with `update::<Accounts>()
.apply(..)` and a filter. Keyed writes, `update::<T>().values(..)` with an
`#[id]` patch, `delete::<T>().one(..)` and `by_id(..)`, key on the entity's
`Id` type, so they stay on entities. The marker has the `insert`, `update_columns` and `delete`
capabilities, so it also writes through `set`, `set_expr` and filters. `Table::of::<Accounts>()` equals the literal
`Table::named(..)` and `ColumnDef::new(..)` definitions, and so does its
checksum.

A migration that shifts data reads rows, so a table can also declare its row
type with `as Row`:

```rust,ignore
rupa::table!(#[derive(Debug, Clone)] Accounts = "main"."accounts" as AccountRow {
    #[id(generated)] id: i64,
    nick: Option<VarChar<64>>,
});

let rows: Vec<AccountRow> = select::<Accounts>().filter(Accounts::NICK.is_null()).all();
update::<Accounts>().values(&AccountRow { nick: Some("anon".into()), ..row })
```

The macro then emits a struct `AccountRow` with the fields, the derives
`Entity` with every capability (`get`, `insert`, `update`, `update_columns`,
`delete`), so the row is its own whole-row insert and update shape, the field
attributes and docs, and `type Accounts = AccountRow;`. Other derives are the
row's to choose: a `#[derive(..)]` on the table (`Debug`, `Clone`, `Serialize`,
..) is forwarded to the row, and the plain form refuses one.
The marker and the row are one type, so `Accounts::NICK`, `AccountRow::NICK`,
`Table::of::<Accounts>()` and `select::<Accounts>()` are the same thing, with
the same columns and checksum as the plain marker. `as Row` needs an `#[id]` field, like `#[derive(Entity)]`;
several make a composite key, and the row's `Id` is then the tuple of their types. The form is opt-in so a
plain snapshot stays a zero-sized marker. Its fields take the table's
visibility, and it requires the `rupa` facade (or a crate re-exporting the
derives at `#[rupa(crate = ..)]`). `#[column(relation = ..)]` is accepted
only in this form, since relation accessors need an entity.

A table the migration cannot declare as a type (a name chosen at run time, or
one another migration owns) is reachable through a dynamic column:
`Column::dynamic::<i64>(table, "age")`. The value type is checked by the
compiler; the table is recorded in the handle, and a dynamic column of table
`X` used in an index filter, index expression or check on table `Y` is refused
before the target is touched (`ExprRefusal::Column`). Its expressions have
the scope `Dynamic`, which a typed index or check does not accept: call
`.unscoped()` on one to hand its table to that run-time check (an index
started with `on_dynamic` takes it as is). `Index::on_dynamic`,
`IndexKind::on_dynamic` and `Unique::on_dynamic` start a typed index or
constraint from one; a column of another table added with `and` is refused when the index or
constraint is rendered (`SchemaError::ForeignColumn`), like any typed handle
of another table or entity. Index and unique columns record their table, but
the table is not part of the checksum.
A dynamic column is not a `Relation`, so `update` and `delete` do not take it.

External crates such as `rupa` stay available to both kinds; depending on a
shared crate is an explicit decision. `Context` exposes typed queries, scripts
and schema operations only, so repositories cannot run inside a migration.

## Schema operations

Schema operations are portable DDL in `rupa::migrate::schema`, rendered for the
session's dialect when the migration runs:

```rust,ignore
impl PlannedMigration for CreateTags {
    fn plan(&self) -> Plan {
        Plan::new()
            .create_table(Table::of::<Tag>())
            .create_table(
                Table::named("audit")
                    .column(ColumnDef::new("id", ColumnType::BigInt).identity())
                    .column(ColumnDef::new("at", ColumnType::TimestampTz)
                        .default(ColumnDefault::Now))
                    .primary_key(["id"]),
            )
            .add_column(Note::SLUG)
            .create_index(Index::on("notes_slug", Note::SLUG).unique())
            .sql("UPDATE notes SET slug = lower(title)")
    }
}
```

`Table::of::<E>()` reads the entity's constant metadata: columns and types,
nullability, the primary key (several `#[id]` fields make a composite
`PRIMARY KEY (a, b)`, in field order), `#[id(generated)]` identities,
`#[column(references = ..)]` foreign keys and the composite ones of
`#[entity(foreign_key(fields = (a, b), references = E, relation = name))]`,
which render `FOREIGN KEY (a, b) REFERENCES e (x, y)` onto `E`'s key, part
by part in `E`'s field order. Adjust it with `.column(..)` (add or
replace), `.without(..)` and `.foreign_key(..)`. `ColumnDef::of(Note::TITLE)`
builds one column from a field handle. `ForeignKey::new(columns, Reference { .. })`
writes a foreign key by hand; `Reference`, `ForeignKey` and `ReferentialAction` are
all in `rupa::migrate::schema`. Operations: create/drop/rename table,
add/drop/rename column, create/drop index, add/drop constraint, comment table/column. These are
portable: every dialect either renders them or refuses them with a typed
error. Dialect-only steps are native operations (below).

Types render as the types each driver binds: for example `Json` is `JSONB`,
`JSON` and `TEXT`; `Uuid` is `UUID`, `CHAR(36)` and `TEXT`; identity keys are
`GENERATED BY DEFAULT AS IDENTITY`, `AUTO_INCREMENT` and
`INTEGER PRIMARY KEY AUTOINCREMENT`. `ColumnType::Kind` names a type per
dialect (see [Extending column types](#extending-column-types)). Nothing is approximated; these fail before the target is touched:

- SQLite: adding a `NOT NULL` column without a default, or a `UNIQUE` column;
  adding a column that defaults to [now](#the-current-time-as-a-default);
  the [raw current time](#the-raw-current-time-on-sqlite) as a default;
  an identity that is not the whole primary key; foreign keys into another
  attached database.
- MySQL: primary keys, `UNIQUE` columns or indexes over unbounded `Text`,
  `Bytes`, `Json` or a column kind not declared `bounded` (use `VarChar(n)`,
  `VarBinary(n)` or `Binary(n)`); `VarBinary(n)` or `Binary(n)` over 65,535
  bytes (`SchemaError::TypeLength`); a `Binary(n)` (`[u8; N]`) column in a
  foreign key whose delete action is `CASCADE` or `SET NULL`, because MySQL
  refuses its length check there (error 3823) and dropping the check would
  store short values (`SchemaError::LengthCheckedKey`; the referenced key
  keeps its check); text defaults containing a backslash; an identity that
  is not the whole primary key.
- Any dialect: a column kind the dialect does not support (`SchemaError::UnsupportedType`), a database-generated column without
  a default, a default of now on a column without a date or time
  (`SchemaError::NowDefault`), `CREATE TABLE` keys naming unknown columns, a zero length
  (`VarChar(0)`, `VarBinary(0)`, `Binary(0)`), an empty plan.

### The current time as a default

`ColumnDefault::Now`, `#[column(default = now)]` in `schema_change!`, dates a
row when it is inserted. It is in UTC whatever the session's time zone is, and
stored as rupa stores a value you bind, so the two compare:

| Field type | PostgreSQL | MySQL | SQLite |
|---|---|---|---|
| `DateTime<Utc>` | `now()` | `utc_timestamp(6)` | `strftime('%Y-%m-%dT%H:%M:%f000Z', 'now')` |
| `NaiveDateTime` | `now() AT TIME ZONE 'UTC'` | `utc_timestamp(6)` | `strftime('%Y-%m-%dT%H:%M:%f000', 'now')` |
| `NaiveDate` | `(now() AT TIME ZONE 'UTC')::date` | `utc_date()` | `date('now')` |
| `NaiveTime` | `(now() AT TIME ZONE 'UTC')::time` | `utc_time(6)` | `strftime('%H:%M:%f000', 'now')` |

SQLite's clock has milliseconds, the other two have microseconds. On
PostgreSQL it is the time the transaction started.

`CURRENT_TIMESTAMP` as `ColumnDefault::Sql` is not the same. MySQL writes it in
the session's time zone, and so does PostgreSQL in a `NaiveDateTime` column.
SQLite writes `2026-12-24 10:33:45`, while rupa binds
`2026-12-24T10:33:45.000000Z`. SQLite compares these as text, so a filter on
the column misses rows, or finds wrong ones, without an error. That is why
SQLite [refuses it](#the-raw-current-time-on-sqlite).

Two servers limit how you add columns:

- **SQLite** can't add a column that defaults to now, and `apply` refuses it
  (`SchemaError::AddColumn`). SQLite itself accepts it while the table is
  empty, so the migration would pass on a new database and fail on one in use.
  Add the column as an `Option` without a default, or rebuild the table.
- **MySQL 8.0.19** has a bug: once a table has a `NOT NULL` date or time column
  with any expression as its default, `now` included, every later `ADD COLUMN`
  on it fails with `ERROR 1067: Invalid default value`. A nullable column is
  not affected, and 8.0.46 is fixed. On such a server, take the default away
  for the step, in SQL:
  `ALTER TABLE notes MODIFY COLUMN created_at DATETIME(6) NOT NULL`, then the
  `ADD COLUMN`, then
  `ALTER TABLE notes ALTER COLUMN created_at SET DEFAULT (utc_timestamp(6))`.

### The raw current time on SQLite

SQLite refuses a `ColumnDefault::Sql` of `"CURRENT_TIMESTAMP"`,
`"CURRENT_TIME"` or `"CURRENT_DATE"` on a `DateTime<Utc>`, `NaiveDateTime` or
`NaiveTime` column, and of the first two on a `NaiveDate`
(`SchemaError::RawNowDefault`), before anything is sent. Only `CURRENT_DATE` on
a `NaiveDate` stores what rupa binds. PostgreSQL and MySQL take all three.

Other expressions aren't checked. `datetime('now')` stores the same
`2026-12-24 10:33:45` text as `CURRENT_TIMESTAMP`, and `time('now')` the same
`10:33:45` as `CURRENT_TIME`: use [`now`](#the-current-time-as-a-default)
instead. SQL that you write yourself (`.sql(..)`, `sql ".."`, `.sql` files)
isn't checked either.

> **Upgrading.** `ColumnDefault` has the variants `Now` and `Verbatim`; an
> exhaustive match over it needs an arm for each. A catalog for SQLite with
> such a default no longer applies, whether the migration has run or not:
>
> - Not applied anywhere yet: write `ColumnDefault::Now` (`default = now`).
> - Applied somewhere: write `ColumnDefault::Verbatim("CURRENT_TIMESTAMP")`
>   (`default = verbatim("CURRENT_TIMESTAMP")`). It is the same SQL with the
>   same checksum, and is never refused. Changing it to `now` would change the
>   checksum of an applied migration. Then repair the table in a new migration.

`verbatim` doesn't make the column compare. The rows SQLite has dated so far,
and those it dates from now on, keep the raw text until you rebuild the table:

```rust,ignore
rupa::schema_change! {
    /// Stores the dates of `readings` as rupa binds them.
    pub RepairReadings;

    up {
        create_table "readings_new" {
            #[id] id: i64,
            #[column(default = now)] at: chrono::DateTime<chrono::Utc>,
            #[column(default = now)] clock: chrono::NaiveTime,
        }
        sql "INSERT INTO readings_new (id, at, clock)
             SELECT id,
                    CASE WHEN at LIKE '____-__-__ %'
                         THEN strftime('%Y-%m-%dT%H:%M:%f000Z', at) ELSE at END,
                    CASE WHEN length(clock) = 8 THEN clock || '.000000' ELSE clock END
             FROM readings";
        drop_table "readings";
        rename_table "readings_new" to "readings";
        create_index "readings_at" on "readings" (at);
    }
}
```

- The new table has every column of the old one, with its keys. Dropping the
  old table drops its indexes, so create them again.
- For a `NaiveDateTime`, leave out the `Z`: `'%Y-%m-%dT%H:%M:%f000'`.
- The conditions leave the values that rupa wrote as they are. `strftime` would
  cut them to milliseconds.
- If other tables reference this one, `drop_table` deletes or refuses their
  rows while foreign keys are enforced. With rusqlite, open the connection for
  this run with `.foreign_keys(false)`.

### Bounded and fixed-length types

Entity fields carry a length in their type, and the column handle carries it
into keys and indexes:

| Field type     | `ColumnType`   | PostgreSQL                             | MySQL          | SQLite                                       |
|----------------|----------------|----------------------------------------|----------------|----------------------------------------------|
| `String`       | `Text`         | `TEXT`                                 | `LONGTEXT`     | `TEXT`                                       |
| `VarChar<N>`   | `VarChar(N)`   | `VARCHAR(N)`                           | `VARCHAR(N)`   | `TEXT CHECK (length(col) <= N)`              |
| `Vec<u8>`, `Bytes` | `Bytes`    | `BYTEA`                                | `LONGBLOB`     | `BLOB`                                       |
| `VarBinary<N>` | `VarBinary(N)` | `BYTEA CHECK (octet_length(col) <= N)` | `VARBINARY(N)` | `BLOB CHECK (length(CAST(col AS BLOB)) <= N)` |
| `[u8; N]`      | `Binary(N)`    | `BYTEA CHECK (octet_length(col) = N)`  | `VARBINARY(N) CHECK (length(col) = N)` | `BLOB CHECK (length(CAST(col AS BLOB)) = N)`  |

`VarChar<N>` holds at most `N` characters and `VarBinary<N>` at most `N`
bytes: `VarChar::<N>::new(..)` and `VarBinary::<N>::new(..)` (and `TryFrom`,
and serde deserialization) refuse longer values with `TooLong` and
`BytesTooLong`, so an entity never binds one. `[u8; N]` is exactly `N` bytes
by construction, for hashes, tokens and keys. Decoding is checked too: a
stored value longer than `N`, or a `[u8; N]` column value of any other length,
fails with a `DecodeError` instead of being truncated or padded.

PostgreSQL has no length-limited binary type, and SQLite declares no lengths
at all, so a bound the type cannot carry is an inline column `CHECK` instead.
The check keeps the database's own guarantee equal to MySQL's `VARCHAR(N)`
and `VARBINARY(N)` for rows written outside rupa (raw SQL, other clients),
which the entity could otherwise not decode. It is part of the
column, so it is created with `CREATE TABLE` and `ADD COLUMN`, follows a
column rename and is dropped with the column; PostgreSQL names it
`<table>_<column>_check`. The checksum covers the `ColumnType`, not the
rendered SQL, so it identifies the check too, and no recorded checksum
changes: a table created before SQLite had these checks keeps working without
them.

SQLite stores any value in any column, and its `length()` counts the
characters of `TEXT` but the bytes of a `BLOB`. A byte bound therefore casts
to `BLOB` first, which counts the bytes of text stored there too. A `VarChar`
bound counts characters, so sixteen two-byte characters fit a `VarChar<16>`;
a blob stored in that column is held to `N` bytes. SQLite's `length()` of text
stops at the first NUL character, so text with an embedded NUL written outside
rupa can pass the check and then fail to decode.

Adding a checked column to an existing SQLite table (`ADD COLUMN` of a
`VarChar`, `VarBinary` or `[u8; N]` field) makes SQLite run
`quick_check` of that table to test the rows already there. It reads every
row and every index of the table under the migration's write lock, so on a
large table the step takes about as long as a full scan. The migration
authorizer allows exactly that check, of one non-`_rupa_` table in `main`,
and refuses every other form of `quick_check` in user SQL. A table whose name
starts with a digit or `.` (`123`, `1abc`) cannot take a checked column: the
authorizer sees the table name as text, and SQLite reads a number-like argument
(`1.5`, `1e0`, `0x1A`) as `quick_check`'s error limit and checks the whole
database, so every number-like argument is refused.

> **Upgrading `[u8; N]` fields.** Before these types, a `[u8; N]` field had
> no scalar column and was stored as JSON (a JSON array of numbers in
> `JSONB`, `JSON` or `TEXT`). It is now a `Binary(N)` column (`BYTEA`,
> `VARBINARY(N)` or `BLOB`), and rupa binds and decodes it as bytes, so an
> existing JSON column no longer decodes, and an operation that takes the
> column type from the field now plans `Binary(N)` instead of `Json`. Either
> keep the old storage with `#[column(json)]` on the field, or write a
> migration that converts the column: add a `Binary(N)` column, fill it from
> the JSON array in native SQL, drop the JSON column and rename the new one.
> A migration that is already recorded must keep describing the column as it
> was applied (`ColumnType::Json`), or its checksum changes.

> **Upgrading `bytes::Bytes` fields.** Until now a `bytes::Bytes` field was
> stored as a JSON column. It is now a binary column (`BYTEA`, `LONGBLOB` or
> `BLOB`), and rupa binds and decodes it as bytes, so an existing table no
> longer matches its entity. Either keep the old storage with
> `#[column(json)]` on the field, or write a migration that converts the
> column: add a bytes column, fill it from the JSON array in native SQL, drop
> the JSON column and rename the new one. A migration that is already
> recorded must keep describing the column as it was applied
> (`ColumnType::Json`), or its checksum changes.

> **Upgrading JSON fields.** Until now a field of any serde type was stored as
> a JSON column without saying so. A JSON column is now always written.
> **Stored data and the checksums of recorded migrations don't change**: the
> column type and the documents are the same in either form, so there is
> nothing to migrate. Only code changes:
>
> - **Unmarked fields** (`prefs: Prefs`, `Option<Prefs>`, `tags: Vec<String>`)
>   of an entity or `table!` no longer compile. Mark the field, or change its
>   type:
>
>   ```rust,ignore
>   prefs: Prefs,                       // before
>   #[column(json)] prefs: Prefs,       // after: code using the field stays
>   prefs: Json<Prefs>,                 // or: Option<Json<Prefs>> if nullable
>   ```
>
>   Mark a `Vec<String>` now, even if you would rather have an array: once
>   rupa stores a plain `Vec<T>` as an array, an unmarked one compiles again
>   but names a different column, so reading the old JSON column fails with a
>   typed decode error, and a planned migration that takes the column from the
>   entity has another checksum.
> - **The handle of a `Json<T>` field** has the kind `JsonKind`:
>
>   ```rust,ignore
>   let doc: Column<Doc, Json<Meta>, Scalar> = Doc::BODY;     // before
>   let doc: Column<Doc, Json<Meta>, JsonKind> = Doc::BODY;   // after
>   ```
> - **`excluded`** of a `Json<T>` column returns `rupa::core::ExcludedJson`, not
>   an `Expr`. `.to(excluded(..))` and `set_expr` take it as before; convert it
>   where you need the `Expr`:
>
>   ```rust,ignore
>   let new: Expr<Json<Meta>, Doc> = excluded(Doc::BODY);          // before
>   let new: Expr<Json<Meta>, Doc> = excluded(Doc::BODY).into();   // after
>   ```
> - **Generic functions** that pass a value on to `set_expr` or `.to` of a
>   `Json<T>` column need the bound `rupa::core::SetExpr`:
>
>   ```rust,ignore
>   fn set(value: impl IntoExpr<Json<Meta>, Scope = Doc>)            // before
>   fn set(value: impl SetExpr<Json<Meta>, JsonKind, Scope = Doc>)   // after
>   ```
>
>   `set_expr` and `excluded` each have one more type parameter, the column's
>   kind: leave out the turbofish, or add `_`.
> - **`Json::into_inner`** is an associated function, as on `Box`:
>
>   ```rust,ignore
>   let meta = json.into_inner();         // before
>   let meta = Json::into_inner(json);    // after
>   ```
> - **`Json<T>` compares with `T`**, so `.into()` no longer says which type it
>   makes. Compare with the document itself, or write the type:
>
>   ```rust,ignore
>   json == meta.into()                       // before
>   json == meta                              // after, or `json == Json(meta)`
>
>   by_doc.get(&name.into())                  // before: HashMap<Json<String>, _>
>   by_doc.get(&name)                         // after, with `name: String`
>   ```
> - **`json.as_ref()` and `json.as_mut()`** give the document (`&T`, `&mut T`),
>   no longer the result of `T`'s own method:
>
>   ```rust,ignore
>   let meta: Option<&Meta> = json.as_ref();      // before: Json<Option<Meta>>
>   let meta: Option<&Meta> = json.0.as_ref();    // after
>   ```
> - **Looping:** `for x in json` now works, `for x in &json` does not, as
>   before. Write `for x in json.iter()`.
> - **Index kinds and operator classes of your own** take a `Json<T>` column
>   through `JsonIndexKind` and `JsonOpClass`:
>
>   ```rust,ignore
>   impl<T: JsonColumn> IndexableBy<Rum> for Json<T> {}   // before
>   impl JsonIndexKind for Rum {}                         // after
>   ```
>
>   An operator class replaces `IndexableWith` with `JsonOpClass` the same way.
> - **Types of your own that implement `ExprOps`** implement its supertrait
>   `rupa::core::Countable`, which takes over `into_expr_node`:
>
>   ```rust,ignore
>   impl ExprOps for Mine {                                         // before
>       type Ty = i64;
>       type Scope = Doc;
>       fn into_expr_node(self) -> ExprNode { self.0 }
>   }
>
>   impl Countable for Mine {                                       // after
>       type Counted = Doc;
>       fn into_counted(self) -> ExprNode { self.0 }
>   }
>   impl ExprOps for Mine { type Ty = i64; type Scope = Doc; }
>   ```
>
>   A type of your own that implements `IntoExpr<Json<T>>` implements
>   `SetExpr<Json<T>, JsonKind>` too, to be written to a `Json<T>` column.
> - **An unused `Expr`, `Assignment` or `UpdateBuilder`** now warns
>   (`#[must_use]`), and fails to compile under `#![deny(warnings)]`. Such a
>   value never did anything: use it in a statement, execute the update, or
>   remove it.

MySQL's `BINARY(N)` pads a shorter value with zero bytes before any `CHECK`
sees it, so it cannot refuse one. `[u8; N]` is therefore `VARBINARY(N)` with
an exact `CHECK (length(col) = N)` on MySQL (enforced from MySQL 8.0.16), and
a value of any other length is refused on every dialect. Its limit is
`VARBINARY`'s 65,535 bytes.

The check is unnamed, so MySQL names it `<table>_chk_<n>` and renames it with
its table. Run rendered DDL that carries such a check as plain text: MySQL
loses the generated name when a cached prepared `CREATE TABLE` or `ADD COLUMN`
runs again (`ERROR 1059`). rupa's runners send planned schema operations and
SQL scripts as plain text on both MySQL drivers (`query_drop` on
`rupa-driver-mysql`, `sqlx::raw_sql` on `rupa-driver-sqlx`); typed statements
in a Rust migration go through prepared statements, so DDL belongs in
`context.script(..)` or a planned operation, not a typed `raw()` statement.

MySQL refuses to rename a column that a `CHECK` uses (`ERROR 3959`), so the
MySQL engine handles a planned `rename_column` itself when it is applied,
on both MySQL drivers and with no change to the plan or its checksum:

1. It reads the table's checks from `information_schema.CHECK_CONSTRAINTS`
   and `TABLE_CONSTRAINTS`, with the table and schema bound as parameters.
2. A check on the column that is exactly rupa's length check,
   `length(col) = N` or `length(col) <= N`, is dropped and re-created over
   the new name, under its old name, in the rename's own statement:
   `ALTER TABLE t RENAME COLUMN a TO b, DROP CHECK t_chk_1, ADD CONSTRAINT
   t_chk_1 CHECK (length(b) = N)`.
3. Any other check on the column is refused with
   `ValidationError::CheckedRename { table, column, constraint }`, naming
   the check, before anything is sent. The attempt is recorded `failed`,
   nothing changed, and a corrected artifact can run. rupa never rewrites a
   check it did not write; drop or rewrite that check in a native step
   first.

MySQL applies one `ALTER TABLE` atomically, so a failure, such as a new
name that is already taken, leaves the column and its check as they were;
there is no state with the check dropped and the column unrenamed. Because
MySQL commits DDL, the attempt is still unresolved, like any failed
nontransactional body: check that the column still has its old name, record
the attempt restored (`Recovery::new(RecoveryAction::Restored(id), ..)`) and
apply the corrected artifact. A column without checks, such as a
`VarBinary<N>` or `VarChar<N>` column, renames with the plain statement. A
`RENAME COLUMN` in a SQL script runs as written, so it still fails on a
checked column.

Because the handle carries the length, `Index::on("users_email", User::EMAIL)`,
a unique index over a `VarBinary<N>` or `[u8; N]` field and a primary key over
either build on MySQL too, while the same index over a plain `String` or
`Vec<u8>` or `Bytes` field is refused there before the target is acquired, with
`SchemaError::Index { reason: IndexRefusal::Unbounded { .. }, .. }`. MySQL also
limits an index key to 3,072 bytes in all (`VARCHAR(N)` counts four bytes per
character); the server checks that limit itself. Literal tables use
`ColumnDef::typed::<VarChar<255>>("email")`, `schema::column::<[u8; 32]>("digest")`
or `ColumnDef::new("key", ColumnType::VarBinary(16))`.

Comparisons take plain values without wrapping: `Post::SLUG.eq("x")` and
`.in_(["a", "b"])` on a `VarChar<N>` column, `Token::KEY.eq(&bytes[..])` on a
`VarBinary<N>` or `[u8; N]` column (any `&str`, `String`, `&[u8]`,
`Vec<u8>` or `Bytes`, through `IntoOperand`). A comparison never stores its operand, so it is not
held to the column's length: a longer value matches nothing. Writes (`set`, `set_expr`,
inserted values) only take the bounded type itself, so a value is always
checked before any statement runs.

#### Exact decimals

With the `decimal` feature, `Decimal<P, S>` (`price: Decimal<10, 2>`) is an
exact decimal of at most `P` digits, `S` of them after the point. It wraps a
`rust_decimal::Decimal`, and a plain `rust_decimal::Decimal` is not a column
type: the precision and scale always come from the declaration.

| dialect | column | values |
|---|---|---|
| PostgreSQL | `NUMERIC(P, S)` | bound and read as `numeric` |
| MySQL | `DECIMAL(P, S)` | bound as their digits, read back without rounding |
| SQLite | `INTEGER` | the value times `10^S`: `12.50` in a `Decimal<6, 2>` is `1250` |

Every value is checked in Rust, both when it is made (`"12.5".parse()`,
`Decimal::new(..)`, `try_from`) and when it is decoded. A value that does not
fit fails with a typed `DecimalError` that names the declaration, for example
`12345.678 exceeds NUMERIC(6,2): more than 4 digits before the point`. Nothing
is rounded: `1.005` in a `Decimal<6, 2>` is an error, not `1.01`. Values are
kept at scale `S`, so `1.5` and `1.50` are the same `Decimal<6, 2>`, and a
`Decimal` serializes as a string (`"1.50"`).

`P` runs from 1 to 28, and `S` from 0 to `P`. 28 digits is what
`rust_decimal` holds exactly, so a `Decimal<30, 2>` does not compile; the
error names the cap. `Decimal` does not support wider columns, which a
separate arbitrary-precision type could cover later. No such type exists yet.

SQLite stores the scaled value in a 64-bit `INTEGER`, which holds every value
of up to 18 digits. A wider column is refused at preflight, before the target
is acquired, with `SchemaError::DecimalPrecision`. SQLite compares and sorts
these integers exactly, and comparisons in the DSL always use the column's
own `Decimal<P, S>`, so both sides have the same scale. Raw SQL over such a
column sees the scaled integer, and every integer read is taken as already
scaled: a raw `INSERT` of `5` into a `Decimal<6, 2>` column reads back as
`0.05`, not `5.00`. Write raw values times `10^S` (`500`), or bind a
`Decimal<P, S>`. Decoding cannot tell which dialect produced an integer, so
the same rule applies to any integer handed to `Decimal::from_value`; the
PostgreSQL and MySQL drivers hand over decimals, never integers.

A decimal default has no portable literal yet and is refused with
`SchemaError::Default`; write the default with `ColumnDefault::Sql`. Casts to
a decimal render as `numeric` on PostgreSQL and `DECIMAL(65, 30)` on MySQL. A
bare `DECIMAL` is `DECIMAL(10, 0)` there and would round. SQLite refuses the
cast with `RenderError::UnsupportedCast`, because a cast cannot give the
integer its scale.

#### Enums

An enum without data that derives `EnumValue` is a column of labels:

```rust,ignore
#[derive(EnumValue, Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[enum_value(schema = "sales", name = "order_status", rename_all = "kebab-case")]
pub enum OrderStatus {
    New,
    InProgress,                         // `in-progress`
    #[enum_value(rename = "on hold")]
    Paused,
}

select::<Order>().filter(Order::STATUS.in_([OrderStatus::New, OrderStatus::Paused])).all();
```

| dialect | column | order |
|---|---|---|
| PostgreSQL | the type `name` gives, or `TEXT` without one | by declaration, or by text for `TEXT` |
| MySQL | `ENUM('new', 'in-progress', 'on hold') CHARACTER SET utf8mb4 COLLATE utf8mb4_bin` | by declaration |
| SQLite | `VARCHAR(256)`, whose length SQLite does not check | by text |

A label is the variant's name as written, `rename_all` puts every name in one
of serde's eight casings, and `rename` on a variant is its label exactly. Two
variants with one label don't compile. `schema` is optional: without it the
search path finds the type. Enums work wherever a scalar does: as an id, in
filters and `in_`, in `set` and upserts, as a selected column, and as
arguments of repository methods.

- **`create_type` creates the PostgreSQL type** before the table, with the
  labels in the order the variants have: `.create_type(OrderStatus::TYPE)`.
  The same plan runs on MySQL and SQLite, whose columns need no type.
  [Changing an enum](#changing-an-enum) adds and renames labels on every
  engine. A type created outside the plans makes the
  target unmanaged until it is adopted.
- **A label the Rust enum lacks** fails to decode with
  `DecodeReason::UnknownLabel`, which holds the label and the enum's name. Give
  the application a variant before anything writes its label.
- **Sorting is the engine's own**, so a keyset page refuses an enum as a sort
  key with `CursorError::EnumKey`. Enums are not `Ordered`: `lt`, `le`, `gt`,
  `ge`, `min` and `max` don't compile on one, because each engine would
  return other rows. `eq`, `ne`, `in_`, `not_in` and ordering by an enum
  stay. The in-memory driver orders a named type by declaration and one
  without a name by text, as PostgreSQL does.
- **PostgreSQL compares a named enum with `pg_catalog`'s operators**:
  filters, joins, ids, subqueries, checks and index predicates write
  `OPERATOR(pg_catalog.=)` and its siblings, and `IN` a list as an `OR` of
  them, so an operator for the type that someone creates on the search path
  is never called. Each side that is no value is cast to the type, as in
  `CAST("status" AS "sales"."order_status") OPERATOR(pg_catalog.=) $1`, which a
  column of a domain over it needs. PostgreSQL drops the cast of a column of
  the type itself, and an index on the column serves either way. An enum
  without a name is text and keeps bare operators.
- **MySQL compares labels by their bytes**: the column has its own binary
  collation, so labels that differ only in case (`high`, `HIGH`) are two
  labels, whatever the table's collation is.
- **MySQL** removes the spaces a label ends with, and reads a backslash as its
  SQL mode says. A plan refuses such labels for MySQL with
  `SchemaError::EnumLabel`. Outside strict mode, MySQL stores `''` for a label
  the column lacks. A migration session sets `NO_BACKSLASH_ESCAPES`, in which
  MySQL refuses a check or expression whose string literal holds a `'`
  (`ERROR 1064`), labels included.
- **A PostgreSQL domain** takes the values of the type it is over: a
  `CREATE DOMAIN` over an enum, text or a number is read, inserted and set like
  that type. Filters, joins, subqueries, checks and index predicates compare
  a domain over an enum, directly or through another domain, as the enum:
  `eq`, `ne`, `in_` and `not_in` work. SQL of your own needs the same cast,
  since PostgreSQL has no `=` for such a domain.
- **sqlx** looks an enum type up once per connection. After a type is dropped
  and created again, open new connections.
- **Changing the labels or the name changes the checksum** of a plan that
  takes the column from the enum. A recorded migration must keep describing
  the column as it was applied: write its type there as
  `ColumnType::Custom(&STATUS)`, with
  `static STATUS: CustomType = CustomType::enumeration(&["new", "done"]);`.

> **Upgrading matches over types.** `SqlType` and `ColumnType` have a new
> variant, `Custom`, so a `match` that lists every variant needs an arm for
> it. `SqlType` now holds data in that variant: `ty as u8` no longer
> compiles. No recorded checksum, column type or rendered statement changes. An
> enum stored as JSON stays as it is with `#[column(json)]` on the field.

> **Upgrading scalar types of your own.** Range comparisons (`lt`, `le`, `gt`,
> `ge`) and `MinMax` now need the new marker `Ordered` besides `Comparable`.
> A type of your own that has an order every dialect shares opts in with
> `impl Ordered for MyType {}`; the built-in scalars already do.

#### Composites

A struct that derives `Composite` is a column of a PostgreSQL composite
type, stored field by field. Only PostgreSQL has them: a plan refuses such a
column on MySQL and SQLite with `SchemaError::UnsupportedType`.

```rust,ignore
#[derive(Composite, Debug, Clone, PartialEq)]
#[composite(schema = "sales", name = "address")]
pub struct Address {
    pub street: Option<String>,
    #[composite(rename = "zip code")]
    pub zip: Option<String>,
    pub status: Option<OrderStatus>,    // an enum, or another composite
}

select::<Order>().filter(Order::SHIP_TO.eq(address)).all();
```

`name` is required; `schema` is optional, as for an enum. A field's name in
the type is its name as written, or what `rename` says. Every field is an
`Option`, since PostgreSQL cannot make a field of a composite `NOT NULL`; a
required field does not compile. A field can be of any column type: an enum,
a domain's column type and another composite too. A composite works as an
id, in `eq`, `ne`, `in_`, `not_in`, `is_null` and `set`, as a
selected column, and as an argument of a repository method.

- **`create_type` creates the type** before the table:
  `.create_type(Address::TYPE)` runs
  `CREATE TYPE "sales"."address" AS ("street" TEXT, "zip code" TEXT, "status" "sales"."order_status")`.
  On MySQL and SQLite it runs nothing and warns; [Types](#types) has every
  step.
- **The fields must be the database's, in its order.** A type with a field
  more, one fewer or two swapped is a typed `FieldMismatch` that names both
  lists: in `RowError::Fields` when a row is read, and in the driver
  error's `Fields` variant when a value is written, before anything is sent.
  A nested composite is checked against the type its field has in the
  database, not the one its Rust type names. A value never lands in another
  field.
- **Comparisons are PostgreSQL's**: a composite is compared as a whole, with
  `OPERATOR(pg_catalog.=)` and its siblings like a named enum, and two `NULL`
  fields are equal there. A value is always cast to the type, as in
  `CAST("ship_to" AS "sales"."address") OPERATOR(pg_catalog.=) CAST($1 AS "sales"."address")`.
  `is_null` asks whether the value is `NULL`, not whether all its fields
  are, which PostgreSQL's own `IS NULL` would.
- **Composites are not `Ordered`** and are no keyset sort key
  (`CursorError::CompositeKey`): only PostgreSQL orders them.
- **sqlx** reads a composite type's fields from the catalog once per
  connection and type, before it binds the first value of it, and writes each
  field as the database's type. After a type is changed, open new
  connections; the other PostgreSQL drivers have the same per-connection
  type cache.

> **Upgrading matches.** `Value` has a new variant, `Composite`, `CustomKind`
> one of the same name, `RowError` and every driver's error the variant
> `Fields`, `DecodeReason` the variant `MissingField` and `CursorError` the
> variant `CompositeKey`; they are `#[non_exhaustive]`, so matches already
> have a catch-all arm. No recorded checksum or rendered statement changes.

#### Arrays

A `Vec<T>` field, or an `Option<Vec<T>>`, is a PostgreSQL array column when
`T` is an `ArrayElement`: a scalar column type, an `Option` of one for an
array that holds `NULL`s, a type that derives `EnumValue` or `Composite`,
`Vec<u8>` and the other bytes, or `Json<T>`. Only PostgreSQL has them: a plan
refuses such a column on MySQL and SQLite with `SchemaError::UnsupportedType`,
whose reason says to mark the field `#[column(json)]`, which stores the `Vec`
as a JSON document as before.

```rust,ignore
#[derive(Entity)]
#[entity(table = "posts", schema = "blog")]
pub struct Post {
    #[id] pub id: i64,
    pub tags: Vec<String>,              // text[]
    pub scores: Option<Vec<Option<i32>>>, // integer[], NULL and NULL elements
    pub states: Vec<OrderStatus>,       // "sales"."order_status"[]
    pub blobs: Vec<Vec<u8>>,            // bytea[]: a Vec<u8> is bytes, not an array
}

select::<Post>().filter(Post::TAGS.contains("rust")).all();
```

| filter | SQL |
|---|---|
| `eq`, `ne` | the arrays are equal, element by element in order |
| `contains(element)` | `element = ANY(array)` |
| `contains_all(other)` | `array @> other` |
| `overlaps(other)` | `array && other` |
| `is_empty()` | `array =` an empty array, which `NULL` is not |

An array works in filters, `set`, write shapes, read models, filter structs
and as an argument of a repository method.

- **One dimension.** A `Vec` of `Vec`s other than bytes does not compile. A
  stored array of more dimensions is the typed `RowError::Dimensions`, and a
  `NULL` element read into a `Vec` of a type without `NULL` is
  `DecodeReason::NullElement`, which holds its index.
- **Element lengths are not checked.** A `Vec<VarChar<N>>` is `varchar(N)[]`,
  which PostgreSQL checks, but a `Vec<VarBinary<N>>` or `Vec<[u8; N]>` is
  `bytea[]` without a check.
- **Arrays are not `Ordered`**, and are no keyset sort key
  (`CursorError::CollectionKey`). A column default of an array is refused.
- **The operators are bare.** Unlike a named enum's or a composite's,
  array and set filters write `=`, `@>`, `&&` and `&` without
  `OPERATOR(pg_catalog.…)`, so they resolve through the search path.

#### Sets

With the `enumset` feature, an `enumset::EnumSet<E>` field is a set column,
for an enum that derives both `EnumValue` and `EnumSetType`. An enum with a
bit past 63 (more than 64 variants, or a discriminant of 64 or more) does
not compile as one.

```rust,ignore
#[derive(EnumValue, EnumSetType, Debug)]
#[enum_value(rename_all = "lowercase")]
pub enum Permission { Read, Write, Share }

select::<Grant>().filter(Grant::PERMISSIONS.contains_all(Permission::Read | Permission::Write)).all();
```

| dialect | column | stores |
|---|---|---|
| PostgreSQL | `BIT(64)`, bit 0 leftmost | the variants' bits |
| MySQL | `SET('read', 'write', 'share')`, the labels in the enum's order | the labels |
| SQLite | `INTEGER` | the variants' bits |

`eq`, `ne`, `contains_all`, `overlaps` and `is_empty()` work on every
engine, in-memory included.

- **Keep a variant's bit.** PostgreSQL and SQLite store each variant's bit,
  its discriminant: add variants last or give them discriminants. A stored
  bit the enum lacks is `DecodeReason::UnknownBit`, and a MySQL label it
  lacks `DecodeReason::UnknownLabel`, so an application that is a version
  behind reads and writes the sets without the new variant.
- **Adding or renaming a label** of the enum with
  [`alter_type`](#changing-an-enum) keeps the values of its sets on every
  engine: MySQL's columns take the new labels until the enum is dropped, and
  the stored bits of the others stay, so give the variants discriminants
  before a label goes before others.
- **Generated enums** keep those bits. No database names them, so rupa-build
  takes them from the migrations: the discriminants of the enum a plan names,
  or else the order the labels were added in, which a snapshot takes over from
  the migrations it covers. If those contradict each other, or don't tell a
  label's bit, generating a set of the enum for PostgreSQL or SQLite fails
  with `SchemaError::ContradictedBits` or `SchemaError::UntoldBits`: give the
  variants the discriminants that are stored, which changes no checksum, or
  name your own enum with `EnumOptions::existing`.
- **Rows that SQL copies** are not followed. A set that is dropped and made
  again starts anew, with the bits of the enum the migration names. If SQL
  copies its rows, in the same or a later migration or under another name, the
  enum needs the same discriminants as before.
- **MySQL** keeps a label per position, so the column must list the labels
  in the enum's order. A label with a comma is refused with
  `SchemaError::EnumLabel`.
- **Sets are not `Ordered`**, and are no keyset sort key
  (`CursorError::CollectionKey`). A column default of a set is refused.

> **Upgrading matches.** `Value` has the variants `Array` and `Set`,
> `CustomKind` ones of the same names, `RowError` the variant `Dimensions`,
> `DecodeReason` the variants `NullElement` and `UnknownBit`, `CursorError`
> the variant `CollectionKey` and `LabelRefusal` the variant `Comma`; they
> are `#[non_exhaustive]`. A `Vec<String>` marked `#[column(json)]` keeps
> its checksum; an unmarked `Vec<T>` of an `ArrayElement`, which did not
> compile before, is an array.

### Index kinds

`Index::on(name, column)` is a B-tree; on a JSON column it compares whole
documents (PostgreSQL `jsonb`, SQLite text) and MySQL refuses it at preflight.
Other kinds are types implementing
`IndexKind`: `Hash`, `Gin` (JSON columns of any type, PostgreSQL's default `jsonb_ops`)
and `Gist` ship with rupa, and you can add your own (`impl IndexKind for Brin`). `Kind::on(name, column)` returns a builder
that adds columns with `.and(..)` and converts into an `Index`; the column
types must implement `IndexableBy<Kind>` (JSON columns need a kind that implements
`JsonIndexKind`), so a GIN index over an integer or a
text column does not compile: PostgreSQL has no default GIN or GiST operator
class for text, and no built-in type is accepted by `Gist` without one (see
[Operator classes](#operator-classes)). Kinds follow PostgreSQL (`CREATE INDEX .. USING gin (..)`). A
dialect that cannot build a kind (MySQL and SQLite have no GIN, GiST or hash
indexes), a unique `Hash`/`Gin`/`Gist` index or a multi-column `Hash` index
fails at preflight with a typed `SchemaError::Index`. Literal tables use
`Index::new(name, table, [IndexColumn::new("title", ColumnType::VarChar(80))])`
and `.method(Gin::METHOD)`. Expression and partial indexes are described below.

#### Operator classes

An operator class says how an index kind compares one column's values. A class
is a type implementing `OpClass<Kind>`, plain const data (`OperatorClass`)
naming the class, the kind it belongs to, the extension that provides it and
how each dialect writes it. The mechanism is portable and lives in
`rupa::migrate::schema`; the built-in classes are PostgreSQL's and live with
its other dialect features in `rupa::migrate::postgres` (feature
`migrations-postgres`), re-exported by each PostgreSQL driver
(`rupa::drivers::postgres`, `postgres_sync`, `sqlx::postgres`). `Kind::on_with(name, Class, column)` starts an
index whose column uses the class, and `.and_with(Class, column)` adds one;
`.and(..)` still adds a column with the type's default class. The class comes
before the column and decides which column types are accepted
(`IndexableWith<Class>`, or `JsonOpClass` for JSON columns), so a class of
another kind or a column type the class cannot index does not compile.

| class | kinds | columns | PostgreSQL writes | extension |
|---|---|---|---|---|
| `TrgmOps` | `Gin`, `Gist` | `String`, `VarChar<N>` | `gin_trgm_ops`, `gist_trgm_ops` | `pg_trgm` |
| `JsonbPathOps` | `Gin` | JSON columns of any type | `jsonb_path_ops` | none |
| `BtreeGist` | `Gist` | integers, floats, `String`, `VarChar<N>`, `Vec<u8>`, `Bytes`, `Uuid`, chrono types | nothing: the extension installs default classes | `btree_gist` |

Trigram indexes serve `LIKE`, `ILIKE` and regular expressions, including a
leading wildcard. `jsonb_path_ops` is smaller than the default class and
serves containment (`@>`) and JSON path matches, but not key existence (`?`).
`BtreeGist` excludes `bool`, whose GiST class needs `btree_gist` 1.7
(PostgreSQL 15).

#### Extensions and native operations

rupa never installs an extension on its own. A plan creates it explicitly,
before the indexes that need it, with `PgPlanExt::create_extension`
(`CREATE EXTENSION IF NOT EXISTS "<name>"`); `drop_extension` is the reverse.
Without that step PostgreSQL rejects the class when the migration runs. An
`Extension` name is checked when it is built (1 to 63 of `a`-`z`, `0`-`9`, `_`
and `-`, as in `uuid-ossp`, not starting with a digit: `Extension::new` fails a `const` build,
`Extension::try_new` returns `InvalidExtension`), so the SQL never holds
unchecked text.

Both steps are native operations: `Plan::native(Engine::Postgres, sql)`, a
script scoped to one engine. The plan stays portable; it just carries a step
that only one engine accepts. Every other engine refuses the whole plan with
`ValidationError::Native` before anything executes, both at preflight and
offline in `validate --engine`. A native operation is checksummed by its
engine and its normalized script.

```rust,ignore
use rupa::Json;
use rupa::drivers::postgres::{BtreeGist, Extension, JsonbPathOps, PgPlanExt, TrgmOps};
use rupa::migrate::schema::{Gin, Gist, IndexKind};

Plan::new()
    .create_extension(Extension::PG_TRGM)
    .create_extension(Extension::BTREE_GIST)
    .create_table(Table::of::<Article>())
    // CREATE INDEX .. USING gin ("title" "gin_trgm_ops")
    .create_index(Gin::on_with("articles_title_trgm", TrgmOps, Article::TITLE))
    // CREATE INDEX .. USING gist ("rank")
    .create_index(Gist::on_with("articles_rank_gist", BtreeGist, Article::RANK))
    // CREATE INDEX .. USING gin ("doc" "jsonb_path_ops"), where doc: Json<Meta>
    .create_index(Gin::on_with("articles_doc_path", JsonbPathOps, Article::DOC))
```

These fail at preflight, before the target is acquired (and in `validate
--engine`):

| | PostgreSQL | MySQL | SQLite |
|---|---|---|---|
| a native PostgreSQL step (`create_extension`, `drop_extension`, `Plan::native(Engine::Postgres, ..)`) | yes | refused: `ValidationError::Native` | refused: `ValidationError::Native` |
| a class whose kind the dialect lacks (all built-ins) | yes | refused: `IndexRefusal::Kind` | refused: `IndexRefusal::Kind` |
| a class the dialect lacks (your own, on a kind it has) | as declared | refused: `IndexRefusal::Class`, naming the extension | refused: `IndexRefusal::Class` |
| a literal index whose class belongs to another kind | refused: `IndexRefusal::ClassKind` | same | same |
| a `UNIQUE` constraint over a classed column | refused: `SchemaError::ConstraintClass` | same | same |

Literal indexes set a class with `IndexColumn::new(..).class(OperatorClass)`,
unchecked like `.method(..)`. Classes are part of the checksum, with their
whole rendering configuration (the reason a dialect lacks one is not); an
index without classes encodes exactly as before classes existed.

#### JSON columns

A JSON column (`ColumnType::Json`: `JSONB`, `JSON`, `TEXT`) is always written,
in one of two ways:

```rust,ignore
prefs: Json<Prefs>,

#[column(json)]
prefs: Prefs,
```

Both make the same column with the same checksum, and it takes the same JSON
paths (`.path(..)`), index kinds (`Gin`, `Hash`) and operator classes
(`JsonbPathOps`). `count(column)`, `excluded(column)`, `column.to(..)` and
`set_expr(column, ..)` work on both as well. `rupa::Json<T>` (defined at
`rupa::core::value::Json`) states the storage in the type, so it also works
where a column type is expected: literal tables
(`schema::column::<Json<Meta>>("doc")`), bound values and expression results.

What `set_expr` and `.to` accept follows from what the type says:

| | a `Json<T>` column | a column marked `#[column(json)]` of type `T` |
|---|---|---|
| a value | `Json(meta)` | `meta` |
| another column, or `excluded(column)` | of type `Json<T>` | JSON, of type `T` |
| an expression | `Expr<Json<T>, _>`, as `bind(Json(meta))` | the same |
| a placeholder | `Placeholder::<Json<T>>` | the same |

A `T` alone doesn't say that an expression holds a document: `bind("a")` is
the text `a`, and the JSON document `"a"` is `bind(Json("a".to_owned()))`. So a marked
`String` column takes the value `"a".to_owned()`, which rupa stores as a
document, but no text expression, no `Placeholder::<String>` and no text
column. A marked `serde_json::Value` column takes expressions and placeholders
of `serde_json::Value` too, which is always a document. A document of another
type does not compile.

An `Option` of either form stores `None` as SQL `NULL`; `Json<Option<T>>`
stores it as JSON `null`. A nullable column reads both as `None`, unless `T`
itself reads JSON `null`, as `serde_json::Value` does.

A JSON column takes `is_null` and `is_not_null`, but no comparison or
ordering: PostgreSQL compares `jsonb`, MySQL bytes and SQLite the serialized
text, so `doc = ?` would answer differently on each. `Doc::BODY.eq(..)`
therefore does not compile.

### Expression and partial indexes

An index part is a column or an expression over the entity's columns, written
with the query DSL. `Kind::on_expr(name, expr)` starts an index over
one expression and `.and_expr(expr)` adds another; they can be mixed with
columns in any order. The entity is inferred from the expression's scope
(`lower(Account::NICK)` reads `Account`); an expression that reads no
columns, or one built unscoped by hand, names it: `on_expr::<Account>`. An
expression over another entity's columns does not compile. The expression's result type must be accepted by the kind exactly
as a column of that type would be (`IndexableBy<Kind>` for scalars, a
`JsonIndexKind` for JSON results), so `Gin::on_expr` over an integer
expression does not compile. `.filter(condition)` makes the index partial: only
rows meeting the condition are indexed, and a unique partial index constrains
only those rows. Calling `.filter` again ANDs the conditions in order
(`WHERE (a) AND (b)`). Each condition is checked against its own entity, so
an unchecked `Index::filter(DdlExpr::new(..))` stays unchecked next to a
typed one.

```rust,ignore
use rupa::dsl_std::lower;

Plan::new()
    .create_table(Table::of::<Account>())
    // CREATE UNIQUE INDEX .. ((lower("nick")))
    .create_index(BTree::on_expr("accounts_nick_lower", lower(Account::NICK)).unique())
    // CREATE UNIQUE INDEX .. ("bucket") WHERE "closed_at" IS NULL
    .create_index(
        BTree::on("accounts_open_bucket", Account::BUCKET)
            .unique()
            .filter(Account::CLOSED_AT.is_null()),
    )
```

Expressions and conditions are rendered in DDL mode, which differs from a
query in what it may hold: nothing is bound, so every value is written as a
checked literal (booleans, integers, finite floats, text and JSON; text with a
NUL, or with a backslash on MySQL, and values with no safe literal form such as
bytes, UUIDs and dates are refused). A column must belong to the entity the
index is built for: a typed handle records its table, so a column of another
entity is refused even when the two have a column of the same name
(`ExprRefusal::Column`, naming both tables). Hand-written entities build their
handles with `Column::scalar_in(Self::TABLE, "name")` (or `json_in`,
`nullable_json_in`) so that they are checked too; `Column::scalar(..)` has no
table and is only checked by name (it, `json`, `nullable_json` and
`with_encoding` need a `Relation`, so a dynamic column always has a table). Calls to the target dialect's built-in
aggregates (`count`, `sum`, `stddev`, ..), window functions (`row_number`, ..)
and well-known volatile functions (`now`, `random`, `uuid`,
`current_timestamp`, ..) are refused after DSL functions are lowered, so a
function built on one is refused too. A schema-qualified name
(`billing.total`) is a user function, except `pg_catalog.*` on PostgreSQL.
User-defined aggregates and volatile functions aren't known to rupa; the
database refuses them when the migration runs. A subquery is refused
(`ExprRefusal::Subquery`). These fail at preflight with
`SchemaError::Expression { object, dialect, reason: ExprRefusal }`. The same
renderer backs [CHECK constraints](#constraints).

Volatility is recognized by name, not declared: rupa cannot know whether an
arbitrary function is immutable, and a `#[dsl::function]` carries no such
flag. A function outside the recognized list, or one that is volatile through
its arguments (SQLite `datetime('now')`), reaches the database, which rejects
it when the migration runs (PostgreSQL requires index functions to be
`IMMUTABLE`).

The checksum records a DSL call in an index expression or condition by what it
lowers to on the target's dialect, and nothing about other dialects. Changing
how a `#[dsl::function]` lowers on one dialect changes the checksum of the
plans that use it on that dialect only, so treat it like any other change to a
migration applied there; targets on other engines are unaffected. See
[authoring](#authoring).

| | PostgreSQL | SQLite | MySQL (8.0.13+) |
|---|---|---|---|
| expression part | `((expr))` | `((expr))` | `((expr))`, functional key part |
| expression of unbounded `Text`, `Bytes` or `Json` type | yes | yes | refused: `IndexRefusal::UnboundedExpr` |
| `.cast::<VarChar<N>>()` | `CAST(x AS varchar(N))` | `substr(x, 1, N)` | `CAST(LEFT(x, N) AS CHAR(N) CHARACTER SET utf8mb4)` |
| partial index (`WHERE`) | yes | yes | refused: `IndexRefusal::Partial` |

MySQL refuses an index expression whose result type is unbounded because its
functional key parts cannot be `TEXT`, `BLOB` or `JSON`. The type is the
expression's Rust type. The DSL text functions `lower` and `upper` give back
the text type they are given, as MySQL types them: `lower` of a `VarChar<64>`
column is a `VarChar<64>` expression, which MySQL indexes, and `lower` of a
`String` column stays `String`, which it refuses; the refusal names both
remedies. Numeric expressions are built too.

A text expression whose length really changes gets a bound from an explicit
cast: `lower(Account::NICK).cast::<VarChar<64>>()` is an `Expr<VarChar<64>>`,
indexed on MySQL and checked like any DDL expression (its operand is refused
for the same aggregates, volatile functions and foreign columns). Its checksum
records the target length, so changing `N` changes the plan. Longer text keeps
its first `N` characters on every engine, as PostgreSQL's explicit cast does:

- PostgreSQL's `CAST(x AS varchar(N))` truncates silently.
- MySQL's bare `CAST(x AS CHAR(N))` truncates with a warning when read, but in
  strict mode rejects the write of a functional index part
  (`ERROR 3751: Data truncated for functional index`), so the same value
  would read cut and fail to store. rupa cuts with `LEFT` first, so neither
  happens. It also names the character set, so the indexed type never
  depends on the session that ran the DDL.
- SQLite's `CAST(x AS VARCHAR(N))` ignores the length, so the cast is
  rendered as `substr(x, 1, N)`.

A unique index over a cast therefore enforces uniqueness of the first `N`
characters. It never admits two rows whose whole values are equal, but two
values that share their first `N` characters collide even when they differ
later, with the database's duplicate-key error. Choose `N` at least as long
as the text can be, or index a `VarChar<N>` column (or a function of one)
directly, which needs no cast. Truncation was chosen over an error because no
engine can raise one from a cast inside an index expression consistently, and
PostgreSQL, the reference, truncates.

### Constraints

A table carries named `CHECK` and `UNIQUE` constraints next to its keys, and an
existing table gains or loses one through `add_constraint` and
`drop_constraint`. A `Check` holds a query condition, rendered in DDL mode like
an index expression (literals inline, nothing bound, aggregates, window
functions and volatile functions refused, columns checked against the entity),
and a `Unique` is built from typed column handles like an index. The existing
single-column `ColumnDef::unique` flag stays; it is unnamed.

```rust,ignore
use rupa::migrate::schema::{Check, ConstraintKind, Table, Unique};

Plan::new()
    .create_table(
        Table::of::<Post>()
            // CONSTRAINT "posts_title_nonempty" CHECK (..)
            .check(Check::on::<Post>("posts_title_nonempty", Post::TITLE.ne(String::new())))
            // CONSTRAINT "posts_author_slug" UNIQUE ("author_id", "slug")
            .unique(Unique::on("posts_author_slug", Post::AUTHOR_ID).and(Post::SLUG)),
    )
    .add_constraint(Author::TABLE, Unique::on("authors_name", Author::NAME))
    .drop_constraint(Post::TABLE, "posts_title_nonempty", ConstraintKind::Check)
```

`Check::on::<E>(name, condition)` is checked against `E`'s columns;
`Check::new(name, DdlExpr::new(node))` is unchecked. `Unique::new(name, columns)`
takes `IndexColumn`s for tables written as literals. `Table::constraint(..)`
takes any `Constraint`; adding a constraint of an existing name replaces it.
Dropping names the constraint's kind, because MySQL drops a check and a unique
constraint with different statements. `Table::without(column)` removes the
unique constraints over that column; a check stays.

| | PostgreSQL | MySQL | SQLite |
|---|---|---|---|
| `CHECK` / `UNIQUE` in `CREATE TABLE` | `CONSTRAINT n CHECK (..)` / `CONSTRAINT n UNIQUE (..)` | same, but a check needs 8.0.16+ | same |
| `AddConstraint` | `ALTER TABLE .. ADD CONSTRAINT` | `ALTER TABLE .. ADD CONSTRAINT` | refused: `SchemaError::ConstraintAlteration` |
| `DropConstraint` | `DROP CONSTRAINT n` | `DROP CHECK n` / `DROP INDEX n` | refused: `SchemaError::ConstraintAlteration` |
| `UNIQUE` over unbounded `Text`, `Bytes` or `Json` | yes | refused: `SchemaError::Unindexable` | yes |

Each column of a `Unique` or an `Index` built from typed or dynamic handles
records its table (`IndexColumn::table`), and rendering refuses a column of
another table with `SchemaError::ForeignColumn`, so `Unique::on("u",
Account::ID)` cannot silently constrain `authors.id`. A table-less handle of a
relation records the relation's table. `Unique::new` and `IndexColumn::new`
record none, and the recorded table is not part of the checksum.

MySQL refuses a `CHECK` over an `AUTO_INCREMENT` column (error 3818) and over a
column of a foreign key whose delete action is `CASCADE` or `SET NULL` (error
3823; `RESTRICT` and no action are fine). In `CREATE TABLE`, where the columns
are known, rupa refuses these at preflight with
`ExprRefusal::AutoIncrementColumn` and `ExprRefusal::ReferentialActionColumn`.
`add_constraint` has no table definition to look at, so the database decides
there.

**CHECK requires MySQL 8.0.16 or newer.** Earlier servers parse a `CHECK` and
silently ignore it, and rupa cannot see the server's version, so it renders the
constraint anyway. SQLite cannot add or drop a constraint on an existing table;
rupa refuses at preflight rather than approximate it (for instance a `UNIQUE`
as `CREATE UNIQUE INDEX`, which is a different object). Create the constraint
with its table, or rebuild the table in a script. A `UNIQUE` created with its
table is checked against the table's own column types on MySQL; one added to an
existing table against the types its handles recorded. A constraint violation
surfaces as a database error; a typed error for it is a separate issue.

The checksum records constraints, in order, only for tables that have them, so
tables without any keep their checksums. A unique constraint's column types are
not part of its identity, as for indexes.

### Comments

A table and each of its columns can carry a comment, plain text the database
stores with it: `Table::comment("..")` and `ColumnDef::comment("..")` set one
in `create_table` and `add_column_to`, and `Plan::comment_table(table, Some(..))`
and `Plan::comment_column(table, column)` change one on an existing object.
`None`, or a column that carries no comment, removes it.

```rust,ignore
Plan::new()
    .create_table(
        Table::named("vaults")
            .comment("Locked vaults, one per owner")
            .column(ColumnDef::new("id", ColumnType::BigInt).identity())
            .column(ColumnDef::new("token", ColumnType::Binary(16)).unique().comment("The vault's token"))
            .primary_key(["id"]),
    )
    .comment_table(TableRef::new("vaults"), Some("Vaults and their tokens"))
    .comment_column(
        TableRef::new("vaults"),
        ColumnDef::new("token", ColumnType::Binary(16)).unique().comment("The token that opens it"),
    )
    .comment_table(TableRef::new("vaults"), None)
```

| | PostgreSQL | MySQL | SQLite |
|---|---|---|---|
| Comment in `CREATE TABLE` or `AddColumn` | `COMMENT ON` statements after it | `COMMENT '..'` on a column, `COMMENT = '..'` on the table | stored nowhere, ignored |
| `CommentTable` | `COMMENT ON TABLE .. IS '..'` | `ALTER TABLE .. COMMENT = '..'` | nothing runs |
| `CommentColumn` | `COMMENT ON COLUMN .. IS '..'` | `ALTER TABLE .. MODIFY COLUMN ..` | nothing runs |
| Removing a comment | `IS NULL` | `COMMENT ''` | nothing runs |

SQLite has no comments, so it accepts the plan and stores nothing. A script
that holds only comment operations runs as an SQL comment, `/* this dialect
stores no comments */`. The text is a checked literal, never an expression:
text with a NUL is refused on every dialect and text with a backslash on
MySQL, before the target is touched.

**MySQL changes a column's comment only by restating the column.** There is no
statement that sets just the comment, so `comment_column` renders `MODIFY
COLUMN` from the `ColumnDef` it is given, and the definition must match the
existing column:

- the type, nullability, default and identity are restated; one that differs
  from the existing column's is **applied** with the comment, converting the
  stored values if the type changed;
- what a `ColumnDef` cannot express, such as a collation or `ON UPDATE
  CURRENT_TIMESTAMP`, is **lost**;
- `UNIQUE` and the length check of a `Binary(N)` column are left out of the
  restatement and stay as they are, since MySQL would add each a second time.

Write the `ALTER TABLE` as native SQL for a column that needs more.
PostgreSQL reads only the column's name and comment.

MySQL caps the length of a comment: 2048 characters for a table's and 1024 for
a column's. A server outside strict mode cuts longer text and only warns, so
rupa counts the characters itself and refuses a longer comment on MySQL at
preflight with `SchemaError::CommentLength`, before anything is sent. MySQL
also keeps no character above U+FFFF in a comment (an emoji, some CJK): it
stores comments as `utf8mb3` and replaces such a character with `?`, warning
only, even in strict mode. rupa refuses a comment with one on MySQL at
preflight with `SchemaError::CommentCharacter`. The other dialects have no
limit and keep every character.

The checksum records a comment only where there is one, so tables and columns
without comments keep their checksums. Changing a comment changes the
checksum of a planned migration that applied it, like any other change to the
plan.

### Types

A plan creates, changes, renames and drops enum and composite types with
`create_type`, `alter_type`, `rename_type` and `drop_type`. `create_type` takes
the `CustomType` a derive declares (`OrderStatus::TYPE`, `Address::TYPE`) or
one you write; the others name the type with a `TypeRef`, and `alter_type`
makes one `TypeChange`:

```rust,ignore
use rupa::migrate::schema::{ColumnType, TypeChange, TypeKind, TypeRef, ValuePosition};

const STATUS: TypeRef = TypeRef::named("order_status").in_schema("sales");
const ADDRESS: TypeRef = TypeRef::named("address").in_schema("sales");

Plan::new()
    .create_type(OrderStatus::TYPE)
    .create_type(Address::TYPE)
    .alter_type(STATUS, TypeChange::AddValue { value: "paid", position: ValuePosition::Before("new") })
    .alter_type(STATUS, TypeChange::RenameValue { from: "on hold", to: "held" })
    .alter_type(ADDRESS, TypeChange::AddAttribute { name: "city", ty: ColumnType::Text })
    .alter_type(ADDRESS, TypeChange::RenameAttribute { from: "zip code", to: "postcode" })
    .alter_type(ADDRESS, TypeChange::DropAttribute { name: "city" })
    .rename_type(ADDRESS, TypeKind::Composite, "shipping_address")
    .drop_type(STATUS, TypeKind::Enum)
```

On PostgreSQL each is one statement: `CREATE TYPE .. AS ENUM (..)` or
`AS (..)`, `ALTER TYPE .. ADD VALUE`, `RENAME VALUE`, `ADD ATTRIBUTE`,
`RENAME ATTRIBUTE`, `DROP ATTRIBUTE`, `ALTER ATTRIBUTE .. TYPE`, `RENAME TO`
and `DROP TYPE`. None adds `CASCADE`. PostgreSQL limits what can change:

| Step | PostgreSQL |
|---|---|
| `AddValue` | works, but the label can't be used until the transaction commits: [`commit()`](#transactions-inside-a-migration) before using it |
| `RenameValue`, `rename_type` | works |
| `AddAttribute`, `RenameAttribute`, `DropAttribute` | works while columns use the type |
| `AlterAttribute` (a field's new type) | refused while a column uses the type |
| Removing a label | not possible, so there is no such step |
| `drop_type` | refused while anything uses it |

A refused step fails its migration like any other statement. Replacing an
enum, such as to remove a label, is done with `sql` steps. A label is a
checked literal: one with a NUL, or longer than PostgreSQL's 63 bytes, is
refused at preflight with `SchemaError::TypeLabel`.

**MySQL and SQLite have no composite types.** A composite's step renders and
runs nothing there (its script in a plan is empty) and gives a
`Warning::NoCompositeTypes` that names the migration, the dialect and the
type: in `ApplyReport::warnings` and `RevertReport::warnings`, in the
`warnings` of `ApplyPlan` and `RevertPlan`, from `Catalog::warnings(engine)`
over every up and down plan, and in the CLI's `validate`, `plan`, `apply`,
`revert-plan` and `revert`. A column of a composite is still refused at
preflight, before the target is acquired, with `SchemaError::UnsupportedType`.
A step that names no kind, like `drop_type`, says which it is with
`TypeKind`, so the engines without types know whether to skip it.

**An enum's steps run on every engine**, as [Changing an
enum](#changing-an-enum) says. Arrays and sets are column types, not types of
their own, and `create_type` refuses them with
`SchemaError::UncreatableType`, whose `Uncreatable` says which, as it does
an enum without a PostgreSQL `name`.

Every part of a type step is in the checksum: the type, its schema, its kind,
each label and field, and where a new label goes. Plans without type steps keep
their checksums.

> **Upgrading matches.** `SchemaOp` has four new variants, `CreateType`,
> `AlterType`, `RenameType` and `DropType`; it is exhaustive on purpose, so a
> `match` that lists every variant needs arms for them. `ApplyReport`,
> `RevertReport`, `ApplyPlan` and `RevertPlan` gained a `warnings` field and
> are now `#[non_exhaustive]`: rupa builds them, and code of your own reads
> their fields. The commands' `Report` and its new struct variant
> `Validated { engine, warnings }` are `#[non_exhaustive]` too. `SchemaError`
> has new variants; it is `#[non_exhaustive]`.

#### Changing an enum

MySQL and SQLite have no enum types, so rupa changes the columns of the enum
instead. It knows them from the plans before the step: the ones this target
ran, and the ones its snapshot or adoption stands for. Where a snapshot has a
plan of schema steps alone, that plan tells what it made; otherwise the
migrations it covers do. A snapshot in SQL names no enum on MySQL and SQLite,
so its columns are of the enums that the covered plans gave the columns of the
same table and name.

```rust,ignore
// 1: the enum, and a table of it
Plan::new().create_type(OrderStatus::TYPE).create_table(Table::of::<Order>());

// 2: a label before the others
Plan::new().alter_type(STATUS, TypeChange::AddValue { value: "draft", position: ValuePosition::Before("new") });

// 3: another name for a label that rows have
Plan::new().alter_type(STATUS, TypeChange::RenameValue { from: "on hold", to: "held" });

// 4: a new column has the labels the enum has by now
Plan::new().add_column_to(INVOICES, ColumnDef::new("status", OrderStatus::COLUMN_TYPE));
```

| Step | MySQL | SQLite |
|---|---|---|
| `create_type` | nothing to run | nothing to run |
| `AddValue` | restates each column with the new labels | nothing to run |
| `RenameValue` | allows both labels, updates the rows, then drops the old label | updates the rows |
| `rename_type`, `drop_type` | nothing to run | nothing to run |

[Sets](#sets) of the enum change along on MySQL. PostgreSQL and SQLite store
their bits, so nothing runs for them there. On every engine a column made
from an enum type lists the labels the enum has at that step, whatever the
Rust enum has now.

- **MySQL restates a column from the definition the server reports**, so that
  it is required, its default, comment, collation, visibility and position stay.
  A default that is the renamed label changes with it. SQLite can't change a
  default, so there the rename is refused with `EnumColumnError::Default`.
- **Every column is checked before one changes.** A column that is missing, or
  has other labels than the plans say, fails the migration with
  `ValidationError::EnumColumn`, whose `EnumColumnError` names it, and the
  database is as it was. SQLite's columns list no labels, so it checks only
  that a column to update exists.
- **Plan steps are followed, and the SQL rupa reads.** With the
  `schema` feature of `rupa-migrate`, a column of the enum that a `sql` or
  `native` step or a scripted migration renames, drops or states again with
  `MODIFY` or `CHANGE` is known by its new name and labels on MySQL
  ([what is read](#what-the-checks-read-in-sql)). A column SQL makes only lists
  labels, not whose they are, so it keeps them. Without the feature and after
  SQL rupa can't read, one renamed or dropped there is reported missing. Use
  `rename_column`, `drop_column` and the other steps for the columns of an
  enum. On MySQL, `comment_column` on a column made elsewhere makes it known.
- **On SQLite a column of an enum is only text.** A script that makes a table
  again to change it keeps the columns of the enum: one that has the name of a
  dropped or renamed table and column of the same migration is taken for one of
  the enum too. Any other text column SQL makes isn't. A step warns with
  `UnknownEnumColumns` if a `CHECK` of such a column lists every label of the
  enum, or if no other column of the enum is known; a plain `TEXT` column beside
  known ones isn't told, so update its rows yourself.
- **`Warning::UnknownEnumColumns`** marks a step that may leave a column of
  the enum as it was: the plans before it show none, though something rupa
  can't read may have made one, no step creates the enum, or a snapshot in SQL
  lacks one that the plans it covers made. The step still runs. The warning is in the same places as `NoCompositeTypes`. It can't
  tell of a column made elsewhere if a plan creates the enum and other
  columns of it: change that one in a `sql` or `native` step of your own.
- **`drop_type` is refused while a column uses the enum**, on every engine and
  before the target is acquired. A set isn't a use of it, as on PostgreSQL:
  dropping the enum lets go of its sets, which keep their labels from then on.
  To let go of any column that is gone, `drop_type` the enum and `create_type`
  it again; both run nothing.
- **Name the type one way.** `order_status` and `public.order_status` are the
  same enum to rupa on MySQL and SQLite if only one of them occurs before.
  Once both do they are two, and a step on one warns if it may miss a column
  of the other.
- **A label can't be renamed to itself**, as on PostgreSQL.
- **The label in other places stays**: a check, an index condition, a
  generated column, a view or a trigger that names the old label keeps it on
  MySQL and SQLite. The update of the rows runs the table's triggers.
- **A foreign key between columns of the enum** holds again once all of them
  changed. MySQL checks no keys meanwhile, unless one of them names a column
  the plans don't know; it then refuses to move labels under that key.
- **MySQL's limits stay**: a set holds 64 labels, and renaming one needs room
  for both (`EnumColumnError::Full`). A label MySQL can't keep
  (`SchemaError::EnumLabel`) is refused at preflight where a column would take
  it.
- **Reverting an added label** has no step, since PostgreSQL can't remove
  one. A down plan leaves it in place on every engine, and adding it again
  finds the column as it should be on MySQL, but another step on the enum
  finds a label too many. Rename steps revert with a rename back.

**When a step fails on MySQL**, the statements before the failure stay: each
commits by itself. A refused column fails the migration before the first
statement. A failure after that leaves the attempt [uncertain](#recovery).
Each statement keeps the rows readable, and the step accepts a column that
has the old labels, both, or the new ones, so once the cause is fixed, recover
the attempt with `RecoveryAction::Restored` and apply again: the step goes on
with the columns that aren't finished. This holds for a migration of that one
step: any other step in it, another change of the enum included, would run
again over what it already did, so on MySQL give each change of an enum a
migration of its own. On SQLite the whole migration rolls back.

`plan` shows the statements. On MySQL they are an `Execution::Partial`, whose
`MODIFY COLUMN` ends in `...`: the rest of the column's definition, which only
the server knows. They are there to read, and the server refuses one that is
copied. The checksum has the step, not the statements, so editing an earlier
migration doesn't change it.

> **Upgrading.** `Session` has a new required method, `relabel`, which changes
> the columns of an enum; a session of your own forwards it like the others.
> `SchemaError::EnumTypeStep` is gone, since no engine refuses `AddValue` and
> `RenameValue` any more. `Execution::Static` still holds exactly what apply
> sends, so a plan that changes an enum on MySQL is an `Execution::Partial`
> instead (`"kind": "partial"` in the CLI's JSON): match it where you show or
> store the scripts of a plan. `Warning` has the new variant
> `UnknownEnumColumns` (`"unknown-enum-columns"`).

### Extending column types

A column type beyond the built-in ones is a Rust value type implementing
`ColumnKind`, whose `SPEC` is const data: a stable name (part of the
checksum), the type each dialect stores it as, the `SqlType` drivers bind and
decode with, and whether MySQL can key it (`bounded`). A dialect without a
type says why with `TypeSupport::Unsupported(reason)`; the plan then fails at
preflight with `SchemaError::UnsupportedType`, before the target is acquired.
`ColumnType::Kind(&SPEC)` (a reference, which keeps `ColumnType` small;
`SPEC.column_type()` builds it) is the type a literal table uses. Which index
kinds accept the type is opted into with `IndexableBy<K>` (a B-tree or hash
index comes with `ScalarColumn`). A kind that does not declare itself
`bounded` is treated like unbounded `Text`: MySQL refuses it in keys, `UNIQUE`
columns and indexes.

Kinds are supported in DDL and indexes. Their values round-trip through
entities only when every driver can bind the spec's `sql_type` directly into the
native type and decode it back. That holds for a text-like kind such as
`BigText` (`TEXT`, `MEDIUMTEXT`, `CLOB` with a text codec): implement
`ScalarColumn` next to `ColumnKind`, pointing `COLUMN_TYPE` at the spec, and
the type is an entity field, so `Table::of::<E>()`, `ColumnDef::of(..)`,
`schema::column::<T>(name)`, inserts and selects all work. Comparisons and
ordering (`eq`, `lt`, `in_`, `asc`, ..) also need `impl Comparable for BigText
{}`, a promise that its values compare the same way on every dialect it
targets. Both impls are written by hand: the codec cannot be derived from the
spec.

```rust,ignore
struct BigText(String);

impl ColumnKind for BigText {
    const SPEC: ColumnSpec = ColumnSpec::new("big-text", SqlType::Text)
        .postgres(TypeSupport::named("TEXT"))
        .mysql(TypeSupport::named("MEDIUMTEXT"))
        .sqlite(TypeSupport::named("CLOB"));
}

impl ScalarColumn for BigText {
    type Base = Self;
    const SQL_TYPE: SqlType = Self::SPEC.sql_type;
    const COLUMN_TYPE: ColumnType = Self::SPEC.column_type();
    // to_value / from_value
}

// Text compares as text everywhere: filters and ordering work.
impl Comparable for BigText {}
```

A kind whose native type needs a cast does not round-trip yet: PostgreSQL infers
a `tsvector` or `vector(N)` parameter, which a text bind is rejected for, and a
text decode rejects the column. Such a kind is declared like any other, but is not
an entity field type (no `ScalarColumn`), so it has no column handle: write its
columns and indexes literally (`Index::new` with `IndexColumn`, then
`.method(..)`), which are not checked against `IndexableBy`. Write and read its
values with raw SQL, casting through text, until
[#91](https://github.com/upwell-rs/rupa/issues/91) lets the query IR cast kind
columns:

```rust,ignore
struct Tsvector;

impl ColumnKind for Tsvector {
    const SPEC: ColumnSpec = ColumnSpec::new("tsvector", SqlType::Text)
        .postgres(TypeSupport::named("TSVECTOR"))
        .mysql(TypeSupport::Unsupported("MySQL has no tsvector type"))
        .sqlite(TypeSupport::Unsupported("SQLite has no tsvector type"));
}

// DDL: a literal column and a literal GIN index
let terms = ColumnDef::new("terms", Tsvector::SPEC.column_type());
let index = Index::new(
    "docs_terms",
    TableRef::new("docs"),
    [IndexColumn::new("terms", Tsvector::SPEC.column_type())],
)
.method(Gin::METHOD);

// values: a raw query with an explicit cast through text
raw()
    .sql("INSERT INTO docs (terms) VALUES (CAST(CAST(")
    .bind(text)
    .sql(" AS text) AS tsvector))")
    .affected()
    .execute(&conn)?;
```

Parameterized types use const generics: `TypeSupport::with_args("vector", &[N as u32])`
in `impl<const N: usize> ColumnKind for Vector<N>` renders `vector(3)` for
`Vector<3>`, and a type with no arguments renders bare. Like `Tsvector`, it
needs a cast for values. Every rendering-relevant field of the spec
(per-dialect names and arguments, whether a dialect supports the type, the
`SqlType`, `bounded`) is encoded in the migration checksum, so changing a kind's
rendering changes the checksum of the plans that use it; the wording of an
`Unsupported` reason is a diagnostic and is not.

`apply` renders every planned operation for the session's dialect before it
acquires the target. Scripted migrations run the same operations through
`Context::schema`. Changes SQLite can only make by rebuilding a table are not
offered; write them as SQL. Foreign keys are enforced while they run, so
dropping a table that others reference deletes its rows first, which fails or
cascades into them. A script cannot turn that off; with rusqlite, open the
connection with `SqliteExecutor::open("app.db")?.foreign_keys(false)?` before
`apply`.

## Applying a catalog

```rust,ignore
use rupa::migrate::sync::Apply;

let entries = application_migrations();
let catalog = Catalog::new("primary", VersionScheme::Numbered, &entries)?;
let report = catalog.apply(SqliteExecutor::open("app.db")?)?;

let client = postgres::Client::connect(url, postgres::NoTls)?;
let report = catalog.apply(PgExecutor::new(client))?;

let report = catalog.apply(MySqlExecutor::connect(mysql::Opts::from_url(url)?)?)?;
```

`Catalog::new` validates versions, duplicates, declared inputs and checksums without
opening a database, running a body or lowering a DSL call. Entries are sorted
numerically or by validated UTC timestamp. `entries()` exposes metadata, the
`source` path, the exact plan of planned entries, `checksum_for(dialect)` and
`body_checksummed()`; scripted Rust bodies are explicitly opaque.

`apply` consumes a dedicated native connection and closes it after the run,
including failure and unwind. Use a separate connection for the runtime pool,
with separate credentials where supported. Do not wrap application transactions
or manually assemble runner/session handles. The driver's `Session` trait is a
control contract for adapters; ordinary application code uses `catalog.apply`.
Sync and async runs share one runner body, so history, exclusion and failure
handling are identical in both modes.

A run that ends without returning (a dropped `apply` future, or a panic
unwinding through it) abandons its session: the runner's drop guard calls the
non-blocking `Session::abandon`, and a retained session then refuses every
statement with `StateError::Poisoned` (and a new run with `Error::History`).
Pools discard a connection a run left in this or any other unfinished state,
instead of handing it out again. A consumed connection is simply
closed, which on PostgreSQL rolls back the open transaction and releases the
lock; the journaled attempt stays running and blocks the next apply until it is
reconciled. Nothing an abandoned transactional body did is committed.

The apply path is strict: only the policies the session supports
(`Session::POLICIES`). An unsupported policy is rejected before
initialization and is never downgraded: SQLite runs `TransactionalRequired`
only, PostgreSQL also `NonTransactional`, and MySQL `NonTransactional` only,
because it commits DDL implicitly. A nonempty unmanaged target is refused
until it is [adopted](#adopting-an-existing-database); absence of a history
table is not proof of freshness. Changed or missing applied artifacts, late
arrivals and uncovered artifacts block pending work with `Error::Blocked`,
whose `Blocker`s name each artifact. There is no silent reordering, checksum
replacement or automatic body retry.

`ApplyOptions::through` stops an apply at a version: later versions stay
pending, and a late version above it is left pending rather than refused.

### Transactions inside a migration

A transactional migration runs in one transaction. A plan that needs several,
such as to use a new label of a PostgreSQL enum, commits between its
operations:

```rust,ignore
Plan::new()
    .alter_type(STATUS, TypeChange::AddValue { value: "paid", position: ValuePosition::Last })
    .commit()
    .sql("UPDATE orders SET status = 'paid' WHERE paid_at IS NOT NULL")
```

In `schema_change!` a `transaction` block does the same. The steps outside a
block form transactions of their own, in order:

```rust,ignore
transaction {
    alter_type "tier" {
        add value "Trial" before "Free";
        add value "Partner" after "Paid";
        rename value "Paid" to "Plus";
    }
}
sql "UPDATE customers SET tier = 'Trial' WHERE visits = 0";
```

Use it where one migration needs an earlier step to be committed, such as here.
Otherwise the advice is still two migrations: each can be reverted and retried
on its own.

Each **part** commits with its own row in the journal, so what the journal
says and what the database holds can't differ. If a part fails, or its runner
dies, the parts before it stay. The next `apply` continues with the first part
that didn't commit, under a new attempt: no part runs twice, and none is
skipped. `ApplyReport::unfinished` and `Status::unfinished` say how far it got.

While a migration is unfinished, it comes before everything else:

- `apply` runs it before any other version, and refuses to stop at a version
  below it. A changed checksum or a missing migration is refused, with
  `Blocker::Unfinished` beside `Changed` or `Missing`.
- `revert` is refused with `Blocker::Unfinished`.
- If it can't finish, [recover](#recovery) its attempt. `Completed` asserts
  that you ran the remaining parts yourself. `Restored` asserts that you undid
  the committed ones, and the next `apply` starts with the first part, or with
  a corrected plan.

What to know when writing one:

- Only a commit between operations makes a part. One at the start or the end,
  or after another one, does nothing. A plan of nothing but commits is empty,
  and refused.
- The checksum covers every commit as written, even one that does nothing. A
  plan without commits keeps its checksum.
- A later part may run on another connection, so it can't use temporary tables
  or settings of an earlier one.
- A down plan or a snapshot with a commit is refused when the catalog is built
  (`ValidationError::DownCommit`, `ValidationError::SnapshotCommit`).
- Without a transaction there is nothing to commit: on MySQL, and in a
  `nontransactional` migration on PostgreSQL, the commits do nothing.
- `.sql` files and scripted migrations have no parts.

`plan` lists the scripts of the parts that remain. `Step::transactions` says
how many of them each transaction runs, and `Step::committed` how many parts
are done.

> **Upgrading.** An existing target needs no change, and its journal is read
> as before. An older rupa can't read a journal with a part's row in it, also
> after the migration has finished: every command that reads the coverage
> fails with `invalid coverage row`, before it runs anything. Upgrade every runner of a
> target before the first migration with a commit. `Operation` has a new
> variant `Commit` and is `#[non_exhaustive]`; `Session` has the new required
> methods `unfinished` and `commit_part`; `Records`, `Status` and `Step` have
> new fields, and `Status` and `Step` are `#[non_exhaustive]`.

### Late artifacts

A late artifact is a pending version below the newest installed one, such as
`101` merged after a target installed `100` and `102`. Strict apply, the
default, refuses it before running anything. An operator who has checked that
both orders are correct can permit it for one run:

```rust,ignore
use rupa::migrate::{ApplyOptions, Order, sync::{Apply, Inspect}};

let options = ApplyOptions::new().order(Order::AllowLate);

let plan = catalog.plan_with(connect()?, &options)?;  // plan.late == [101]
let report = catalog.apply_with(connect()?, &options)?;

assert_eq!(report.late, report.applied);              // [101]
```

The late version runs after the installed ones and gets a new installation
rank, so history records `100, 102, 101`. The report lists it in `late`, and a
plan with the same options lists it in `ApplyPlan::late` instead of as a
blocker. Once installed, it is no longer late. The permission is per run, not
per artifact: it makes the operator acknowledge the target's actual order. The
engine cannot prove two migrations commute; their author answers for both
orders. It lifts only `Blocker::Late`. Missing, changed and duplicate history,
interrupted or unresolved attempts, uncovered artifacts, and another stream or
scheme still refuse the run.

### Initializing from a snapshot

A snapshot creates, on a fresh target, the state of every incremental at or
below its version, so a new database need not replay the whole history. The
catalog derives its coverage manifest, every such incremental with its
checksum, and makes it part of the snapshot's checksum: editing a covered
incremental, or adding one at or below the snapshot's version, changes the
snapshot. Adding one above it does not.

On a target that has never been initialized, `apply` runs the
newest snapshot at or below `ApplyOptions::through` (or the newest of all),
records its manifest as covered, and then runs only the incrementals above
it. Without an eligible snapshot it replays the incrementals.
`Init::FullReplay` always replays them, for operators and for equivalence
tests:

```rust,ignore
use rupa::migrate::{ApplyOptions, Init, sync::Apply};

let report = catalog.apply(connect()?)?;
assert_eq!(report.snapshot, Some(v3));      // ran snapshot 3
assert_eq!(report.covered, [v1, v2, v3]);   // recorded, never run
assert_eq!(report.applied, [v4]);           // the tail

let replay = ApplyOptions::new().init(Init::FullReplay);
catalog.apply_with(connect()?, &replay)?;   // runs 1, 2, 3 and 4
```

A target is initialized once its journal records a completed installation
or a coverage claim (`Status::initialized`). A journal of failed or
rolled-back attempts only is not, so a failed first snapshot runs again on
the next `apply`. An interrupted one is first recorded rolled back by an
`apply` that stops with `Error::Reconciled`; the `apply` after it runs the
snapshot. Reverting every installation does not make a target
uninitialized, so it replays. A snapshot never runs on an initialized target, even if it is newer
than everything installed: it describes how to create a database, not how to
change one. Covered incrementals are not installations. History lists only
what ran, and `status` reports the claim as `Status::coverage`: its boundary,
the snapshot's installation rank and checksum, and the covered versions with
the checksums they stood for. The snapshot and its coverage commit with the
snapshot's completion. Two runners on one fresh target serialize, and the
second finds it managed. The covered sources stay in the catalog: a missing
or changed covered incremental or snapshot blocks every later run. A snapshot
is not permission to delete its source chain.

An incremental added later at or below the boundary is not covered:
`Blocker::Uncovered` refuses every run, whatever the order permission, and
names the artifact and the boundary. Write a corrective migration above the
boundary instead.

## Reverting

A revert undoes installations with their authored down bodies, newest
installation first. It is always an explicit operation; nothing reverts
automatically.

```rust,ignore
use rupa::migrate::{RevertTarget, sync::{Inspect, Revert}};

// Every installation of a version above 100.
let plan = catalog.revert_plan(connect()?, RevertTarget::To(v100))?;
let report = catalog.revert(connect()?, RevertTarget::To(v100))?;

// The newest installation, whatever its version.
catalog.revert(connect()?, RevertTarget::Last(1))?;
```

Undo follows installation order, not version order. With history installed as
`100, 102, 101`, reverting to `100` undoes `101` and then `102`. A version
target may only undo the newest installations: reverting the same history to
`101` would undo `102` alone and leave `101` installed on top of it, so it is
refused with `Blocker::Interleaved(101)`. `RevertTarget::Last(n)` undoes the
`n` newest installations; asking for more than are installed is refused with
`Blocker::Exceeds`.

Everything is checked before the first down body runs, under the same
exclusion as `apply`. History must match the catalog (missing, changed and
duplicate artifacts refuse a revert as they refuse an apply), and every
selected installation needs a down body: one without refuses the whole revert
with `Blocker::Irreversible`. An [unfinished migration](#transactions-inside-a-migration)
refuses every revert. Late artifacts never block a revert. Interrupted
and unresolved attempts do, and so do uncovered artifacts. A revert reaches a
snapshot or adoption boundary but never crosses it: the covered incrementals
never ran individually, so a version target below the boundary is refused
with `Blocker::Boundary`. Reverting the tail keeps the coverage, so the next
apply runs the tail again, not the snapshot.

Each down body runs as its own journaled attempt under the artifact's policy,
and commits on its own. A later failure keeps the earlier undos: the
`RunError` carries a `RevertReport` whose `reverted` lists them and whose
`remaining` is the installed stack the failure left. A completed undo appends a
`down` event and keeps the installation's journal row. Applying the artifact
again gives it a new installation rank. An undone version below an installed
one is late, so applying it again needs [late permission](#late-artifacts).

A scripted migration declares its down body by defining `Migration::down`, and
`rupa-build` marks it reversible when the impl does. A hand-written catalog
declares it with `MigrationInfo::reversal` returning `Reversal::Imperative`. If
it declares a down body that its impl does not provide, the revert fails with
`Error::MissingDown` and rolls the attempt back. A down body is not a promise
to restore deleted data, only to undo what its migration did to the schema.

## Adopting an existing database

A database that already holds the schema, created before Rupa managed it or
restored from elsewhere, is unmanaged: `apply` refuses it. Adoption records,
on the operator's assertion, that it is equivalent to every incremental at or
below a version. It executes no body and proves nothing for you: compare the
schema and required data first.

```rust,ignore
use rupa::migrate::{Adoption, sync::Adopt};

let adoption = Adoption::new(v2, "restored from the legacy schema")
    .with_evidence("schema diff in INC-1234");
let report = catalog.adopt(connect()?, &adoption)?;  // report.adopted == [1, 2]

catalog.apply(connect()?)?;                           // runs only 3 and later
```

Under the same exclusion as `apply`, adoption creates the journal with an
`adopt` event holding the reason and evidence and the adopted incrementals as
covered, in one transaction (on MySQL, after the journal's implicitly
committed creation). It refuses with a typed `AdoptionError` when there is no
reason, when no incremental is at or below the version, when the target is
fresh (`apply` creates its schema instead), and when it already has a journal:
a managed target is never adopted again, and adoption never settles an
uncertain attempt. After adoption the target is managed: the same coverage
rules as a snapshot apply, so a later incremental at or below the boundary is
uncovered, and no revert crosses the boundary.

## Inspecting a target

Three read-only checks answer what `apply` would do before anyone runs it.
None of them takes exclusion, creates a journal, writes or executes a body.

```rust,ignore
use rupa::migrate::{Engine, sync::Inspect};

// Offline, in CI: the catalog against what an engine's sessions can execute.
catalog.validate(Engine::Postgres)?;

// Or against every engine.
Engine::ALL.iter().try_for_each(|engine| catalog.validate(*engine))?;

// The catalog against a target.
let status = catalog.status(connect()?)?;

// What apply would run there: the status and every pending step.
let plan = catalog.plan(connect()?)?;
```

`validate` runs the checks `apply` runs before it touches a target: supported
policies, planned scripts that pass the engine's grammar, schema
operations that render for it, and the engine's lowering of every DSL call.

`status` classifies the target as `Fresh`, `Managed`, `Unmanaged` or
`Uncertain` (running attempts or an owner claim). It returns the installed
history with each entry's provenance, the running attempts, the pending catalog
entries, and every `Blocker`, each with the version, checksum or attempt it
concerns:

| blocker | apply would |
|---|---|
| `Unmanaged` | refuse the target until it is adopted |
| `Stream` | refuse a journal of another stream or version scheme |
| `Locked` | report `Error::Busy`: a live runner holds the PostgreSQL or MySQL lock |
| `Claimed` | report `Error::Busy` until SQLite's owner claim is released |
| `Interrupted(attempt)` | record it rolled back and stop with `Error::Reconciled` |
| `Unfinished(migration)` | refuse to run while an [unfinished migration](#transactions-inside-a-migration) is above the target version, or changed or missing in the catalog |
| `Unresolved(attempt)` | stop with `Error::Uncertain` until it is [recovered](#recovery) |
| `Missing`, `Changed`, `Duplicate` | refuse history that no longer matches the catalog (`Error::Blocked`) |
| `Late` | refuse a version below an installed one, unless the run [allows late work](#late-artifacts) |
| `Uncovered` | refuse an incremental at or below the coverage boundary that the claim does not list |

A [revert plan](#reverting) adds its own: `Irreversible`, `Interleaved`,
`Exceeds` and `Boundary`.

`apply` runs the pending entries only when there are no blockers. While a
runner is live, its running attempts are listed but not reported as
blockers, since they may be in progress.

A migration with `commit()` whose attempt was interrupted has no
`Interrupted` blocker: `apply` continues it. If any of its parts are
committed, `Status::unfinished` says how many.

`plan` returns the status and one `Step` per entry `apply` would run, in
order, a selected snapshot first (`plan_with` takes the same `ApplyOptions`
as `apply_with`), and in `covered` what that snapshot covers. A step holds
the entry's version, checksum, kind and policy, and its `Execution`. A
planned body is `Static`, with its exact scripts rendered for the session's
dialect, or `Partial` if it [changes an enum](#changing-an-enum) on MySQL. A
Rust body is `Opaque` until it runs.

The engines read inside a snapshot the server refuses to write through
(`READ ONLY` on PostgreSQL and MySQL; a deferred read transaction on SQLite).
They observe exclusion without taking it: the advisory lock in `pg_locks`,
`IS_USED_LOCK` on MySQL, and the claim column on SQLite. They never wait for
exclusion. On SQLite in rollback-journal mode, a read waits, up to the
connection's `busy_timeout`, while a writer holds its exclusive lock to
commit, and fails if the timeout runs out. WAL readers never wait. A status
is a snapshot, and a runner may start right after it was read. `apply`
re-checks everything under exclusion.

### What the checks read in SQL

`validate`, `plan` and `apply` follow what each migration makes, renames and
drops, and refuse a step on something an earlier one dropped or renamed. With
the `schema` feature of `rupa-migrate` they follow SQL too: scripted migrations,
`sql` steps and `native` steps for the engine. Without the feature, anything a
SQL step may have changed is unknown from there on.

Beside tables and types, they carry the other things with a name that a script
makes: schemas, functions, procedures, aggregates, sequences, views,
materialized views, triggers, events and extensions. Rupa has no steps for
those, so they are written in SQL, and each one is known until a migration drops
or renames it:

| A migration | Result |
|---|---|
| uses, changes or drops something an earlier migration dropped | an error naming both |
| creates something that exists, without `IF NOT EXISTS` or `OR REPLACE` | an error naming both |
| drops a type or a function that a column, a default, a trigger or a signature still uses, without `CASCADE`, on PostgreSQL | an error naming what uses it |
| uses a name no migration creates | `Warning::UnknownName` from `validate`; `apply` sends it |

A [snapshot](#initializing-from-a-snapshot) starts with nothing but what it creates itself.

- **PostgreSQL tells functions apart by their arguments**, so `f(int)` and
  `f(text)` are two. `DROP FUNCTION f` means the only one.
- **A trigger's name belongs to its table** on PostgreSQL, and to the whole
  database on MySQL and SQLite.
- **Bodies aren't looked into.** Whether a function, a trigger or a view still
  works after what it reads has changed is left to the database. So is dropping
  a function that is only called with arguments, since their types decide which
  one is meant.
- **`DROP COLUMN .. CASCADE` takes the views that read the column** on
  PostgreSQL, also through `*`, `TABLE t`, `NATURAL`, `USING` or an alias with
  other column names. Where the query leaves open which column it reads, as
  with the rows of a function, it is unknown from there on.
- **What a `CASCADE` may take is unknown** to a check from then on, and nothing
  is refused because of it.

On PostgreSQL:

| Statement | Read as |
|---|---|
| `CREATE`, `ALTER`, `DROP` and renames of tables, their columns, constraints and indexes, and of enum, composite, range and domain types; `COMMENT ON` those | the change it makes |
| `CREATE`, `ALTER`, `DROP` and renames of schemas, functions, procedures, aggregates, sequences, views, materialized views, triggers and extensions | names that are taken, with the arguments of a function and the table of a trigger; what else they are isn't kept |
| sequences of `serial` and identity columns, temporary relations, indexes on views | names taken, also through renames |
| `DROP .. CASCADE` | what goes along: computed columns, columns of a dropped type, foreign keys resting on a dropped key or unique index, views, functions and triggers that name what is dropped |
| operators, casts, operator classes, access methods, text search objects and transforms | nothing changes, but `DROP FUNCTION .. CASCADE` of a function one of them is made with is unknown from there on, if a view, a routine or an expression is left that may use it |
| what every database starts with: the schema `public` and the extension `plpgsql` | nothing changes, as `read_schema` leaves them out |
| `ALTER .. IF EXISTS` of something that isn't there | nothing changes |
| policies, rules, event triggers, grants, `INSERT`, `UPDATE`, `DELETE`, `SELECT` of PostgreSQL's own functions, also to fill a temporary table or a materialized view, `EXPLAIN` without `ANALYZE` | nothing changes |
| `DO`, `CALL`, `SELECT` of other functions, of one SQL made with the name of a built-in one, and of those that run SQL, such as `query_to_xml`, also to fill a temporary table or a materialized view, `CREATE TABLE .. AS`, `SELECT .. INTO`, `LIKE`, `INHERITS`, partitions, writes to `pg_catalog`, a `DROP .. CASCADE` of something a default, a computed column, a check or an index names or calls a function of, of one of two keys a foreign key may rest on, or of an extension, a language or an access method, an unnamed index on `OVERLAPS` or `IS NORMALIZED`, anything rupa doesn't know | unknown from there on |
| a data change that calls a function rupa doesn't know | nothing changes for `Folder`, unknown from there on for a check |
| `EXPLAIN ANALYZE` | what the statement after it is read as, since that runs |
| a changed `search_path`, `SET LOCAL SCHEMA` or role | unknown for the rest of the migration |

On MySQL 8.0 and later:

| Statement | Read as |
|---|---|
| `CREATE TABLE`, also `LIKE` another, `ALTER TABLE`, `RENAME TABLE`, `DROP TABLE`, `CREATE INDEX`, `DROP INDEX` | the change it makes, with the names MySQL gives to indexes, foreign keys and checks without one, and the index it makes for a foreign key |
| `MODIFY` and `CHANGE` | the whole column anew: a `NOT NULL`, default, comment or `AUTO_INCREMENT` that isn't repeated is gone |
| views, functions, procedures, triggers and events | names taken; a trigger goes with its table, and an event with a last run (`AT`, or `EVERY` with `ENDS`) may be gone after it, unless it says `ON COMPLETION PRESERVE` or `ALTER EVENT` takes that end away; a function of a library (`SONAME`) belongs to the server and isn't in the schema |
| temporary tables | names taken; one hides the table of its name |
| grants, `INSERT`, `UPDATE`, `DELETE`, `SELECT`, `TRUNCATE`, an event that only changes data | nothing changes: a function or a trigger they run can't change a table on MySQL |
| `CALL`, `CREATE TABLE .. SELECT`, a table with another engine than InnoDB, a name with a database (`app.users`), `REFERENCES` in a column, a primary key on a prefix or `DESC`, `DROP COLUMN a, ADD COLUMN a` in one statement while a key holds `a`, `CONVERT TO CHARACTER SET` on `TINYTEXT`, `TEXT` or `MEDIUMTEXT` columns, `TEXT(n)` whose type depends on the character set, an event that changes a table, anything rupa doesn't know | unknown from there on |
| what a script may not hold, such as `SET`, `USE`, `PREPARE` and `/*! .. */` | unknown for a check; `Folder` refuses it |

On SQLite:

| Statement | Read as |
|---|---|
| `CREATE TABLE`, `ALTER TABLE`, `DROP TABLE`, `CREATE INDEX`, `DROP INDEX` | the change it makes; a lone `INTEGER` primary key, with or without `AUTOINCREMENT`, is an identity unless the table is `WITHOUT ROWID` |
| `CREATE TABLE new`, `INSERT INTO new SELECT`, `DROP TABLE old`, `ALTER TABLE new RENAME TO old` | the changed table, which the foreign keys of other tables still reference. If the old table is renamed first, they follow it, as in SQLite |
| views and triggers | names taken; a trigger goes with its table or view, and is one statement, with its `;` and `CASE .. END` |
| temporary tables | names taken; one hides the table of its name |
| `INSERT`, `UPDATE`, `DELETE`, `SELECT`, `PRAGMA`, `ANALYZE`, `REINDEX`, `VACUUM`, `EXPLAIN` | nothing changes |
| a column without a type, `CREATE TABLE .. AS`, virtual tables, writes to `sqlite_schema`, `PRAGMA` that sets `writable_schema`, `legacy_alter_table` or `schema_version`, `ATTACH`, names in an attached database, `BEGIN`, `COMMIT` and savepoints, anything rupa doesn't know | unknown from there on |
| a name in double quotes in an index that no column has, which SQLite takes for a string | that string for a check; `Folder` refuses it |
| `DROP COLUMN` of a column that a key, an index or a computed column names, which SQLite refuses | dropped with them for a check; `Folder` refuses it |

A `Folder` reports an unsigned column as `DatabaseColumnType::Unknown`, as
`read_schema` does, and an index expression as it is written, where a server
reports its own spelling. SQLite keeps what is written, but may put other quotes
around a renamed column than `Folder` does.

- **A check refuses only what the database would refuse.** SQL it can't read
  leaves what comes before it uncertain, and later steps on that run as written.
- **A name no migration creates** gives `Warning::UnknownName`, in SQL as in
  other steps, and is sent as written.
- **`t` and `public.t` may be two tables** to a check, since the search path of
  the target isn't known, and so may `t` and `main.t` on SQLite.
- **SQL never changes a checksum** or a statement rupa sends.

`Folder` builds a `DatabaseSchema` from the same migrations without a database,
with the names of the other objects in `objects`, as `read_schema` finds them. It
can't be uncertain: SQL it can't read is a `FoldError` with the file, the
line and the statement. Of the statement the error's `Display` and `Debug` show
what comes before the first literal, since that may be a secret, and `***` for
the rest. If quotes don't match up or touch other text somewhere in the script,
they show only `***`. On SQLite text in double quotes counts as a literal where
it may be one, and so does a word after `DEFAULT`.

Every engine also takes some secrets without quotes, as PostgreSQL does in
`ALTER FUNCTION f() SET app.token = secret`. So a statement that isn't on rows, a
table, an index or a view, such as `CREATE USER`, `ALTER ROLE` or `PRAGMA`, shows
only the keywords it starts with. On PostgreSQL those on types, sequences and
schemas are shown as well, all of them only up to a list of options (`WITH (..)`,
`SET (..)`), and what creates or alters a function, a procedure, an aggregate, a
trigger or an extension is shown up to its name.

On PostgreSQL `public.t` is `t` for `Folder`, as with its own search path, and on
SQLite `main.t` is. On every engine `--` lines become the `docs` of a table, a
column or a type:

```sql
-- The header of the script is not documentation.

-- Who may sign in
CREATE TABLE users (
    -- Never reused
    id bigint PRIMARY KEY,
    email text NOT NULL -- as typed
);
```

The lines must stand directly above what they describe, or after a column on
its line. A blank line between them ends the comment. Of several columns on one
line, only the first can take the lines above. If the `CREATE` stands on that
line too, they describe the table or type instead.

## Operator commands

The `migration-commands` feature turns every operation above into a command
an operator, a deployment script or CI can run. The commands call the same
engine as the library examples in this guide. `migration-cli` adds a clap
command line for them. Rupa ships no binary: your application's own `main`,
or a command line it already has, runs them.

| command | CLI | target access | library call |
|---|---|---|---|
| `Create` | `create <name>` | none: writes source files | — |
| `Validate(engine)` | `validate [--engine <engine>]` (every engine without one, naming each it fails for) | none | `Catalog::validate` |
| `Status` | `status` | read only | `Inspect::status` |
| `Plan(options)` | `plan [--through V] [--allow-late] [--full-replay]` | read only | `Inspect::plan_with` |
| `RevertPlan(target)` | `revert (--to V \| --last N) --dry-run` | read only | `Inspect::revert_plan` |
| `Apply(options)` | `apply [--through V] [--allow-late] [--full-replay]` | exclusive | `Apply::apply_with` |
| `Revert(target)` | `revert (--to V \| --last N)` | exclusive | `Revert::revert` |
| `Adopt(adoption)` | `adopt --through V --reason R [--evidence E]` | exclusive | `Adopt::adopt` |
| `Recover(recovery)` | `recover (completed <id> \| restored <id> \| release-claim) --reason R [--evidence E]` | exclusive | `Recover::recover` |

Embed `Migrate` once per stream; each stream needs its own database:

```rust,ignore
use clap::{Parser, Subcommand};
use rupa::migrate::commands::cli::{Migrate, sync::execute};

#[derive(Parser)]
struct App {
    #[command(subcommand)]
    stream: Stream,
}

#[derive(Subcommand)]
enum Stream {
    Primary(Migrate),
    Reporting(Migrate),
}

fn main() -> std::process::ExitCode {
    let connect = |url: Option<&str>| SqliteExecutor::open(url.unwrap_or("app.db"));

    match App::parse().stream {
        Stream::Primary(migrate) => {
            execute(&migrate, &db::migrations::catalog().expect("valid catalog"), connect)
        }
        Stream::Reporting(migrate) => {
            execute(&migrate, &db::reporting::catalog().expect("valid catalog"), connect)
        }
    }
    .into()
}
```

`execute` prints the outcome and returns its `Exit`, which converts into an
`ExitCode`.

`cli::sync::main(&catalog, connect)` parses the process arguments itself, for
a program that only runs migrations. Async sessions use `cli::asynchronous`,
whose `connect` returns a future. Without clap, build a `Command` and call
`commands::sync::run(&catalog, &command, connect)`, which returns an `Outcome`.
The CLI passes `--url` (or `DATABASE_URL`) to `connect`, and calls it only for
commands that touch the target. `create` and `validate` never connect.
Examples: [`examples/migrations`](../examples/migrations/app/src/main.rs).

`create` never reads the target. A numbered incremental gets the newest
version in the catalog or the directory plus one, padded like the existing
file names. A timestamped incremental gets the current UTC second. A snapshot
(`--snapshot`) gets the newest incremental's version, in `snapshots/`.
`--as sql|planned|sync|async` picks a `.sql` script, a `PlannedMigration`, or
an imperative `Migration` in either mode. `--down` adds a `.down.sql` sibling
or a `down` method. It refuses a name rupa-build would reject and a version
that is already taken, and it never overwrites a file. Two branches can still
create the same version. The build then fails on the duplicate, and one
branch renames its file before merging.

### Reports and exit statuses

`--format human` (the default) prints lines for people: a successful outcome
to stdout, any other to stderr. `--format json` prints one JSON document to
stdout, tagged `"format": "rupa-migrate-report/1"`:

```json
{
  "format": "rupa-migrate-report/1",
  "command": "apply",
  "stream": "primary",
  "scheme": "numbered",
  "target": "postgres://app:***@db/app",
  "exit": { "code": 7, "status": "migration" },
  "report": { "snapshot": null, "covered": [], "applied": ["4"], "late": [], "unfinished": null },
  "failure": {
    "status": "migration",
    "message": "migration 5 failed: …",
    "causes": ["…"],
    "migration": "5",
    "source": "0005_backfill.rs",
    "blockers": [],
    "engines": [],
    "cleanup": []
  }
}
```

`report` holds what the command found or committed. A failed `apply` or
`revert` still reports what it committed before the failure. `failure` holds
the error, its source chain, the failed migration with its source file,
every blocker, each with a `kind`, its identity and a readable `message`, and,
for `validate`, the `engines` the catalog is invalid for. Validating every
engine checks them all: the message names the first engine and its error, and
each other engine's error follows in `causes`.
Status entries carry their `source` file too, and `body_checksummed`, which is
`false` for a scripted migration whose code is not checksummed (human output
shows `[0005_backfill.rs; code not checksummed]`). A status, and the `status` of
a plan or revert plan, names the target's `dialect` (`postgresql`, `mysql` or
`sqlite`): the dialect whose checksums it compared and whose scripts it
rendered. A top-level `warnings` array lists what ran nothing, each with a
`kind` (`no-composite-types`), the `version`, the `dialect`, the `type` as
`schema` and `name`, and a readable `message`; human output prints each as a
`warning:` line. `unfinished`, in a status and an `apply` report, is a
[migration only some parts of which are committed](#transactions-inside-a-migration):
its `attempt`, `version`, `checksum`, committed `parts`, and the `total` where
the catalog tells it. A step to apply has `committed` and `transactions`.
Version 1 only ever gains fields.

| exit | status | meaning |
|---|---|---|
| 0 | `success` | done; a status or plan found nothing blocking |
| 1 | `failed` | the database or filesystem failed, or the target was unreachable |
| 2 | `usage` | invalid arguments, such as a version the stream's scheme rejects |
| 3 | `blocked` | refused before changing anything, or a status or plan reports blockers |
| 4 | `busy` | another runner owns the target, or SQLite's claim is set |
| 5 | `uncertain` | an unresolved attempt needs [recovery](#recovery) |
| 6 | `reconciled` | interrupted attempts were rolled back; rerun the interrupted apply or revert |
| 7 | `migration` | a migration body failed; earlier commits remain |

Every rendered outcome passes through a `Redactor`. The CLI masks the
password of `--url` (the userinfo password, and any `password`, `pass` or
`sslpassword` parameter or keyword) as written, percent-decoded and
JSON-escaped, so a driver error that echoes the connection string shows `***`.
Passwords are found the way the drivers read them (`rupa::core::config::secret`):
an unencoded `/`, `?`, `#` or `@` in a password, or spaces around `=` in a
keyword string, are still masked. With `run`, pass
your own: `outcome.render(Format::Json, &Redactor::new().url(&url).secret(&token))`.

`adopt` and `recover` reports state the assertion they recorded and that
nothing verified it (`"verified": false`). The journal keeps the reason and
evidence. [Operating migrations](migrations-runbooks.md) has runbooks for
recovery, stale SQLite claims, adoption, rollback limits and rolling
deployments.

## Authoring

Use `sql_migration!` for a zero-sized type backed by an explicitly named SQL file,
then put `Planned<ThatType>` in `migration_catalog!`. An optional
`policy: NonTransactional,` field (before `up`) declares nontransactional work;
it defaults to `TransactionalRequired`. An optional `down: "file.down.sql",`
field (after `up`) makes it reversible. Native SQLite parses scripts,
so quoted/comment semicolons are not split manually. Planned SQL is normalized
and checksummed independently of any dialect; `apply` lexically checks it with
the session dialect's grammar before acquiring the target. SQLite and
PostgreSQL and MySQL have script grammars; other dialects reject scripts
explicitly (`ScriptError::Dialect`).

The PostgreSQL grammar assumes `standard_conforming_strings` (the migration
connection must have it on) and keeps standard and `E''` strings, quoted
identifiers, nested block comments and dollar-quoted bodies whole. PostgreSQL
has no client-side authorizer, so statements the runner owns are refused before
dispatch (`ScriptError::Forbidden` with a `ScriptRule`): transaction control,
session-level `SET`, `set_config`, `RESET`, `DISCARD`, `LISTEN` and `UNLISTEN`
(`SET LOCAL`, `SET CONSTRAINTS` and `SET TRANSACTION` are allowed, except
`standard_conforming_strings` after a `SET` or `RESET` anywhere in a statement,
and `UPDATE pg_settings`: the session checks the setting when it starts, and
turning it off would make the server read strings differently; a dollar-quoted
body can still turn it off, so the session reads it again before each script
and refuses the script, unsplit and unsent, with the same error; a
nontransactional script sends its statements one at a time, so the session
also reads it before each later statement and stops there, leaving the attempt
uncertain), psql
backslash commands and `COPY` from stdin or to stdout,
advisory lock functions, `_rupa_`-prefixed names, `U&"…"` identifiers, whose
escapes could spell any of those names (`ScriptRule::UnicodeIdentifier`; `U&'…'`
strings are data and allowed), and `BEGIN ATOMIC` bodies (use a
dollar-quoted body instead). Typed raw queries are checked by the same grammar.
Dollar-quoted bodies are opaque to it; the session's lock and transaction checks
below catch what they do to the runner. A body's `SET LOCAL search_path` lasts
until the attempt commits, so the runner's own SQL names every catalog relation,
function and type through `pg_catalog` and the journal through its schema: a
body's `pg_locks` view or `pg_backend_pid()` function cannot shadow those
checks.

The MySQL grammar assumes `NO_BACKSLASH_ESCAPES` without `ANSI_QUOTES`: for
the run, the migration session adds the first to its `sql_mode` and removes the
second (and the composite `ANSI`), restoring the original at release. So a
backslash in a string is literal and `"…"` is always a string, never an
identifier that could name a reserved table. It keeps `'…'` and `"…"` strings, backtick identifiers, `#`
and `-- ` line comments (`--` without following whitespace is two minus signs)
and `/* */` comments whole. It refuses before dispatch: executable comments
(`/*! … */`), transaction control including `XA` and `LOCK`/`UNLOCK TABLES`,
every `SET` and `USE`, the client's `DELIMITER`, `SOURCE` and `LOAD DATA LOCAL`,
named lock functions, `_rupa_`-prefixed names, and `BEGIN … END` compound
statements and flow-control bodies (`IF … END IF`, `WHILE`, `LOOP`, `REPEAT`,
`CASE` statements), whose boundaries it cannot know without `DELIMITER` (use
single-statement routines). A single-statement trigger or routine body, with
`;` inside its strings, applies as written.
Statement text built at run time is opaque to the grammar, so `PREPARE`
(anywhere unquoted, including a routine body, and `DROP PREPARE`), `EXECUTE`
and `DEALLOCATE PREPARE` are refused (`ScriptRule::PreparedStatement`). So is
`sql_mode` after a `SET` anywhere in a statement, such as a routine body's
`SET SESSION sql_mode = ''` (`ScriptRule::SessionState`): turning backslash
escapes back on would make the server read strings differently from the
grammar. A column named `sql_mode` cannot be assigned with `UPDATE … SET`
either. The session's own `sql_mode` is set once at acquire and restored at
release, so a pooled connection goes back with the mode it came with. A
routine that already exists can still run text as SQL, such as
`sys.execute_prepared_stmt`; the grammar cannot see that text, so the
named-lock check before completion is what refuses a body that releases the
runner's lock this way.

The three grammars' lexers live in `rupa_sql::script`, shared with the MySQL
drivers' `script` methods; `rupa-migrate` adds the statement rules above. Those
methods split a script whole before sending any of it and, unlike migrations,
honour `DELIMITER` lines for routine bodies. Not knowing the session's
`sql_mode`, they refuse a string whose end depends on `NO_BACKSLASH_ESCAPES`
(an odd run of backslashes right before a quote; double the quote instead).

Without `rupa-build`, a hand-written Rust module exports a type implementing
`MigrationInfo` and either a mode's `Migration<S>` or `PlannedMigration`. Like
the ones `rupa-build` generates, a scripted migration may declare no
`Metadata.inputs`, so its metadata identifies it, and a planned one declares
none, wrapped as `Planned<T>` in the catalog. Inputs a scripted migration does
declare, with stable logical paths, are hashed: editing them changes its
checksum. `MigrationInfo::source` names the file reports show; it defaults to
the first declared input. A reversible scripted one also
overrides `MigrationInfo::reversal`; a planned one overrides
`PlannedMigration::down`. Input declarations
are then an author responsibility, not transitive Rust dependency analysis. The
shared migration conformance fixtures (`rupa-conformance`) keep such an explicit
catalog.

`query.execute(context)` runs ordinary typed Rupa queries on the runner's
transaction (`.await` it in async bodies), failing with `Error::Database`.
`execute` is the prelude trait `Execute`, so a body imports
`rupa::prelude::*` or `rupa::Execute as _`. `Context` implements it for
buffered queries only: it is no `Engine` and doesn't stream. `Context::script` runs SQL on
the same transaction, and `Context::schema` a rendered schema operation, whose SQL passes the same
script grammar as a user script (planned schema operations are checked before
the target is acquired). Neither exposes transaction control, connection extraction
or pool access. SQLite authorization denies transaction/savepoint control,
ATTACH/DETACH, PRAGMAs and framework metadata access, with one policy for every
SQLite driver: rusqlite installs it through its authorizer hook, sqlx (which has
none) through the raw connection handle. The SQLite grammar also refuses
`_rupa_`-prefixed words and quoted identifiers before dispatch
(`ScriptRule::ReservedName`), because the authorizer never sees the new name of
`ALTER TABLE … RENAME TO`. A string is refused too where it can only name
something that is made, renamed or dropped, as in `RENAME TO '_rupa_x'`. The
authorizer also sees only a trigger's name and table and a view's name when they
are created, and both run later on connections without it. So before an attempt commits, the SQLite session lexes
the stored definition of every trigger and view in `main`; one naming a
`_rupa_` object as a word, quoted identifier or string literal (SQLite reads
`UPDATE '_rupa_migrations' …` as a table name) fails the attempt with
`Error::ReservedReference`, exit code 7, and rolls it back. PostgreSQL and MySQL use the grammar
above. This is an ownership API,
not a sandbox against trusted Rust independently doing IO or opening connections.

Checksums use `rupa-artifact-v1/sha256`: length-prefixed UTF-8 fields include the
stream, scheme, kind, version, sync mode, policy, execution style, the ordered
plan (SQL and canonical schema operation records), sorted named input files
(none for a Rust migration `rupa-build` generates, so a scripted one is
identified by these fields alone)
and, last and only for a reversible artifact, its down body: the ordered down
plan, or a marker for an imperative one. An irreversible artifact keeps the
checksum it had before down bodies existed. One leading UTF-8 BOM is removed and CRLF is
normalized to LF; all other bytes, including comments, remain significant. Lone
CR and noncanonical logical paths are rejected. Descriptions are diagnostic;
changing them alone does not change a checksum. Input names remain significant.
Facade features and the checkout's absolute path do not enter the digest.

A checksum covers only what runs on the target dialect. An artifact that
encodes nothing dialect-specific has one checksum on every engine. A plan that
reaches a DSL call encodes the call's lowering for the session's dialect, so it
has one checksum per dialect, and so does a snapshot covering it (its manifest
records each covered checksum on that dialect). The engine records, compares
and recovers with its own dialect's checksum, and `validate --engine <engine>`
checks that engine's lowering. `Catalog::new` lowers nothing: a lowering that
fails or panics on a dialect you never target cannot break the catalog, and
the checksum on each dialect is computed when first needed. The wording of a
missing lowering's error is never hashed. A lowering that panics on the
session's dialect is a bug in it, not a crash of the command: every session
command computes its dialect's checksums before it touches the target and
fails with `ValidationError::Lowering`, naming the artifact and the dialect
(`validate --engine` reports it offline). The outcome is kept, so the lowering
runs once per dialect. A binary built with `panic = "abort"` aborts instead.

An explicit catalog references individual files with `include_str!`, so Rust
tracks edits and removals, but additions require a new catalog entry; directory
discovery with `rupa-build` avoids that. Dialect variants of one migration and
crate-dependency closure records remain later authoring work.

## History and failure

Every engine keeps one reserved table, the journal `_rupa_migrations`. On
PostgreSQL it lives in the connection's current schema, on MySQL as an InnoDB
table in the selected database (the owned namespace), and on SQLite in `main`.
Its definition per engine, with every row kind and status explained, is in
[`crates/rupa-migrate/sql/`](../crates/rupa-migrate/sql/): `postgres.sql`,
`mysql.sql` and `sqlite.sql`. These files are what the runner executes on a
fresh target, so they always describe the real table.

One `init` row records the stream, version scheme and checksum format. Each
attempt is an `up` row, a `snapshot` row, or a `down` row naming the
installation it `undoes`, journaled `running` before its body starts and
finished as `applied`, `failed`, `rolled_back`, `recovered` or `abandoned`.
Installed history is the applied and recovered `up` rows that no applied or
recovered `down` row undoes; an installation rank is the row's id, so ranks
increase in installation order but are not consecutive. A completed snapshot,
or an `adopt` event, has one `covered` row per incremental it covers, naming
it in `covered_by`. A committed part of a migration has a `covered` row too,
with the status `part` and the attempt that committed it in `covered_by`. The
journal's columns, the header and the stream, scheme and checksum format must
match before managed execution. Incompatible same-named objects are never
replaced.

On SQLite the driver atomically claims the target under `BEGIN IMMEDIATE`, then retains a
durable owner token between separately committed migration transactions. Another
cooperative runner cannot take over between commits or during first bootstrap.
The writer-lock timeout is configurable using
`with_migration_lock_timeout` on the rusqlite or sqlx executor; a timeout
(`SQLITE_BUSY` or `SQLITE_LOCKED`) reports `Error::Busy`, and an existing
owner fails immediately.

On PostgreSQL (`postgres`, `tokio-postgres` and sqlx), `apply` takes a session advisory lock before creating or
reading history (standalone `Session::history()` inspection reads without it),
holds it across the separately committed migration
transactions and checks it before every write phase. The key is derived from
the canonical target (`rupa_migrate::Target`: engine, `current_database()`,
`current_schema()`), never from the driver, credentials or URL, so every runner
of one schema contends for the same lock and different schemas are independent
targets. `with_migration_lock_timeout` bounds the wait (zero tries
once; longer than PostgreSQL's `lock_timeout` maximum is clamped); a timeout
reports `Error::Busy` with no user work done. A connection that
loses the lock, or whose artifact transaction was committed or replaced, is
poisoned instead of recording completion. Closing the connection releases the
lock, so a dropped or crashed runner leaves only its running attempt behind
(see [Interruption](#interruption)). A connection already inside an application
transaction is rejected.

On MySQL (the `mysql` and sqlx drivers), `apply` takes a named session
lock, `GET_LOCK('rupa:…')` with the first 56 hex digits of the canonical target
digest (engine, `DATABASE()` as database and namespace), and keeps it across the
per-artifact commits, checking `IS_USED_LOCK` before every write phase.
`with_migration_lock_timeout` bounds the wait in whole seconds,
rounded up; zero tries once. A connection without a selected database, with
`autocommit` off or inside an open transaction (even an untouched read-only
snapshot) is rejected: MySQL's implicit DDL commits would otherwise commit the
caller's work. Creating the journal commits on its own, before its `init` row
is written, so an interrupted first run can leave a journal without a header,
which later runs refuse as invalid rather than complete.

### Session timeouts

`with_migration_lock_timeout` bounds only the wait for another runner. Two
more builders bound what the run itself waits for once it holds the target:
the bootstrap, journal writes and every body, transactional or not. Both are
unset by default, which keeps the connection's own settings.

| Builder | PostgreSQL | MySQL | SQLite |
|---|---|---|---|
| `with_migration_lock_wait_timeout` | `lock_timeout` | `lock_wait_timeout` and `innodb_lock_wait_timeout`, whole seconds rounded up | `busy_timeout` for each attempt's writer lock |
| `with_migration_statement_timeout` | `statement_timeout` | none: the builder does not exist | none: the builder does not exist |

Only PostgreSQL has a limit on every statement. MySQL's `max_execution_time`
bounds read-only `SELECT`s, not the DDL and writes a migration runs, so a
MySQL executor has no statement timeout rather than one that would leave a
long `ALTER TABLE` unbounded; its lock wait covers the waits that stall an
application.

The run sets them on its session right after taking the lock, and restores
the connection's own values when it releases the lock, including after a
failure. A connection whose values could not be restored is poisoned, so a
pool discards it instead of handing the limits to application code. On
PostgreSQL they are session settings rather than `SET LOCAL` in each
artifact transaction, so one pair of statements covers journal writes and
nontransactional bodies too.

A body that runs into a limit fails with the driver's error, whose `kind()`
is `Timeout(Lock)` or `Timeout(Statement)`, and its attempt fails like any
other body failure: a transactional attempt is journaled `failed`; a
nontransactional one that had sent a statement stays unresolved, and
`apply` reports `Error::Uncertain` (see
[Uncertain attempts](migrations-runbooks.md#uncertain-attempts-exit-5)). On
SQLite a writer lock that stays busy reports `Error::Busy`.

Before dispatching a body, its attempt is durable. A transactional body's
schema/data effects and its attempt's completion commit together.
If a transactional body fails,
acknowledged rollback records a failed attempt and releases the claim. Earlier completed
migrations remain installed. Errors preserve the failed version, typed body or
driver cause, the versions this invocation already committed (`applied()`), and
additional cleanup failures. Misusing a migration connection outside a
runner-owned transaction or body fails with a typed `StateError`
(`SqliteError::Migration`, `PgError::Migration`, `MySqlError::Migration`).

### Nontransactional migrations

Some statements refuse to run inside a transaction, such as PostgreSQL's
`CREATE INDEX CONCURRENTLY`. A migration declaring `Policy::NonTransactional`
runs its whole body without an artifact transaction:

```sql
-- Index titles without blocking writes.
-- rupa:
--   policy: nontransactional
CREATE INDEX CONCURRENTLY notes_title ON notes (title);
```

Its attempt is journaled before the body starts. Each statement of a script is
then sent on its own, because several statements in one PostgreSQL request share
an implicit transaction (and MySQL commits each DDL statement anyway). The script is split by the same grammar that validated
it as a whole before the first statement ran (`rupa_migrate::split_script`). After
the body returns, its attempt is recorded `applied`, still under the session lock. Transactional and
nontransactional migrations can be mixed in one catalog and run in version order.
Keep each nontransactional migration small: one artifact cannot mix policies.

Effects are not atomic. A body refused before it sent any statement, such as a
script the grammar rejects, records an ordinary failed attempt that a corrected
catalog may replace. Once a statement was sent, statements that already ran stay
committed. The attempt is therefore **not** recorded as failed, which would
permit a replay. It stays unresolved, and the run's `RunError::Migration` lists
`Error::Uncertain(attempt)` among its cleanup errors. The lock is released
normally, and every later apply fails with `Error::Uncertain` until an
operator [recovers](#recovery) the attempt. An interrupted body or a lost completion write leaves
the same state. Write nontransactional statements so an operator can inspect
what ran (e.g. `CREATE INDEX CONCURRENTLY IF NOT EXISTS`, then checking for an
invalid index).

### Interruption

A runner that dies mid-run (a crash, a killed process, a dropped future or a
lost connection) leaves its attempt `running`. There is no timeout takeover.

- **Transactional attempts reconcile themselves.** An attempt's completion
  commits with its body, so a `running` transactional attempt never committed
  once its session has ended. The next `apply` finds it under exclusion, records
  it `rolled_back`, and stops without running anything, failing with
  `Error::Reconciled(attempts)`. Apply again to run the artifact under a new
  attempt.
- **A migration with `commit()` continues at once.** The journal tells which of
  its [parts](#transactions-inside-a-migration) committed, also when the
  connection was lost during a commit, so the next `apply` records the attempt
  `rolled_back` and goes on with the first part that didn't.
- **Nontransactional attempts need an operator.** Their statements may have
  run, so the next `apply` fails with `Error::Uncertain(attempt)` until the
  attempt is recovered.
- **SQLite keeps the dead runner's claim.** SQLite has no session locks, so the
  durable owner claim outlives its runner, and every later run fails with
  `Error::Busy`. Once you have established that the old runner is stopped,
  release the claim (below). Its transactional attempt then reconciles on the
  next `apply`.

### Recovery

Recovery records an operator's assertion about an interrupted run. It requires
a reason, accepts optional evidence, takes the same exclusion as `apply`, and
executes no migration body. The catalog checks the assertion:

Each assertion is one invocation on its own dedicated connection, which
`recover` closes, like `apply`. [`status`](#inspecting-a-target) lists the
attempt ids. Pick the one that matches what you verified:

```rust,ignore
use rupa::migrate::{Recovery, RecoveryAction, sync::Recover};

// The effects of uncertain attempt 7 are complete: record its artifact as
// installed with `Provenance::Recovered`.
let completed = Recovery::new(RecoveryAction::Completed(7), "index exists and is valid")
    .with_evidence("INC-1234");
catalog.recover(connect()?, &completed)?;
```

```rust,ignore
// Its effects were undone by hand: the next apply runs it again.
// For an uncertain undo (`Direction::Down`), `Completed` makes the
// installation inactive and `Restored` keeps it installed.
let restored = Recovery::new(RecoveryAction::Restored(7), "dropped the partial index");
catalog.recover(connect()?, &restored)?;
```

```rust,ignore
// SQLite: the runner holding the claim has stopped.
let release = Recovery::new(RecoveryAction::ReleaseClaim, "pod terminated");
catalog.recover(connect()?, &release)?;
```

An attempt that left a migration
[unfinished](#transactions-inside-a-migration) is settled the same way, also
once it is `failed` or `rolled_back`: `Status::unfinished` names it.

The reason and evidence are stored on the attempt's journal row; a released
claim appends a `claim_released` row. Completing an uncertain snapshot attempt
also records its coverage, as its own completion would have. `Completed` requires the catalog's
artifact to have the checksum the attempt ran. `Restored` does not, so a
corrected artifact may replace it. Recovery refuses with a typed
`RecoveryError` when there is no reason, the attempt is unknown or already
resolved, the catalog lacks or changed the artifact, or there is no claim to
release. It fails with `Error::Busy` while another runner owns the target. An
incorrect assertion is the operator's responsibility: check the database
effects, and that the old runner is stopped, before asserting anything. Never
edit the journal by hand.

Transactional work on MySQL and nontransactional work on SQLite are refused:
neither engine can honour them. Dynamic (registry) sessions are not yet
implemented and are tracked in upwell-rs/rupa#135. The accepted design is in
[the migration contract](design/migrations-contract.md).
