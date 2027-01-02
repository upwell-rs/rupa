What a query reads: a struct of columns of a base table, columns of
tables joined for it, and whole entities or nested models joined to one
of its fields, read in one `SELECT`.

```ignore
#[derive(Model)]
#[model(entity = Order, left_join = Coupon)]     // global join: a source, not a field
struct OrderSummary {
    id: i64,                                     // Order's `id` column, by name
    #[from(placed_at)] placed: Timestamp,        // Order's `placed_at`, renamed
    #[from(Coupon::code)] coupon: Option<String>,// a column of a global join
    #[inner_join] customer: CustomerBrief,       // a nested model, by the declared relation
    #[left_join(via = Order::reviewer)]
    reviewer: Option<User>,                      // a whole entity; a left join is an `Option`
}

let rows = select::<OrderSummary>()
    .filter(|o| o.customer.name.eq("Ada"))
    .all()
    .execute(&db)?;
```

- `#[model(entity = Base)]` names the table the rows come from: an
  `Entity` or a `rupa::table!` marker. `inner_join = Table [as alias]
  [via Entity::relation | on <condition>]` and `left_join = ..` join
  further tables, as `#[query]` does; they bring columns into reach of
  `#[from(..)]` and never become fields. An alias makes a handle field
  of that name, which `#[from(alias::column)]` reads.
- A field without an attribute is the base's column of the same name,
  `#[from(column)]` another of its columns. `#[from(Table::column)]`
  reads a column of the base or a global join, found by type;
  `source = N` picks one of a table joined twice. A column of a
  left-joined table is an `Option`.
- `#[inner_join]` and `#[left_join]` fill the field with a whole entity
  or a nested model joined to the base or a global join, through the
  one declared relation, `via = Entity::relation`, or `on = <condition>`.
  `insert` and `update` write the row as well, see "Writing the row of a
  join".
  The join is to-one: the earlier table holds the reference, so a field
  is one row, and a self-relation (`via = User::manager`) has one
  direction. A
  left-joined field is an `Option`: `None` when the join finds no match,
  or when a table the nested model joins inner is missing.
- `#[count]` (every row), `#[count(column)]`, `#[count_distinct(..)]`,
  `#[sum(..)]`, `#[avg(..)]`, `#[min(..)]` and `#[max(..)]` are
  aggregates, over a column named as in `#[from(..)]`; the field has the
  aggregate's type (`i64` for a count, an `Option` for the others). A
  model with one yields a row per group: grouped by the primary key of
  every table its other fields read (the base and the joined fields), so
  the aggregates run over the rows a global join adds:

  ```ignore
  #[derive(Model)]
  #[model(entity = Order, left_join = Line)]
  struct OrderTotals {
      id: i64,
      #[count(Line::id)] lines: i64,
      #[sum(Line::qty)] items: Option<i64>,
  }
  ```

  `#[group_by(column)]` reads a column and groups by it; with one, the
  model groups by its `#[group_by]` fields only.
- A join condition (`on`) reads a plain field as a column of the base,
  a path that starts with an alias (a global join's, or a joined
  field's name) through the model's handles (`boss::id`), and another
  path as a table among the base and the global joins, found by type
  (`Order::id`). It takes no `$param` and no aggregate:

  ```ignore
  #[derive(Model)]
  #[model(entity = Order, inner_join = User as buyer on buyer::id == user_id)]
  struct Bought {
      id: i64,
      #[from(buyer::name)] buyer_name: String,
      #[left_join(on = boss::id == reviewer)] boss: Option<Brief>,
  }
  ```
  A condition reads the sources joined up to its own: a table or an
  alias joined later fails to compile. A joined field's condition that
  walks into the field's own nested joins (`boss::manager::id` in
  `boss`'s) reads a source joined after it, and fails at run time,
  before the query reaches the database, with
  `RenderError::UnknownSource`.
- `#[loaded]` fills a `Vec<M>` with the rows of an entity or model `M`
  that refer to the row (to-many), or an `Option<M>` with the one that
  does (a reverse to-one; more than one fails with
  `LoadError::TooManyChildren`). They are read by one more statement
  per field, after the rows: `WHERE fk IN (..)` over the distinct keys
  of the rows read (a row-value `IN` for a composite key), in chunks
  under the dialect's parameter limit. Outside a transaction a driver's
  connection runs them all in one read-only snapshot, so every load
  sees the database as the rows did; `#[model(snapshot = false)]`,
  `#[query(snapshot = false)]` or `.snapshot(false)` turn that off (the
  query's choice wins), and inside a transaction they run in it. A pool
  runs them on one connection. `M`'s own `#[loaded]` fields
  load the same way, a level at a time. Arguments: `via =
  Child::relation` when `M` refers to the base more than one way,
  `filter = <condition>` over `M`'s fields (no `$param`), `order_by =
  key [asc|desc]` (repeatable) and `limit = n`, at most `n` rows per
  parent, kept as the rows are read; and `insert`, `update` and
  `delete` to write the rows (see [Writing](#writing)). The rows come in order of the
  relation's key, then `order_by`, then their own key; a row without
  any gets an empty `Vec`. Paging applies to the base rows. A model with
  `#[loaded]` fields streams: `streamed()` loads each batch of 256 rows
  before it is yielded. It can't be nested in a joined field:

  ```ignore
  #[derive(Model)]
  #[model(entity = User)]
  struct Author {
      id: i64,
      name: String,
      #[loaded(order_by = id desc, limit = 3)]
      latest: Vec<Post>,
      #[loaded]
      profile: Option<Profile>,
  }
  ```
- `select::<Model>()` returns a `ModelSelect`, whose `filter`, `having`
  and `order_by` closures receive the model's handles: `o.when`,
  `o.customer.name`, an alias's `o.order.id`, an aggregate's `o.lines`.
  `filter` refuses an aggregate; `having` takes it.

Every name resolves through the types: a misspelled column is rustc's
`no field` error, a field of the wrong type a type mismatch, a missing
or ambiguous relation an unsatisfied `JoinTo`, an aggregate field of
another type than the aggregate's a type mismatch. A `#[left_join]`
field that is not an `Option` is refused.

A model may take type parameters (not lifetimes: it owns what it
decodes). A column or `#[from]` field of a parameter's type reads as
any type its column decodes into: its own, or an `Option` of it. A
joined or `#[loaded]` field of one is any part, entity or model, whose
table the struct declares (`where W: Part<Base = Writer>`); a generic
`#[loaded]` child's `filter` and `order_by` read that table's columns.
An aggregate field has its aggregate's type and is never generic. The
handles struct takes the same parameters, and a type that doesn't fit
fails where the model is used, on the field:

```ignore
#[derive(Model)]
#[model(entity = Article)]
struct Credited<T, W: Part<Base = Writer>> {
    title: T,
    #[inner_join(via = Article::writer)]
    writer: W,
}

select::<Credited<String, Pen>>();
```
A plain field neither grouped nor determined by a grouped key (beside a
`#[group_by]` field) is refused when the query runs, as
`SourceError::UngroupedColumn`.

## Writing

`#[model(entity = Order, insert, update)]` lets the struct be written as
well as read: its own row and, where a field asks for it, the rows of its
[joins](#writing-the-row-of-a-join) and [lists](#writing-the-rows-of-a-list).
`insert().values(..)` and `update().values(..)` take `&m`, or several models
as a slice, array, `Vec` or iterator of references, and infer the table from
the model. What they give depends on whether any field is written:

| Model | `Insertable` / `Updatable` | `.values(..)` gives |
|---|---|---|
| no written field | yes, as `insert` and `update` say | the statement of its row or rows, to build on; for an update of several, a `Write` of all or none |
| a written join or list | neither | a `Write` of all its rows, all or nothing |

A model without a written field works wherever a shape does:

```ignore
insert().values(&m)                          // or .values(&rows)
update().values(&m)                          // or .values(&rows)
update::<Order>().apply(&m).filter(..)       // every row the filter matches
insert().values(&m).on_conflict(Order::REFERENCE).do_update(Order::NOTE)

#[query(insert, entity = Order)]
fn add(&self, order: &OrderEdit) -> Result<u64, DatabaseError>;
#[query(update)]
fn save(&self, order: &OrderEdit) -> Result<u64, DatabaseError>;
```

A model with a written field is no shape, because a statement of its own row
would leave the other rows out. So there is no `.on_conflict(..)`,
`.apply(&m)` or `.filter(..)` on its writes, and an update that already has
`.set(..)` or a filter has no `.values(..)`. A `#[query(insert)]` or `#[query(update)]` method of a
[repository](macro@crate::repository) takes such a model; a free `#[query]`
function, which builds one statement, doesn't. A `Write` runs on a
connection, a pool, an open transaction or `Database`.

What is written of the model's own row:

- `#[id]` marks the key fields, all of them, in the entity's order.
  `update` needs them. It takes no `generated`, since the entity says
  which columns the database generates.
- A column the entity marks generated is read but never written.
- A key field may be an `Option`, `None` for a row that is not stored
  yet. An update of it then fails, with `KeyError::Missing`, or with
  `WriteError::NoKey` for a model with a written field. With `insert`,
  only a key the entity marks generated may be an `Option`. The
  application supplies any other key, and `None` would be stored as NULL.
- An update finds the row by the key and sets every other column the model
  holds, a `None` to NULL. See [before you save](#before-you-save).
- Columns of joined tables (`#[from(Table::column)]`) are read only, and
  joined and `#[loaded]` fields are written only with their own options.
- A model with `#[group_by]` or aggregate fields can't have `insert` or
  `update`.
- `insert(parent = column)` and `insert(parent = (a, b))` declare the
  columns that a parent supplies, so the row is inserted under that
  parent. Such a model is not `Insertable` on its own.
- Compile errors: `insert` on a model of generated columns only, and
  `update` on one of key and generated columns only, which leave nothing
  to write; two fields holding one column, on a model that writes; and
  a `#[from(Path::column)]` that names the model's own table by another
  path than `entity`'s. Write `#[from(column)]` for that one.

### What a write gives back

An insert ends in one of these:

| Finisher | No written field | With a written join or list |
|---|---|---|
| none | not allowed: the insert needs a finisher | the id of the model's own row |
| `.returning_id()` | the id of the row, generated or supplied | the same |
| `.returning_one()`, `.returning_all()` | the stored row or rows, as the entity; needs `RETURNING`, so not on MySQL | the models' own rows, as the entity, on every database |
| `.affected()` | how many rows were inserted | how many of the models' own rows |
| `.returning_model()` | the model as stored | the model as stored, joins and lists included |

Of several models, an insert gives the ids and the models as a `Vec`, in the
order given: a list of one gives a `Vec` of one, and an empty list sends
nothing. For models without a written field those two finishers insert one
row per statement, all in a transaction. `.returning_all()` and
`.affected()` are one statement of every row, which refuses an empty list,
and the database chooses the order of the rows that `.returning_all()`
gives. `.returning_one()` exists for one value only.

An update of a model with no written field is a statement: finish it with
`.affected()`, or `.build::<bool>()`. A row that does not exist gives 0 or
`false`. Several are one statement each in a transaction, and executing gives
how many rows they matched. With a written join or list, executing gives `()`
and a missing row is `WriteError::NotFound`; `.returning_model()` gives the
model back, or a `Vec` in the order given.

`.returning_model()` reads the model by its key in the transaction of the
write, so when the read fails nothing is written. A model that its own joins
leave out, such as one whose `#[inner_join]` finds no row, is
`WriteError::NotReadBack`. So is one whose supplied key the database changed
as it stored the row, where it does not say so: MySQL never does, and
SQLite's `RETURNING` leaves out what triggers change. Several updated models
of which two or more name the same row are `WriteError::SameRow`.

MySQL can't read back a key that a default or trigger generates. An id, row
or model that needs such a key is `WriteError::KeyNotReturned`, raised
before anything is sent.

What a repository method gives back follows from its return type, see
[`#[repository]`](macro@crate::repository).

### `Model`, or `Insertable` and `Updatable`

Write a `Model` when the struct you read is the one you save, or when the
save has to write joined rows or lists. Otherwise the shape derives are
smaller:

- `Updatable` is a patch: a `None` field leaves its column as it is. A model
  has no patch mode, and writes `None` as NULL.
- `Insertable` is a plain input struct: only what an insert sets, with
  nothing to read and no key to carry.

### Before you save

A save writes what the value holds, not what you changed in it.

- An update overwrites every column the model holds, in its own row and in
  the joined and listed rows that have `update`. A model loaded earlier can
  undo someone else's change. Nothing checks for that: there is no version
  column. To change a few columns, use an `Updatable` patch.
- `delete` on a list deletes the stored rows that the list lacks, also rows
  added after you loaded it. Never save a list that you filtered or cut
  short yourself, or did not load: an empty one deletes them all. The
  field's own `filter` is safe, as `delete` respects it.
- A join that comes to refer to another row leaves the old one stored.
- A save does not move a listed row to another parent
  ([#384](https://github.com/upwell-rs/rupa/issues/384)). See the rules
  [for lists](#writing-the-rows-of-a-list).

### Writing the rows of a list

`#[loaded(insert, update, delete)]`, any of them beside the other
arguments, writes the rows of a `#[loaded]` field with the row that
holds it. The rows are models of their own, to any depth, not entities:

```ignore
#[derive(Model)]
#[model(entity = Order, insert, update)]
struct OrderEdit {
    #[id] id: Option<i64>,
    note: String,
    #[loaded(insert, update, delete)] lines: Vec<LineEdit>,
}

#[derive(Model)]
#[model(entity = Line, insert(parent = order_id), update)]
struct LineEdit { #[id] id: Option<i64>, sku: String }

let id = insert().values(&order).execute(&db)?;   // the order, then its lines
update().values(&order).execute(&db)?;
```

| Option | on insert | on update | the listed rows need |
|---|---|---|---|
| `insert` | every row | the rows the parent does not have yet | `insert`, `#[id]` fields on update |
| `update` | nothing | the rows with a key | `update` |
| `delete` | nothing | deletes the stored rows that no written list holds | `#[id]` fields |

- A field's `insert` needs `insert` on the model, and its `update` and
  `delete` need `update` on the model. The table of the rows needs the
  `insert` capability for `insert` and `delete` for `delete`.
- The columns that link a row to its parent always take the parent's
  values; a row's own field of such a column is ignored. An update or a
  delete only touches rows of that parent.
- A save can't move a row to another parent. To move one, update the
  column that links it first, in the same transaction, then load again.
- Moving it in the model instead fails, unless the application supplies
  a key that holds the linking column: with `insert` and a key the
  application supplies, as a unique violation, since the parent has no
  such row and the insert hits the primary key; otherwise, under `insert`
  or `update`, as `WriteError::NotFound`. With `delete` alone the save
  succeeds and deletes the row.
- With a key the application supplies that doesn't hold the linking
  column, and `delete`, the row may instead be deleted under the old
  parent before the new one looks for it: when the old parent comes
  earlier in its list, or is removed from it. With `insert` the save then
  succeeds and inserts it anew, which loses the columns the model lacks
  and whatever the database deletes with the row.
- A supplied key that holds the linking column, as `(cart_id, code)`
  does, takes the new parent's value there, so it names a row of that
  parent. With `insert` the row is added anew, whichever parent comes
  first, and the save returns `Ok`. The old row stays, so there are two,
  unless `delete` under the old parent removes it, with the columns the
  model lacks and whatever the database deletes with it. With `update`
  and without `insert` the save is `WriteError::NotFound`. If the new
  parent has a row of that key already, none is added: `update` writes to
  that one, and `insert` alone leaves it as it is.
- Stored rows that the list lacks are kept, unless the field says
  `delete`.
- With `insert` on a model that updates, a key the database generates
  must be an `Option`. A row whose key is `None` is new; one with a key is
  a stored row, also when that key is 0. A key the application supplies
  says nothing about that, so the row is looked for, and inserted when the
  parent has none of that key.
- What happens to a listed row that is stored already is up to `update`.
  With `insert` alone it stays as it is, and so do the rows below it.
- The `delete` of every list of the model runs before its other lists are
  written, so that a unique value it frees can be used again. It respects
  `filter`: rows the filter hides stay. It can't go with `limit`, which
  leaves rows unloaded.
- A model may have several lists of one table, by `filter` or by
  relation. A row that any written one holds is not deleted through
  another, so it can move between lists that differ by `filter`. It can't
  move between lists of different relations, which changes the column that
  links it: the list it moves to takes it for a row of another parent,
  and with `delete` alone the row stays as it was. Not so when a supplied
  key holds that column, as `(from_id, to_id)` does: the list it moves to
  treats it as above, and `delete` on the list it left removes the old
  row, also with `delete` alone. A list without write options keeps no
  row: it only shows what was read.
- A row that several lists with `update` hold is written once for each,
  in the order of the fields, so the last one wins: an untouched copy in
  a later list undoes an edit in an earlier one, and the save returns
  `Ok`. Such lists should not overlap, or only one of them should have
  `update`, whose edits are then the ones saved.

### Writing the row of a join

`#[inner_join(insert, update)]` and `#[left_join(insert, update)]`, either
of them beside `via`, write the row the field joins with the row that
refers to it. The joined row is a model of its own, which may join and
write further rows:

```ignore
#[derive(Model)]
#[model(entity = Order, insert, update)]
struct OrderEdit {
    #[id] id: Option<i64>,
    note: String,
    #[inner_join(via = Order::customer, insert, update)] customer: CustomerEdit,
    #[left_join(via = Order::reviewer, insert, update)] reviewer: Option<CustomerEdit>,
}

#[derive(Model)]
#[model(entity = Customer, insert, update)]
struct CustomerEdit { #[id] id: Option<i64>, name: String }

insert().values(&order).execute(&db)?;     // the customer, then the order
update().values(&order).execute(&db)?;     // the order, then its customer

order.reviewer = Some(CustomerEdit { id: None, name: "Grace".into() });
update().values(&order).execute(&db)?;     // adds Grace, and the order refers to her
```

| Options | on insert | on update | `None` |
|---|---|---|---|
| `insert` | a new row, before the model's own, which refers to it | without a key: a new row, which the model's own then refers to; with one: nothing, but the row must be the one referred to | insert: `NULL` in the columns that refer to it; update: nothing |
| `update` | nothing | the row, which must be the one referred to and have a key | nothing |
| `insert, update` | as `insert` | without a key: as `insert`; with one: as `update` | as `insert` |

- An insert of the model always adds a row for `insert`: a generated key the
  field holds is ignored, so inserting a model that was read copies its
  joined row, and a key the application supplies is a unique violation when
  the row exists. Every
  model of `.values(..)` adds a joined row of its own. To refer to a row
  that is stored, hold the column instead, without `insert`.
- The key of the inserted row fills the columns that refer to it, one per
  part of a composite key. The model can't write them another way: a field
  of its own, `insert(parent = ..)`, and a second `insert` through the same
  columns are compile errors.
- A list with `insert` or `update` can't hold a model that inserts a joined
  row through a column the list fills: a compile error at that option. A
  join with `update` only, or through another column, is fine.
- `insert` on an `Option` needs columns that can be `NULL` if the model is
  inserted, or it is a compile error, since `None` has to be stored as
  something.
- An update inserts a joined row only if its key is `None`, which means not
  stored yet. The model's own row is updated first, so that nothing is
  added when it doesn't exist, then the new rows are inserted, and one more
  update sets the columns that refer to them. A key that the application
  supplies is never `None`, so such a row is not added.
- The row referred to before is neither changed nor deleted by that. Only a
  list of the same table with `delete` that lacks it deletes it, as any
  other row the list lacks.
- A column of the model's key can't refer to a row that an update inserts,
  since an update never changes the key: a compile error at the key's
  field. An `insert` alone may fill it.
- Any other joined row has to be the one the model's row refers to after
  that, or the save is `WriteError::NotLinked` and changes nothing: for
  another row, and for any row where the columns are `NULL`.
- With `update` alone, a joined row whose key is `None` is
  `WriteError::NoKey`: an update doesn't insert it.
- To refer to another stored row, or to none, give the model a field for the
  column, and the join only `update`. The update sets the column, and the
  joined row has to be the one it then refers to. `None` in the join does
  not clear the column.
- A model without such a field has the columns read, one statement for
  each stored joined row it checks.
- With `update` alone, an insert leaves the joined row as it is, edits
  included. The model has to hold the columns that refer to it, or it is a
  compile error, as the insert would lose which row that is.
- Other rows may refer to the joined one, and see its update too. When one
  save holds a row several times, in two joins, in a join and a list, or
  under several listed rows, each is written, and the last one wins: joined
  rows before lists, and each kind in the order of the fields.
- A table can join itself: a joined row is written as any other. One that
  is the model's own row is written after it, so the joined copy wins.
- `delete` on a list of the model keeps the rows that its joined fields
  with write options hold, whichever way they refer to each other, and also
  those the same save inserted.
- Compile errors at the option: `delete`, since other rows may refer to the
  joined one; any option beside `on`, which names no columns to fill; one
  that the model's own options never run (`insert` runs with the model's
  `insert` and with its `update`); and one that the joined model lacks, or
  that inserts a model which needs a parent.

A complete example, run on the in-memory backend:

```
use rupa::prelude::*;
use rupa_driver_memory::MemoryDb;

#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "orders", get, insert, update_columns)]
struct Order {
    #[id]
    code: String,
    total: i64,
}

#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = Order, insert, update)]
struct OrderEdit {
    #[id]
    code: String,
    total: i64,
}

let mut db = MemoryDb::new();
db.register::<Order>();
let edit = OrderEdit { code: "A-1".into(), total: 5 };
let inserted = insert().values(&edit).affected().execute(&db);
assert_eq!(inserted.expect("inserts"), 1);
let edit = OrderEdit { total: 7, ..edit };
let updated = update().values(&edit).affected().execute(&db);
assert_eq!(updated.expect("updates"), 1);
let id = insert()
    .values(&OrderEdit { code: "A-2".into(), total: 1 })
    .returning_id()
    .execute(&db);
assert_eq!(id.expect("inserts"), "A-2");
```
