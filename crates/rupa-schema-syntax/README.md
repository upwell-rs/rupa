# rupa-schema-syntax

## Role

Parses what `rupa::schema_change!` takes: one migration, as the steps of its
plan and the attributes its generated entities get.

## Usage

Applications don't depend on this crate. They write `rupa::schema_change!` in
a migration file, and `rupa-build` finds it there.

## Internal role

A macro crate can't export code, and the macro and the build script must read
one migration alike, so both use this parser:

- `rupa-macros` turns each `Step` into the call of `Plan` it stands for, with
  the author's tokens for every Rust type.
- `rupa-build` makes the same calls itself when it generates entities from the
  migrations of its own crate, and looks here for whether a file holds a
  `schema_change!` and can be reverted.

Every step is one operation of the plan. `alter_table` blocks and `transaction`
blocks are taken apart here, so neither user decides where a commit goes. A
type is known by its last path segment; the macro checks that it is what the
name says.

It also reads what `schema_change!` shares with the derives and `table!`:
`#[id]`, the common options of `#[column(..)]`, `#[enum_value(..)]` with its
casings, and `#[composite(..)]`.

It depends on `syn` and `proc-macro2` only. Every error is a `syn::Error` at
the tokens it is about.

## Feature flags

None.
