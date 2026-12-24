An update shape. On a patch struct with `#[updatable(entity = E)]`:
`impl Updatable<E> for Self`. Patch fields are `Option<_>` (`None` =
unchanged); an `#[id]` field makes the patch target one row, without one
it applies to a filter. An entity is not derived: `#[entity(update)]`
makes it an update shape for itself (the whole row written back by id).

Fields may borrow, as for `Insertable`: `Option<&'a str>` sets a `String`
column, `Option<Option<&'a str>>` sets or clears an `Option<String>` one,
and an `#[id]` field may borrow its id too (`&'a str` for a `String`
id). Type and const parameters are accepted as for `Insertable`, a
patch field's `Option` inner type bounded to match.

`#[updatable(entity = User, from)]` converts from the entity as for
`Insertable`, every patch field `Some`: the whole row written back.

Updating through a shape needs no entity capability; setting columns
without one (`set`, `set_expr`) needs `#[entity(update_columns)]`.
