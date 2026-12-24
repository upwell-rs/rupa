# Schema generation

`rupa-build` can write your entities for you. A build script reads your
migrations, or a database they were applied to, and generates one
`#[derive(Entity)]` struct per table. A column you remove or rename then stops
compiling wherever your code uses it.

- [Quick start](#quick-start)
- [Pick a source](#pick-a-source)
- [What is generated](#what-is-generated)
- [Column types](#column-types)
- [Comments and attributes](#comments-and-attributes)
- [Enums, composites, arrays and sets](#enums-composites-arrays-and-sets)
- [`schema_change!`](#schema_change)
- [Type steps and transactions](#type-steps-and-transactions)
- [Skipping a migration](#skipping-a-migration)
- [Options](#options)
- [Errors](#errors)
- [Known limits](#known-limits)

A complete example that compiles and has a test is
[`examples/migrations/schema`](../examples/migrations/schema).

## Quick start

This set-up needs no database. Add `rupa`, and `rupa-build` as a build
dependency:

| Dependency | Section | Features |
|---|---|---|
| `rupa` | `[dependencies]` | `migrations`, `sync`, and your driver, such as `sqlite` |
| `rupa-build` | `[build-dependencies]` | `schema` |

Write a migration:

```sql
-- Create the notes table.

-- One row per note.
CREATE TABLE notes (
    id INTEGER PRIMARY KEY,
    title TEXT NOT NULL -- as typed
);
```

Save it as `migrations/0001_create_notes.sql`. Generate from the build script:

```rust,ignore
// build.rs
use rupa_build::{Engine, Migrations, SchemaOptions};

fn main() -> Result<(), rupa_build::Error> {
    Migrations::new("primary")
        .schema(SchemaOptions::new(Engine::Sqlite))
        .compile()
}
```

Include the result:

```rust,ignore
// src/lib.rs
pub mod migrations {
    rupa::migrate::include_migrations!("primary");
}

pub mod schema {
    rupa::include_schema!("primary");
}
```

`schema::Notes` is now an entity with the fields `id: i64` and `title: String`.
The `Engine` is the database your SQL is written for: `Postgres`, `MySql` or
`Sqlite`. The stream name, here `primary`, connects the build script to the two
`include_*!` calls.

## Pick a source

| | `Migrations::new(stream)` | `Migrations::from_catalog(&catalog)` | `Migrations::from_database(stream, schema)` |
|---|---|---|---|
| Reads | the crate's migration files | the catalog of another crate | a database you migrated |
| Needs a database | no | no | yes |
| Where the migrations live | this crate | another crate | another crate |
| SQL migrations | yes | yes | yes |
| `schema_change!` | yes | yes | yes |
| Planned migrations written by hand | no | yes | yes |
| Scripted migrations | no | no | yes |
| Column types | what the SQL or plan says | what the SQL or plan says | what the database reports |
| `--` comments of SQL | become rustdoc | become rustdoc | are not read |

- Start with `Migrations::new`. It needs nothing but the files.
- Use `from_catalog` when you have planned migrations written by hand. Only
  another crate can run their code.
- Use `from_database` when you have scripted migrations, raw SQL that rupa
  can't read, or anything else only the database understands.

A "no" in the table is a build error that names the migration. Two settings
change that:

- A migration with [`schema: none`](#skipping-a-migration) is left out in the
  first two sources.
- `SchemaOptions::planned(Planned::Ignore)` leaves planned migrations of the
  crate out, with a `cargo::warning`.

### From the files of the same crate

The build script above is all of it. `.dir(..)` and `.scheme(..)` work as they
do without a schema. Reading starts at the newest snapshot that can be read;
older migrations are not read.

### From the catalog of another crate

The migrations live in a crate, here `db`, that the generating crate has as a
build dependency. `from_catalog` writes no catalog, only types:

```rust,ignore
// build.rs
rupa_build::Migrations::from_catalog(&db::migrations::catalog()?)
    .schema(rupa_build::SchemaOptions::new(rupa_build::Engine::Postgres))
    .compile()?;
```

The stream is the catalog's. `schema` is required here, since nothing else says
the engine.

### From a migrated database

The build script sets up a database, applies the migrations and reads the
result. rupa starts no database itself: use in-memory SQLite, or a container
your build script starts. This is the build script of the
[example](../examples/migrations/schema):

```rust,ignore
use rupa::drivers::sqlite::SqliteExecutor;
use rupa::migrate::sync::Session as _;
use rupa_build::{ColumnOptions, Engine, Migrations, SchemaOptions, TableOptions};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let catalog = db::migrations::catalog()?;
    let mut database = SqliteExecutor::open_in_memory()?;

    database.apply(&catalog)?;

    let schema = rupa_migrate::sync::read_schema(&mut database)?;
    let options = SchemaOptions::new(Engine::Sqlite)
        .table(
            "notes",
            TableOptions::new()
                .name("Note")
                .column("pinned", ColumnOptions::new().ty("bool")),
        )
        .table("tags", TableOptions::new().name("Tag"));

    Migrations::from_database("primary", schema)
        .schema(options)
        .attributes_from(&catalog)
        .compile()?;

    Ok(())
}
```

SQLite stores a `bool` as `INTEGER`, so the option for `notes.pinned` gives the
column its type back. The build dependencies are these:

| Build dependency | Features | Why |
|---|---|---|
| your migrations crate | | its catalog |
| `rupa` | `migrations`, `sync` or `async`, a driver | to apply the catalog |
| `rupa-migrate` | `schema` | `read_schema`; `rupa` has no feature for it |
| `rupa-build` | `schema` | to generate |

- `rupa-migrate` must have the same version as `rupa`.
- `read_schema` is in `sync` and in `asynchronous`. It reads the schema of the
  connection: the current schema on PostgreSQL, the selected database on MySQL,
  `main` on SQLite. Don't change the database while it reads.
- rupa's own `_rupa_` tables, system tables and tables of PostgreSQL extensions
  are left out.
- `schema(..)` is optional here. Options for another engine than the database's
  fail the build.
- `attributes_from(&catalog)` adds what a database doesn't keep: the
  [documentation and attributes](#comments-and-attributes) of `schema_change!`,
  and the [enums](#enums-composites-arrays-and-sets) that plans declare. Call it
  once per catalog if several migrated the database.

## What is generated

| In the database | In Rust |
|---|---|
| a table with a primary key of one to four columns | a struct deriving `Debug`, `Clone` and `Entity` |
| a table without such a key | a [`table!`](migrations.md#typed-tables-without-entities) marker: rows can be written, not read as a struct |
| an identity that is the only id | `#[id(generated)]` |
| another id column | `#[id]` |
| a column with a default, or computed | `#[column(generated)]` |
| a nullable column | `Option<T>` |
| a foreign key to another entity's whole primary key | `references` or `foreign_key(..)` |
| any other foreign key, and indexes | listed in the rustdoc |

- **Names.** A table's struct is its name in PascalCase, never made singular:
  `notes` is `Notes`. Fields are in snake case. A Rust keyword becomes a raw
  identifier, or gets a trailing `_` where Rust has no raw form (`self_`). Two
  tables or columns with one Rust name fail the build; rename one with
  `TableOptions::name` or `ColumnOptions::name`.
- **Capabilities.** Entities get `get`, `insert`, `update`, `update_columns` and
  `delete`. `update` is left out where no column can be updated. Choose others
  with `SchemaOptions::capabilities` or `TableOptions::capabilities`.
- **Only entities.** No insert or update shapes are generated. Write the ones
  you need.

### Generated columns

A column with a database default is marked `#[column(generated)]`. **A whole-row
`insert` or `update` never sends it.** The entity still has the field, and
whatever you put in it is ignored: the database uses its default.

To write such a column, use `set`, or an update struct of your own, or turn the
mark off:

```rust,ignore
ColumnOptions::new().generated(false)
```

## Column types

These are the database types with a Rust type:

| Rust type | PostgreSQL | MySQL | SQLite |
|---|---|---|---|
| `bool` | `boolean` | `BOOLEAN`, `TINYINT(1)` | `BOOLEAN` |
| `i16` | `smallint`, `smallserial` | `SMALLINT` | |
| `i32` | `integer`, `serial` | `INT` | |
| `i64` | `bigint`, `bigserial` | `BIGINT` | `INTEGER`, `INT`, `BIGINT` |
| `f32` | `real` | `FLOAT` | |
| `f64` | `double precision` | `DOUBLE` | `REAL`, `DOUBLE` |
| `Decimal<P, S>` | `numeric(p, s)`, `p` at most 28 | `DECIMAL(p, s)`, `p` at most 28 | |
| `String` | `text`, `varchar` | `TINYTEXT`, `TEXT`, `MEDIUMTEXT`, `LONGTEXT` | `TEXT` |
| `VarChar<N>` | `varchar(n)` | `VARCHAR(n)`, `CHAR(n)` | `VARCHAR(n)` |
| `Bytes` | `bytea` | `BLOB` kinds, `VARBINARY(n)` | `BLOB` |
| `Uuid` | `uuid` | | |
| `NaiveDate` | `date` | `DATE` | `DATE` |
| `NaiveTime` | `time` | `TIME` | `TIME` |
| `NaiveDateTime` | `timestamp` | `DATETIME` | `DATETIME`, `TIMESTAMP` |
| `DateTime<Utc>` | `timestamptz` | `TIMESTAMP` | |
| `Json<serde_json::Value>` | `jsonb` | `JSON` | `JSON` |

A column of a plan has the type the plan declares. The table is for SQL and for
what a database reports.

Generated code reaches `chrono`, `uuid`, `bytes` and `serde_json` through
`rupa`, so you don't add them. `Decimal` needs rupa's `decimal` feature, and
date, time and UUID columns need its `chrono` and `uuid` features, which are on
by default.

### Types without a Rust type

Any other type, such as a range, `tsvector`, an unsigned integer or `citext`,
fails the build. The error names `table.column` and the type as the database
spells it. rupa never falls back to `String`. You have three choices:

```rust,ignore
SchemaOptions::new(Engine::Postgres)
    .database_type("citext", "String")        // every column of that type
    .table("places", TableOptions::new()
        .column("area", ColumnOptions::new().ty("crate::Area"))  // one column
        .column("search", ColumnOptions::new().skip()))          // leave it out
```

The type you give must be one your driver reads and writes. A skipped column is
named in the entity's rustdoc. A primary key column can't be skipped. If a
skipped column is `NOT NULL` without a default, the entity has no `insert`.

## Comments and attributes

The rustdoc of a generated type or field holds, in this order:

1. the `///` comments of `schema_change!`, as you wrote them;
2. the `--` comments of the SQL, when generating from files or a catalog;
3. the stored comment: `COMMENT ON`, MySQL's `COMMENT`, or `#[comment = ".."]`;
4. the database type, and for a table its indexes.

SQL and database text is escaped, so it shows as written and can't run as a
doctest. SQLite stores no comments.

A `--` comment must be directly above a table or column, or after a column on
its line. The leading `--` lines of a file are its
[header](migrations.md#discovering-a-directory), not documentation: leave a
blank line between the header and the first comment, as in the
[quick start](#quick-start). The full rules are with
[what is read in SQL](migrations.md#what-the-checks-read-in-sql).

`schema_change!` can also put any other attribute on the generated struct or
field, such as `#[serde(skip)]`. Options add more with `derive` and `attribute`.
Write paths in full, as `serde::Serialize`, since they are resolved where the
code is generated.

## Enums, composites, arrays and sets

| Database | Rust |
|---|---|
| a PostgreSQL enum type | an enum deriving `EnumValue`, named like the type |
| an enum created by `create_type`, on any engine | one enum, shared by its columns |
| a MySQL `ENUM` column made by SQL | an enum of its own, named like table and column: `OrdersStatus` |
| a MySQL `SET` column, or a set in a plan | `EnumSet` of such an enum |
| a PostgreSQL composite type | a struct deriving `Composite`, with every field an `Option` |
| a PostgreSQL array | `Vec<T>` |
| a PostgreSQL domain | the Rust type of its base type; the rustdoc names the domain |

Variants are the labels in PascalCase, with the `rename_all` and `rename`
attributes that keep the labels. A label that gives no Rust name, or two that
give one name, fail the build until you name the variant.

- On MySQL and SQLite, a database doesn't keep which columns a plan made an
  enum. With `from_database`, add `attributes_from(&catalog)` to get it back.
  Without it a SQLite column is a `String`.
- A set needs rupa's `enumset` feature, and the `enumset` crate as a dependency
  of your own: its derive doesn't work through a re-export.
- A text column that no plan made an enum can get a `#[derive(EnumValue)]` enum
  you wrote, with `ColumnOptions::ty`. Nothing is guessed from a `CHECK`.

### Sharing an enum

Give one enum to several columns, or use one you already have:

```rust,ignore
let options = SchemaOptions::new(Engine::MySql)
    .enumeration("Status", EnumOptions::new()
        .of("orders.status")
        .of("invoices.status")
        .variant("in progress", "Doing"))
    .enumeration("crate::Priority", EnumOptions::new().existing().of("tasks.priority"));
```

`of` names a PostgreSQL enum type, or on MySQL and SQLite a `table.column`.
Columns that share an enum must have the same labels, in the same order if one
is a `SET`. An `existing()` enum is checked at compile time against the
database's labels.

A composite type has its own options:

```rust,ignore
let options = SchemaOptions::new(Engine::Postgres).composite(
    "address",
    CompositeOptions::new()
        .name("PostalAddress")
        .field("zip code", "zip")
        .derive("serde::Serialize"),
);
```

### The bits of a set

PostgreSQL and SQLite store a set as one bit per label. Generating takes each
variant's bit from the migrations: the discriminant of the enum a plan names,
or else the order the labels were added in. If the migrations don't tell a bit,
or contradict each other, generating fails. Give the variants the discriminants
your rows already use.

**Rows that raw SQL copies are not followed.** If SQL copies the rows of a set,
the enum needs the same discriminants as before, and nothing will tell you if it
doesn't. A set of an enum without a type name gets no bits through
`attributes_from`. See [sets](migrations.md#sets).

## `schema_change!`

A migration written as steps, that rupa can read without running it. One macro
call is one migration file. This one creates a table:

```rust,ignore
//! Create the tags table.

use rupa::VarChar;

rupa::schema_change! {
    /// Creates `tags`.
    pub CreateTags;

    up {
        /// Labels attached to notes.
        create_table "tags" {
            #[id(generated)] id: i64,
            #[column(references = "notes"."id", on_delete = cascade)] note_id: i64,
            #[comment = "Shown in lists"] label: VarChar<64>,
        }
        create_unique_index "tags_note_label" on "tags" (note_id, label);
    }

    down { drop_table "tags"; }
}
```

The type must have the file's name in PascalCase: `0002_create_tags.rs` declares
`CreateTags`.

| Step | |
|---|---|
| `create_table "t" { .. }`, `drop_table "t"`, `rename_table "t" to "u"` | columns as the fields of `table!` |
| `alter_table "t" { add c: T; rename c to d; drop c; }` | |
| `create_index`, `create_unique_index`, `drop_index "i" on "t"` | |
| `add_unique "u" on "t" (c, d)` | a unique constraint; SQLite can't add one to a table |
| `create_type`, `alter_type`, `rename_type`, `drop_type` | enums and composites |
| `sql ".."` | anything else |
| `transaction { .. }` | [steps that commit together](migrations.md#transactions-inside-a-migration) |

Without a `down` block the migration can't be reverted. The
[rustdoc of `schema_change!`](../crates/rupa-macros/src/lib.rs) has the whole
syntax.

These are not offered. Write them as `sql` steps:

- a primary key or a foreign key on a column added to a table;
- dropping a unique constraint;
- an array of a `type ".."`;
- a `type ".."` field in a `create_type .. struct`.

**Defaults.** `#[column(default = "0")]` is SQL, written as it is.
`#[column(default = now)]` is the time of the insert in UTC, on a `NaiveDate`,
`NaiveTime`, `NaiveDateTime` or `DateTime<Utc>`. Use it instead of
`"CURRENT_TIMESTAMP"`, which
[doesn't compare with bound values](migrations.md#the-current-time-as-a-default)
on every database, and which SQLite refuses. A migration that is already applied
with it takes `#[column(default = verbatim("CURRENT_TIMESTAMP"))]`: the same SQL
and checksum, [never refused](migrations.md#the-raw-current-time-on-sqlite).

**Attributes.** `///`, `#[comment]`, `#[id]`, `#[column]` and `#[entity]` are
rupa's. Every other attribute on a table, a column or a type goes to the
generated item. `#[entity(..)]` sets the table's capabilities; `TableOptions`
wins over it. They change no SQL and are not in the checksum, so you may edit
them in an applied migration. They follow a table or column through renames. A
table that you rebuild keeps them if you create the new table, drop the old one
and rename the new one, but not if you rename the old one away first. A table
that becomes a `table!` marker, and a `down` block, take no attributes.

This migration of the [example](../examples/migrations/db) documents a column:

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

## Type steps and transactions

`create_type` takes a plain Rust enum or struct. The name can be a column type
in the rest of the migration. Later migrations name the database type, as
`type "tier"`, or `set "tier"` for a set of it:

```rust,ignore
create_type "tier" enum Tier {
    Free,
    Paid,
}
create_table "customers" {
    #[id(generated)] id: i64,
    tier: Tier,
    seen: set "tier",
}
```

Enums work on every engine. Composite types are PostgreSQL's alone. What each
step does on each engine is under [types](migrations.md#types).

A `transaction` block commits its steps on their own:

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

Read [transactions inside a migration](migrations.md#transactions-inside-a-migration)
first: it says what a failure leaves behind.

## Skipping a migration

A migration that changes no table or type, but that rupa can't read, can say so
in its [header](migrations.md#discovering-a-directory):

```sql
-- Refill the search table.
-- rupa: { schema: none }
```

A Rust migration writes the same after `//!`. `Migrations::new` and `from_catalog`
then skip it. It is not part of the checksum. A scripted Rust migration needs it
in these two sources. Don't put it on a migration that does change the schema:
the generated types would be wrong.

## Options

| Type | Sets |
|---|---|
| `SchemaOptions` | `capabilities`, `planned`, `derive`, `attribute`, `database_type`, `skip` (a table), `table`, `enumeration`, `composite` |
| `TableOptions` | `name`, `capabilities`, `derive`, `attribute`, `column` |
| `ColumnOptions` | `name`, `ty`, `generated`, `attribute`, `skip` |
| `EnumOptions` | `of`, `variant`, `existing`, `derive`, `attribute` |
| `CompositeOptions` | `name`, `field`, `derive`, `attribute` |

```rust,ignore
let options = SchemaOptions::new(Engine::Postgres)
    .capabilities(Capabilities::GET | Capabilities::INSERT)
    .derive("serde::Serialize")
    .attribute("#[serde(rename_all = \"camelCase\")]")
    .database_type("citext", "String")
    .skip("spatial_ref_sys")
    .table("notes", TableOptions::new()
        .name("Note")
        .column("prefs", ColumnOptions::new().ty("crate::Prefs"))
        .column("status", ColumnOptions::new().generated(false)));
```

Name a table `table`, or `schema.table` outside the connection's own schema. An
option that names a table or column the schema doesn't have fails the build.

## Errors

A build error is shown as `cargo::error`. Errors about a `schema_change!` name
`file:line:column`. With a misspelled table in `0003_add_pinned.rs`:

```rust,ignore
alter_table "note" {
    add pinned: Option<bool>;
}
```

the build fails with:

```text
error: my-app@0.1.0: /path/to/my-app/migrations/0003_add_pinned.rs:8:13, step 1: no earlier migration creates table `note`
```

The same mistake in `0003_add_pinned.sql`, as
`ALTER TABLE note ADD pinned BOOLEAN;` on its third line, names the file, the
line and the statement:

```text
error: my-app@0.1.0: /path/to/my-app/migrations/0003_add_pinned.sql, line 3 (`ALTER TABLE note ADD pinned BOOLEAN`): no earlier migration creates table `note`; add `rupa: { schema: none }` to the header of a migration that changes no table or type, or generate from a database with `Migrations::from_database`
```

## Known limits

**From a database**

- The migrations must be in another crate: a build script can't use the crate it
  builds.
- With a container, every build that runs the script needs Docker, in CI too.
- A database knows only its own types. SQLite stores a `bool` of a plan as
  `INTEGER`, so it comes out as `i64`, and a `Date` as `TEXT`, so it comes out
  as `String`. `VarChar<N>` and `i32` columns can come out wider too. Set the
  type with `ColumnOptions::ty`.
- `--` comments are not read.
- MySQL doesn't tell a unique constraint from a unique index.
- An index's sort order, method and `INCLUDE` columns are not listed.

**From files or a catalog**

- SQL that may change a table but can't be read, such as `DO`, `CALL` or
  `CREATE TABLE .. AS`, fails the build. So does a changed `search_path`. See
  [what is read](migrations.md#what-the-checks-read-in-sql).
- A stream of SQL migrations is written for one engine.
- A scripted migration needs `schema: none`, or `from_database`.

**In both**

- No types for views, and no calls for functions or procedures.
- PostgreSQL `json`, `char(n)` and `numeric` without a precision, MySQL unsigned
  integers and `BINARY(n)`, and decimals of more than 28 digits have no Rust
  type.
- [Rows copied by raw SQL](#the-bits-of-a-set) are not followed for the bits of
  a set.
