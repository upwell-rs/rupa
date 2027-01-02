Maps a struct to a table.

```ignore
#[derive(Entity)]
#[entity(table = "users", schema = "app")]
struct User {
    #[id(generated)] id: i64,
    email: String,
    #[column(name = "created", generated)] created_at: DateTime<Utc>,
    #[column(json)] prefs: Prefs, // the same column as `prefs: Json<Prefs>`
}
```

- `#[entity(table = "..", schema = "..")]`: the table is required, never inferred.
- `#[entity(get, insert, update, update_columns, delete)]`: the entity
  capabilities, each a flag implementing one marker trait on the entity
  (table below). Without them the entity can be selected, but not
  fetched by id or written.
- `#[id]` / `#[id(generated)]`: the id field. Several `#[id]` fields (up
  to four) make a composite key, `Entity::Id = (A, B, ..)` in field order;
  a composite key is never generated.
- `#[entity(unique_keys(..))]`: every unique key besides the primary key.
- `#[entity(foreign_key(fields = (a, b), references = E, relation = name))]`:
  a foreign key of several fields onto `E`'s composite key, checked part by
  part against `E::Id`, with a declared relation for joins. A foreign key
  of one field is `#[column(references = E)]`.
- `#[column(name = "..")]`: column name (defaults to the field name).
- `#[column(json)]`: a JSON column holding a `Serialize + DeserializeOwned`
  field, the same column as a field of type `Json<T>`. Every other field
  must be of a column type, one that implements `ScalarColumn`.
- `#[column(scalar)]`: a scalar column, whatever the type says.
- `#[column(generated)]`: the database supplies the value; skipped by
  entity-level inserts and updates.

Each entity capability and each write-shape derive has one meaning:

| declared | means |
|---|---|
| `#[entity(get)]` (`CanGet`) | rows may be fetched by id: `get::<E>(&id)`, `#[query(get)]` |
| `#[entity(insert)]` (`CanInsert`) | the table may be inserted into, through any `Insertable<E>` shape: `insert::<E>()`, upserts, `#[query(insert)]`, `#[query(upsert)]`; and `E` is an insert shape for itself: whole rows, id included unless generated |
| `#[entity(update)]` | `E` is an update shape for itself: whole rows written back by id (`update::<E>().values(&row)`, `#[query(update)]`) |
| `#[entity(update_columns)]` (`CanUpdateColumns`) | columns may be set without a shape: `update::<E>().set(..)` / `.set_expr(..)`, an upsert's `do_update` / `do_update_set` |
| `#[entity(delete)]` (`CanDelete`) | rows may be deleted: by id, by entity value or filtered; `#[query(delete)]` |
| `#[derive(Insertable)]` + `#[insertable(entity = E)]` | the struct is an insert shape for `E` |
| `#[derive(Updatable)]` + `#[updatable(entity = E)]` | the struct is a patch for `E`: by its `#[id]` fields, or applied to a filter |

`#[derive(Insertable)]` or `#[derive(Updatable)]` on the entity itself is
refused: its own shapes are the `insert` and `update` flags.

Inserting needs both a shape and `insert`. Updating through a shape
(`update::<E>().values(&patch)`, `.apply(&patch)`, `#[query(update)]`) needs
only the shape: declaring it is the opt-in to the columns it writes.
