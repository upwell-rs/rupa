# rupa-example-schema

## Role

Example of schema generation: entities made from the `db` crate's migrations,
with no struct written by hand.

## Usage

`cargo test -p rupa-example-schema` migrates an in-memory SQLite database and
reads notes and tags through the generated `Note` and `Tag`.

## Internal role

`build.rs` applies the `primary` stream to an in-memory SQLite database, reads
its schema and generates from it. It uses a database because the stream has a
scripted migration, which can't be read from its file. `src/lib.rs` includes
the generated code. See [schema generation](../../../docs/schema-generation.md).

## Feature flags

None.
