An insert shape. On a struct with `#[insertable(entity = E)]`:
`impl Insertable<E> for Self`, checking that each field exists on `E` with
the same type, and that every non-nullable, non-generated field of `E` is
present. An entity is not derived: `#[entity(insert)]` makes it an insert
shape for itself (the whole row, generated columns skipped).

A field may borrow what it writes, so the struct may take lifetimes:
`&'a T` or `Cow<'a, T>` for a `T` field, `&'a str` or `Cow<'a, str>` for
`String`, and `Option<&'a T>` (or `&'a str`) for a nullable one. A field
for bytes, `Vec<u8>` or `bytes::Bytes` in the entity, is either of them,
a reference to one, `&'a [u8]` or `Cow<'a, [u8]>`, or an `Option` of any
for a nullable one. Values are lent to the statement, not copied.

The struct may take type and const parameters too. A field whose type
mentions one is bounded to match the entity field of its name, in any
of the forms above: `struct NewUser<E> { email: E, .. }` is an insert
shape of `User` as `NewUser<String>`, `NewUser<&str>` or
`NewUser<Cow<str>>`, and `NewUser<i64>` fails to compile where it is
used, at the field. A repository method takes such a shape at a
concrete type, built once like any other.

`#[insertable(entity = User, from)]` also converts from the entity: a
shape with one lifetime gets `From<&'a User>`, each field borrowed from
the entity's (`&'a str` from a `String`, `Option<&'a str>` from an
`Option<String>`, `Cow::Borrowed`) or copied; a shape without lifetimes
gets `From<User>`, each field moved, also from `Vec<u8>` to `Bytes` or
back (a generic field converted with `Into`).

A shape does not make the table writable: inserting through it also needs
`#[entity(insert)]` on `E`.
