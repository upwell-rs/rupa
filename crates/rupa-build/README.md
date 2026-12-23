# rupa-build

## Role

Build-script helpers that turn RUPA project layouts into generated code. The
first helper discovers a migration directory and generates its static catalog.

## Usage

Add `rupa-build` as a build dependency of the crate that owns the migrations,
typically a `db` crate with a `db/migrations/` directory:

```rust,ignore
// db/build.rs
fn main() -> Result<(), rupa_build::Error> {
    rupa_build::Migrations::new("primary").compile()
}

// db/src/lib.rs
pub mod migrations {
    rupa::migrate::include_migrations!("primary");
}

// app/src/main.rs: any crate can apply the engine-independent catalog
db::migrations::catalog()?.apply(SqliteExecutor::open("app.db")?)?;
```

`.dir("…")` points at another directory, relative to the build script's
package, and `.scheme(VersionScheme::UtcTimestamp)` switches the version
grammar. The migrations can equally live in a dedicated `db-migrations` crate;
the generated catalog never assumes where it is applied.

Entries are `<version>_<snake_name>.sql`, `<version>_<snake_name>.rs` (a unit
struct named `<SnakeName>` implementing `Migration<S>` or `PlannedMigration`, or one
`rupa::schema_change!` of that name), or
a `<version>_<snake_name>/` directory whose `mod.rs` is the root and whose other
files are private helpers. A `<version>_<snake_name>.down.sql` file, or a
`<version>_<snake_name>.sql` file in `down/`, is the down script of the SQL
migration with the same version and name; both files are its checksummed
inputs. A down file without that SQL migration, beside a Rust migration, with
frontmatter, or given twice fails the build. A `.snapshot.sql` or
`.snapshot.rs` file, or any entry in `snapshots/`, is a snapshot, generated
with `MigrationKind::Snapshot` in its own `s<version>_<name>` module; a
snapshot with a down file, or two snapshots of one version, fail the build. A scripted Rust migration whose
`Migration` impl defines `down` is generated as reversible. Leading `--` or `//!` lines are the description and
are excluded from the checksum. From the first line starting with `rupa:`, the
header is YAML frontmatter instead (`-- rupa:` then `--   policy: nontransactional`,
or the flow form `-- rupa: { policy: nontransactional }`); `policy` is part of
the checksum, `schema` (see below) is not. Unknown keys or values, malformed YAML, and frontmatter in a
scripted directory migration's `.rs` helpers fail the build; a planned directory
migration's helpers and non-Rust helpers are never header-parsed. Anything else fails the build; dotfiles are ignored.

## Schema generation

With the `schema` feature the Rust types of the tables are generated too, for
`rupa::include_schema!(stream)`:

| Source | Call | Reads |
|---|---|---|
| The crate's own directory | `Migrations::new(stream).schema(options).compile()` | SQL migrations and `schema_change!` |
| A catalog of another crate | `Migrations::from_catalog(&catalog).schema(options).compile()` | SQL and planned migrations |
| A database the build script migrated | `Migrations::from_database(stream, schema).compile()` | every migration |

The first two need no database, and `options` names the engine. A migration
that can't be read fails the build: a scripted one, and, from the crate's own
directory, a planned one not written with `schema_change!` (`SchemaOptions::planned(Planned::Ignore)` leaves it
out with a warning). `rupa: { schema: none }` in the header of a migration that
changes no table or type skips it. Folding starts from the newest snapshot the
source can read.

The doc comments and attributes `schema_change!` gives tables, columns and types
are written on the generated ones, after those `SchemaOptions` gives every table
and before those it gives the one; they follow a rename and go with a drop. For a
migrated database, `attributes_from(&catalog)` adds them. A table without an
entity (a `table!` marker) takes documentation only.

An enum a plan creates is one Rust enum on every engine, shared by the columns
the plans give it. A database keeps that only on PostgreSQL;
`.attributes_from(&catalog)` gives it to the others.

The [schema generation guide](../../docs/schema-generation.md) has the set-up,
the types, the options and the known limits.

## Internal role

Frontmatter deserializes with `serde-saphyr` into one
`#[serde(default, deny_unknown_fields)]` struct (`frontmatter::Frontmatter`). A
new setting is one field there; valid values come from its type's
`Deserialize` impl (e.g. `rupa_migrate::Policy`), so parse errors list them
without a separate keyword table.

Discovery reuses `rupa-migrate`'s version grammar, so names are validated at
build time with the same rules the runtime applies. Output goes to
`OUT_DIR/rupa-migrations/<stream>.rs`; the build reruns when anything in the
directory changes, so added or removed files never leave a stale catalog, and
rustc recompiles a migration when a module or included file of it changes.

Rust migration roots are parsed with `syn`, and no Rust migration declares
inputs: its code is never checksummed. Each names its root file through
`MigrationInfo::source` for reports. One whose type implements
`PlannedMigration` is wrapped in `Planned<..>`: its plan is its checksummed
identity, so it may use shared entities. A scripted one (`Migration<S>`) is
identified by its metadata alone (version, kind, policy, and whether it defines
`down`), so editing an applied one's code, helpers or data files keeps its
checksum. Implementing both traits fails the build. Scripted migrations must
still stay inside their own files: no
`crate::` paths (attribute and macro arguments included, at any depth), no
`super::` above the migration root, no `#[path]` (also through `cfg_attr`), no
renamed include macros, no out-of-line modules or `include*!` (nested in macros
and attributes too) in
single-file migrations, no includes that leave a directory migration, and no
symbolic links. These rules guard against drift, not the checksum: a later
change to shared application code would silently change what a migration does
on fresh databases. Migrations declare the row shapes they need locally instead.
Files inside a directory migration, binary files included, are never read by
the build; the code that includes them compiles them. Hidden files and
directories may not be included: discovery skips them, so it can't refuse a
symbolic link among them.

## Feature flags

`schema`: the schema generation above. It turns on `rupa-migrate/schema`.
