A typed table snapshot with no row type: a unit marker implementing
`Relation`, and one typed column handle constant per field, built exactly
as `#[derive(Entity)]` builds them.

```ignore
rupa::table!(Accounts = "accounts" {
    #[id] id: i64,
    nick: Option<VarChar<64>>,
    #[column(json)] prefs: Prefs,
});

update::<Accounts>().set(Accounts::NICK, &None).filter(Accounts::ID.gt(10))
```

The grammar is `[#[doc]]* [vis] Marker = ["schema" .] "table" [as Row] { field, .. }`,
where a field is `[attribute]* name: Type` and the attributes are the
derive's `#[id]`, `#[id(generated)]` and `#[column(name, scalar, json,
generated, references)]`, parsed by the same code. More than one `#[id]`
declares a composite key. `relation = ..` is refused without `as Row`.
Handle constants are the upper-cased field names (`Accounts::NICK`). A
`#[rupa(crate = path)]` before the marker names the crate root generated
code uses, as on the derives.

The marker has the `insert`, `update_columns` and `delete` capabilities:
`update::<Accounts>()` and `delete::<Accounts>()` write through `set`
calls and filters, and `#[derive(Insertable)]` input structs can target
it. It has no row to read, so selects, `get`,
`update(..).values(..)` and `delete(..).one(..)` need an `Entity`. A
`references` target must have exactly one id of the field's SQL type.

With `as Row` the macro instead emits a struct `Row` with the fields (at
the table's visibility), the `Entity` derive with every capability,
so the row is its own whole-row insert and update shape, and
`type Marker = Row;`: one type, with selects,
`get` and keyed writes. Use it to read rows in a data-shifting migration;
plain snapshots stay a zero-sized marker. It needs at least one `#[id]`;
several make a composite key, as on the derive. `references` accepts a
target of any form, a derived entity, a plain marker or a row.
