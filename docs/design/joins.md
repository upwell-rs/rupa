# Joins

> **Updated by #39:** `col!(Entity::field)` is now the derived constant `Entity::FIELD`, and `E::columns()` the constant `E::COLUMNS`. The design below keeps the original spelling.

Status: **built** (2026-10-18), on branch `joins`. All seven steps of the
build order are done:

1. the IR, rendering (aliases `t0`, `t1`, ..), render-cache shapes, and
   nested-loop joins in the memory backend;
2. `Src` handles, the join builder for up to 16 sources (10 until #210), and
   tuple decoding;
3. `on!`;
4. declared relations and inferred joins (`join::<J>().inner()`);
5. merged entities, now read models (`#[derive(Model)]`);
6. joins in `#[query]` (and so in repositories);
7. self-joins: aliases in `#[query]` and in models.

They are covered by join conformance cases on every backend.

The spec listed joins as a non-goal, but asked to keep the IR "join-ready".
That non-goal is now lifted. Lazy loading, the identity map and automatic
relation loading **stay** non-goals: a join returns flat rows, and nothing
is fetched behind the user's back.

## What the code already allows

From the original core design:

- `ColumnRef` carries a `SourceId`, which is always `SourceId(0)` today.
- `FromClause` is an exhaustive enum with a single `Table` variant. Adding a
  variant breaks every renderer's match and the memory backend's
  `let FromClause::Table(t) = ..`, which is the intent.
- Projection is positional (`Vec<ColumnRef>`), and rows are decoded by
  position.
- A known gap of that design: `Expr<T>` didn't check which entity a column
  belongs to, so `select::<User>().filter(Other::COL.eq(..))` compiled. The
  core design deferred the fix to joins; #94 closed it with the expression
  scope (`Expr<T, S>`, below).

## Scope of v1

In scope:

- `INNER JOIN` and `LEFT JOIN`, with an explicit `ON` condition. These behave
  the same on Postgres, MySQL and SQLite, so they need no capability.
- Up to 16 sources (the base table plus 15 joins), including the same table
  twice (self-joins). A 17th join fails to compile with "a join has at most
  16 sources".
- Filtering and ordering on any source's columns. `exists()` on a join.
- Results as tuples: `(User, Order)`, and `(User, Option<Order>)` for a left
  join.
- **Merged entities.** Instead of a tuple, the rows can decode into one new
  struct whose fields come from several entities (`#[derive(Model)]`, see
  below).
- **Declared relations** (`#[column(references = User)]`). With these, a join
  can leave out its `ON` condition.
- The builder API first, then `#[query]` support.
- The memory backend (nested-loop join) and the conformance suite.

Out of scope for v1:

- `RIGHT JOIN` / `FULL JOIN`. MySQL has no `FULL`, and SQLite only has both
  from 3.39. If they're added later, gate them behind a capability.
- `UPDATE`/`DELETE` with joins (the syntax differs per dialect).
- Grouping one-to-many results into nested `Vec`s. That is relation loading;
  users group the flat rows themselves.
- Subqueries. (Aggregates, `GROUP BY` and `HAVING` came later, over joins
  too: see [`docs/aggregates.md`](../aggregates.md). Subqueries came later
  as well: see [`docs/subqueries.md`](../subqueries.md).)

## No inference from names

Following hard rule 1, nothing guesses that `Order.user_id` refers to
`User.id`. An `ON` condition is either written out, or it comes from a
relation the author declared with an attribute (see "Declared relations").

## IR changes (rupa-core)

```rust
pub enum FromClause {
    Table(TableRef),
    /// The first source is SourceId(0); each join adds the next id, in order.
    Join { base: TableRef, joins: Vec<Join> },
}

pub struct Join {
    pub kind: JoinKind,            // Inner | Left  (exhaustive)
    pub table: TableRef,
    pub on: ExprNode,
}
```

- **Source numbering.** Sources are numbered by position: the base table is
  `SourceId(0)`, and the n-th join is `SourceId(n)`. The IR stores no alias
  strings.
- **Rendering.** The renderer aliases each source as `t0`, `t1` and so on.
  The alias is derived from the `SourceId`, so it is still static text. Single
  table statements stay unqualified, so their SQL and cache keys don't change.
- **Projection.** `ColumnRef`s from several sources, concatenated in source
  order.
- **Filters on updates and deletes.** `Update`/`Delete` keep a single
  `TableRef`. Any `ColumnRef` in their filter must be `SourceId(0)`. The
  renderer checks this and returns an error otherwise.

## Typed builder

Expressions on a join have to name their source. The proposal is a source
handle `Src<E, const N: u16>`. Its methods take only `Column<E, ..>`, which
closes known gap 4 for joined queries:

```rust
let rows: Vec<(User, Option<Order>)> = select::<User>()
    .left_join_on::<Order>(|(u, o)| o.col(col!(Order::user_id)).eq(u.col(col!(User::id))))
    .filter(|(u, _)| u.col(col!(User::active)).eq(true))
    .order_by(|(_, o)| o.col(col!(Order::placed_at)).desc())
    .all()
    .execute(&mut db)?;
```

- **Join builder type.** `left_join_on`/`inner_join_on` turn `SelectBuilder<User>`
  into `JoinBuilder<(Src<User, 0>, Src<Order, 1>), (User, Option<Order>)>`.
  The second parameter is the row type. Each further join adds a source and a
  tuple element.
- **Up to 16 sources.** The impls for each arity are generated by
  `macro_rules!`, so the only cost is more generated code. It doesn't touch
  the IR or the renderers, which take any number of sources. The impls per
  position (`Has`, `PartOf`, `JoinOnto`) grow with N²: `Has` went from 54
  impls at 10 sources to 135 at 16. Row tuples longer than 12 elements get
  no `Debug` or `PartialEq` from std, so a wide join reads better into a
  `#[derive(Model)]`.
- **Closures.** The `on`/`filter`/`order_by` closures receive the source
  handles. A self-join gets two different handles of the same entity
  (`Src<User, 0>`, `Src<User, 1>`), so `manager.col(..)` and
  `employee.col(..)` can't be mixed up.
- **Single-table builder unchanged.** `Column::column_ref()` keeps producing
  `SourceId(0)`, so existing code doesn't change. Fixing gap 4 there too
  would mean giving `Expr` an entity parameter, which breaks the DSL and
  `#[dsl::function]` signatures. That stays a separate decision.

As built (step 2):

- **Sources live on the column.** `Column` carries a `SourceId`, which is 0
  by default. `Src::col` returns the same handle re-pointed at its source, so
  every existing operator (`eq`, `like`, JSON paths, `asc`, ..) works on
  joined columns unchanged.
- **Plain columns mean the first source.** A column used in a join closure
  without going through a handle refers to the first source. That is
  intended for filters added before the join, and it is still valid after
  one. It is also a known footgun: `col!(Order::total)` written without
  `o.col(..)` is source 0. Where the first table had no such column, the
  database rejected `t0.total`; where it had one (`id`), the query silently
  read the wrong table. Since #94 every handle records its table and rupa
  refuses a column whose table isn't its source's before anything is sent
  (`Statement::check_sources`, `SourceError::ForeignColumn`). So the mistake
  fails loudly on every backend. Since the rest of #94 it also fails to
  compile: a handle's column has scope `InJoin`, a plain column of `E` has
  scope `E`, and the two don't merge, so `o.col(Order::ID).eq(Order::TOTAL)`
  is refused, and a condition over a plain column of a joined entity is not
  `WithinJoin` of the first source. A plain column of the first source alone
  (a filter written before the join) is still accepted.
- **Closures return `Expr<bool, S>`,** not `impl IntoExpr<bool>`. The join
  methods take `impl JoinCondition<Sources, First>`, whose supertrait is
  `FnOnce(Sources) -> Expr<bool, Self::Scope>`, so the closure's argument is
  still deduced and the turbofish is still just `::<Order>`.
- **Closures take one tuple of handles,** `|(u, o)|`, not one argument per
  source, which is what `on!` needs (step 3). A macro can't write a closure
  whose arity it doesn't know, but it can write `|sources| ..` over a tuple.
  It also made `filter`, `order_by`, `limit` and the result methods a single
  generic impl. Only the next-join methods are per arity.
- **Names (decided 2026-10-18).** The closure forms are `inner_join_on` and
  `left_join_on`. Joins inferred from declared relations are
  `.join::<J>().inner()` / `.left()` (step 4: Rust has no partial turbofish,
  so they can't be `inner_join::<J>()`).

### `on!` for the common case

For simple conditions there is a shorter form. It expands to the closure
above:

```rust
select::<User>()
    .left_join_on::<Order>(on!(Order::user_id == User::id))
    .filter(on!(Order::total > $min && User::prefs.theme == "dark"))
```

- **How it works.** `on!` uses the same grammar as `#[query]` (`==`, `!=`,
  `<`, `&&`, `||`, `!`, `in`, `like`, `is_null`, JSON paths and DSL calls),
  with fields written `Entity::field`. It expands to
  `|sources| -> Expr<bool, _> { .. }`. Each field becomes
  `source_col(&sources, column)`, and `Has<E, At<N>>` (one impl per tuple
  position) infers where `E` sits in the tuple.
- **`$name` binds a variable in scope** by cloning it, so the variable can
  still be used afterwards. In `#[query]`, `$name` must be a parameter of the
  function; in `on!`, it can be any variable.
- **Errors.**
  - An entity that isn't a source: "`Item` is not a source of this join".
  - An unqualified field: "name the field's entity: `Entity::user_id`".
  - `Entity::field` inside `#[query]`: rejected until step 6.
  - An entity that is a source twice (a self-join): Rust's own
    "type annotations needed" (E0283). The error lists the two candidate
    positions, but stable Rust can't customize ambiguity errors, so the
    message doesn't mention the handles. Use the closure form there.

## Declared relations

```rust
#[derive(Entity)]
struct Order {
    #[id] id: i64,
    #[column(references = User)] user_id: i64,
    #[column(references = User, relation = reviewer)] reviewed_by: Option<i64>,
}
```

- **What the attribute means.** `references = User` says this column holds
  `User`'s id, so `User::ID_COLUMNS` must have exactly one column. The derive
  checks that the column's type matches `User::Id`, allowing for `Option`.
- **What the derive generates.** For each `references` field, the derive
  generates a hidden marker type `R` for the relation and two impls:
  - `impl JoinTo<User, Fwd, R> for Order`, for `Order` joined onto a `User`
    source;
  - `impl JoinTo<Order, Rev, R> for User`, for the reverse. Order's crate may
    write this impl, because `Order` is local and appears in the trait's
    parameters.

  Both build the `ON` condition `order.user_id = user.id`.
- **Inferred joins (decided 2026-10-18: `join::<J>()`, then `.inner()` /
  `.left()`).** Rust has no partial turbofish, so `.inner_join::<Order>()`
  can't also infer the relation's marker types. Picking the entity and
  finishing the join are therefore two calls:

  ```rust
  select::<User>()
      .join::<Order>().inner()    // Order.user_id -> User
      .join::<Line>().left()      // Line.order_id -> Order, at source 1
  ```

  `JoinOnto<J, At<P>, D, R>` is implemented for each tuple position `P`,
  with the bound `J: JoinTo<E_P, D, R>`. The compiler drops the positions
  whose entity has no relation with `J`. So the join compiles when exactly
  one relation fits, at any earlier source and in either direction.
  Explicit conditions use `inner_join_on` / `left_join_on`.
- **Several relations.** When more than one relation fits, as with `user_id`
  and `reviewed_by` above, the join names the one it wants:
  `.join::<Order>().inner_via(Order::reviewer())`. Each relation gets a
  generated accessor returning `Rel<R>`, named by `relation = ..`. If that
  is left out, the name is the field name with a trailing `_id` removed.
  This only names the accessor; the relation itself is declared by the
  attribute.
- **Errors.**
  - No relation: "`Order` has no declared relation to `User`".
  - Several relations: Rust's E0283, which points at the `references`
    attributes that fit.
  - A field whose type isn't the target's id (or an `Option` of it):
    "a `references` field must hold the referenced entity's id".
  - `relation` without `references`: rejected by the derive.
- **Self-references.** A self-reference such as `manager_id` referencing
  `User` fits both ways round: an employee joined to their manager, or a
  manager joined to their reports. So even `via` is ambiguous between `Fwd`
  and `Rev`. Write the condition with `left_join_on` there.
- **Not a foreign-key check.** Relations don't validate anything in the
  database. They only build `ON` conditions. Database foreign keys belong to
  migrations, which come later.

## Decoding tuples

- **Offset row view.** A new `OffsetRow<'a> { row: &'a dyn Row, base: usize }`
  implements `Row` by shifting indexes. A derived `from_row` reads columns
  `0..n`, so it works unchanged when given an `OffsetRow`. Each tuple element
  decodes from `OffsetRow { base: sum of earlier widths }`, where the widths
  come from `E::columns().len()`.
- **Why tuples need their own trait.** We can't simply implement `FromRow` for
  `Option<E>`: the blanket `impl<T: FromRow> QueryResult for T` would then
  overlap with `impl QueryResult for Option<T>`. Instead, tuple elements
  implement a new `JoinPart` trait:
  - `E: Entity` decodes directly.
  - `Option<E>` returns `None` when all of `E`'s id columns are `NULL`. That
    is what a left join produces when nothing matches, because an id column is
    never `NULL` in a real row.
  - `(A, B, ..)` where every element is a `JoinPart` implements `FromRow`. So
    `Vec<(User, Order)>`, `Option<(..)>` and `(..)` all work with the existing
    result shapes.
- **Static check on left joins.** A left join's entity must be decoded as
  `Option<E>`. The builder fixes the row type, so the user can't write
  `(User, Order)` for a left join.

## Merged entities

The first design of merged entities was `#[derive(Joined)]`: a struct of
`#[from(Entity::field)]` and `#[flatten]` fields, decoded from a join built
elsewhere (`.into::<V>()`), with `source = N` to tell a self-join's sources
apart. Its sibling `#[derive(Aggregate)]` declared one row per group. Both
were folded into read models (#214), and their builders (`.into::<V>()`,
`.aggregate::<V>()`) were removed: a model declares the join it reads, so it can't be decoded from the wrong one,
and its aggregate fields group it.

- **Read-only.** A model belongs to the repository side. It isn't an
  `Entity`: it has no table and no id, and no capabilities such as
  `Insertable` or `Updatable`. It is only something rows decode into.
- **It selects only what it needs.** The projection becomes exactly its
  fields, so a join doesn't fetch columns nobody reads.
- **Checked against its joins.** A field's table must be the base or one of
  the model's joins (`PartOf`), and a left-joined part admits only `Option`
  fields (`Admits<Opt>`), so a non-`Option` field of a left-joined table
  fails to compile with "a field from a left-joined entity must be an
  `Option`".
- **Self-joins.** The same table twice is told apart by an alias
  (`left_join = User as boss`, `#[from(boss::id)]`); by type, it is
  ambiguous (E0283).

## Read models: `#[derive(Model)]` (#214)

A merged struct was decoded from a join someone else built. A model says
what it reads itself, joins included, and `select::<Model>()` builds that
join:

```rust
#[derive(Model)]
#[model(entity = Order, left_join = Coupon)]
struct OrderSummary {
    id: i64,
    #[from(placed_at)] placed: Timestamp,
    #[from(Coupon::code)] coupon: Option<String>,
    #[inner_join(via = Order::customer)] customer: CustomerBrief, // a nested model
    #[left_join(via = Order::reviewer)] reviewer: Option<User>,
}

let rows = select::<OrderSummary>()
    .filter(|o| o.customer.name.eq("Ada"))
    .order_by(|o| o.placed.desc())
    .all();
```

- **Names come from the struct, matched only to base columns.** A plain
  field is the base's column of its name, through
  `<Base as Handles>::FIELDS.name`, so rustc checks it. A relation is
  never inferred from a field name. A joined field uses the one declared
  relation or names one with `via`.
- **Joined fields are to-one.** The earlier table holds the reference
  (`Rev`), which also settles a self-relation's direction. Lists of
  children are `#[loaded]`, not joins.
- **Presence.** A left-joined part is `None` when its base's key is
  `NULL`, or a table it joins inner is missing. Every join inside it
  becomes left, so a missing inner table doesn't drop the outer row.
- **The closures read the struct.** `filter` and `order_by` take
  `|m| ..` over the model's handles: `m.customer.manager.name` is a
  column of that nested source.
- **Entities are models.** `Model` has a blanket impl for every entity,
  so `select::<User>()` is unchanged.
- **Aggregates group by what the model reads.** `#[count]`,
  `#[count(Line::id)]`, `#[count_distinct(..)]`, `#[sum(..)]`, `#[avg(..)]`,
  `#[min(..)]` and `#[max(..)]` fields make the select grouped, by the
  primary key of every table the other fields read: the base key and the
  joined fields' keys, which determine their columns. The aggregates then
  run over the rows the global joins add. `#[group_by(column)]` fields
  replace that grouping; a model of aggregates only is one row.
  `having(|m| m.lines.gt(2))` takes the aggregate fields, `filter` refuses
  them at compile time, and a keyset may sort by them once it fixes every
  grouping key.

  ```rust
  #[derive(Model)]
  #[model(entity = Order, left_join = Line)]
  struct OrderTotals {
      id: i64,
      #[count(Line::id)] lines: i64,
      #[sum(Line::qty)] items: Option<i64>,
  }
  ```
- **Join conditions lower to field accesses.** `on <condition>` on a
  global join and `on = <condition>` on a joined field read a plain field
  as a base column. A path whose first segment is one of the model's
  aliases (a global join's `as name`, or a joined field's name) walks the
  model's handles, so `boss::id` is `<Model as Part>::fields(..).boss.id`,
  which rustc checks. Any other path is a table among the base and the
  global joins, found by type as `#[from(Table::col)]` finds it. The
  macro compares a path only with the aliases its own input declares,
  never with other items. `#[from(alias::col)]` reads the global join of
  that alias.
- **A join condition reads what is joined before it.** A global join's
  condition finds tables by type among the base and the global joins up
  to its own, and reads only the aliases joined so far; a joined field's
  reads every global join and the joined fields up to its own. A table
  joined later is not among the rows the lookup searches (rustc: "`Line`
  is not a source here"), and an alias joined later is refused by the
  macro, which declared it. A condition that still names a later source
  (a joined field walking into its own nested join, `boss::manager::id`)
  fails before any SQL is sent: rendering numbers the sources as it
  writes the joins, and refuses a column of one not written yet
  (`RenderError::UnknownSource`).
- **Children are `#[loaded]`.** A `Vec<M>` field holds the rows of `M`
  (an entity or a model) that refer to the row, an `Option<M>` field the
  one that does (a reverse to-one): the child holds the reference
  (`Fwd`), through the one declared relation or `via = Child::relation`.
  They are read after the rows, one statement per field and nesting
  level: `WHERE fk IN (..)` over the distinct keys of the rows read (a
  row-value `IN` for a composite key; SQLite takes the rows as `VALUES`),
  in chunks under the dialect's parameter limit (`DialectId::max_params`,
  which `Executor::run` knows; the lowest of every dialect for a query
  finished by hand). The rows'
  select projects each field's parent-side columns after the model's own,
  and the child's projects its link columns after its own, so neither
  needs a field for them. Children are ordered by link, then the field's
  `order_by`, then their key (their groups when grouped); `filter` reads
  the child's fields and takes no `$param`; `limit = n` keeps the first
  `n` per parent as the rows are decoded (no window function). A parent
  without children keeps its empty `Vec` or `None`; more than one child
  of an `Option` field is `LoadError::TooManyChildren`. Paging and keyset
  pages apply to the rows; a cursor page's lookahead row loads nothing.

  ```rust
  #[derive(Model)]
  #[model(entity = User)]
  struct Author {
      id: i64,
      #[loaded(via = Post::author, order_by = id desc, limit = 3)]
      latest: Vec<PostView>,           // PostView loads its own comments
      #[loaded] profile: Option<Profile>,
  }
  ```

  The statements run on one connection: a pool's `run` checks one out
  for the whole query. Outside a transaction a driver's connection
  (`run_connection`) runs them in one read-only snapshot
  (`TxAccess::Snapshot`: PostgreSQL `REPEATABLE READ READ ONLY`, MySQL
  `SET TRANSACTION ISOLATION LEVEL REPEATABLE READ` then `WITH CONSISTENT
  SNAPSHOT, READ ONLY`, so a session at `READ COMMITTED` still gets one;
  SQLite a deferred `BEGIN`; a level given in `TxOptions` wins) and
  commits it, so a write committed between them isn't half-seen; inside
  a transaction they run in it, unnested. `snapshot = false` on the model
  or the `#[query]`, or `Query::snapshot(false)`, runs them without it
  (the query's choice over the model's). Erased handles (`Database`,
  `BoxExecutor`) run the default `run` over their erased `execute`: one
  statement at a time, a checkout each, without a snapshot (#242).

  A model with loaded fields can't be streamed yet (the stream is refused
  with `LoadError::Streamed`), nor nested in a joined field (a compile-time
  assertion): its loads would need the keys of every joined part.
- **`#[query]` takes the model from its return type.** Without
  `entity = ..`, `select::<T>()` is built for the return type, entity or
  model. Hidden traits (`QueryFilter`, `QueryHaving`, and the row traits
  `RowsOf`, `SortRows`, `FinishRows`) give both builders the same calls,
  so the macro doesn't need to know which it has. A path
  (`customer::manager::name`) lowers to field accesses on the model's
  handles, and `having` takes its aggregate fields; on an entity's rows
  `having` is an unsatisfied `QueryHaving`.
- **Tables by type in a `#[query]`.** A qualifier spelled in lower case
  (`customer::manager`) walks the handles: every step is a field. One with
  a type in it (`Order`, `crate::schema::Order`) is a table, found by type
  among the rows' `Part::Tables`: an entity's own table, or a model's base
  and its global joins without an alias (an aliased join's place holds
  `Aliased`, so it is reached through its alias only). `Order::status`
  reads the base's column even when the model has no field for it, as
  `Order::STATUS` does in the builder's closures; on an entity's rows,
  `User::email` is `User::EMAIL`. The hidden `Reach` trait gives the
  column the rows' scope (the entity's own, or `InJoin` at the found
  source); a table that is not there is an unsatisfied `PartOf`, and one
  joined twice is rustc's "type annotations needed".

## `#[query]` (phase 2)

```rust
#[query(
    left_join = Order on Order::user_id == User::id,
    filter = User::active == true,
    order_by = Order::placed_at desc,
)]
fn with_orders(&self) -> Result<Vec<(User, Option<Order>)>, Error>;
```

- **How it is checked.** The return type declares the tuple, and the
  attribute declares the joins. They must agree: the same order, and
  `Option` exactly where a join is a left join. The generated code is the
  join builder ending in `.build::<R>()`, so the compiler checks this:
  "expected `(User, Option<Order>)`, found `(User, Order)`".
- **Three ways to give `ON`.** Each `inner_join` / `left_join` (repeatable,
  in order) takes one of:
  - `on <expr>`, a condition in the filter grammar;
  - `via Entity::relation`, a declared relation picked by its accessor;
  - nothing, in which case the one declared relation decides it
    (`inner_join = Order`).
- **The first source.** It is the tuple's first element. With a `bool`
  result, name it with `entity = Type`.
- **Models.** The return type may be a `#[derive(Model)]` instead of a
  tuple. The query then names no `entity =` and no joins: the model declares
  them, and the query reads its fields.
- **Fields need a prefix on joins.** Without joins, a field resolves against
  the single entity, as `field`. With joins, every field, including
  `order_by` keys, is written `Entity::field`. Plain fields are an error
  there, and so is `Entity::field` without joins.
- **Repositories** get the same codegen, so a repository method can join.
  DSL calls in `on` conditions count toward the method's `DslAvailable`
  bounds.
- **Not combinable:** joins with `sql`, or with `get` / `insert` / `update` /
  `delete`.
- **Self-joins (step 7): aliases.** For example:
  `entity = User as employee, left_join = User as manager on manager::id == employee::manager_id`.
  - The macro knows the whole source list, so a qualified field resolves to
    a tuple position (`sources.1.col(..)`). `alias::field` names an aliased
    source, and `Entity::field` names the one source of that entity without
    an alias.
  - An entity that is several unaliased sources is an error asking for
    aliases. An entity that is only joined under aliases is an error listing
    them.
  - Aliases must be unique, and must not be an entity's name.
  - An entity spelled differently from its join (`crate::User` against
    `User`) falls back to the lookup by type.
  - `on!` has no aliases, because it doesn't know the sources. A self-join
    built with the builder uses the closure handles.

## Memory backend

- **Nested-loop join**, building combined rows as the sources' value rows
  concatenated together.
- **Evaluation.** `RowScope` resolves a `ColumnRef` by `(source, name)`.
  Left-join misses are padded with each column's typed `Null`.
- **Ordering** follows Postgres, as for every other backend: a left join
  keeps the base row's order, and then `ORDER BY` applies.

## Conformance

Capability-free cases in `rupa-conformance` (`joins.rs`), run on every
backend (memory, Postgres, MySQL, SQLite, each through every driver):

- inner, left, self-join, and three-way join;
- filter on a joined column;
- order by a joined column with `NULL`s from left-join misses, and limit and
  offset;
- single-row shapes and `exists()` on a join;
- left join decoding to `None`, including an entity with non-null JSON and
  timestamp columns;
- `on!` with JSON paths, a DSL call and `$variables`;
- declared relations in both directions, through `via`, and onto a non-first
  source;
- models over joins (`#[derive(Model)]`);
- `#[query]` joins, and self-joins through aliases in queries and models.

Native RLS is Postgres-only (`Capability::NativeRls`), so joins under RLS are
tested in `rupa-driver-tokio-postgres/tests/rls.rs` instead. That test checks
that each table's policy filters its own rows in a join: a comment by
another tenant on a visible doc stays hidden, and a visible comment on a
hidden doc comes back with `None` for the doc.

Malformed IR is an error, not a panic: a column of a source the statement
doesn't have, or of a source joined after the condition that uses it, is
`RenderError::UnknownSource` / `MemoryError::NoSuchSource`.

## Decisions (2026-10-18)

1. **API shape:** both closures and `on!`.
2. **Up to 10 sources.** The cost is generated code only. Raised to **16**
   on 2026-12-03 (#210): the limit stays a power of two, and if more is ever
   needed the next step is not 32 but nested tuples (a type-level list such
   as `(Src<A, 0>, (Src<B, 1>, (..)))` with recursive impls), which removes
   the limit.
3. **Declared relations are part of this milestone,** so that joins can infer
   their `ON` from the types.
4. **No DTOs.** Those belong to the transport layer, not the repository. What
   is supported instead are merged entities, now `#[derive(Model)]`.

## Build order

1. The IR (`FromClause::Join`), the renderer, and the memory backend.
2. `Src` handles, the join builder, tuple decoding (`JoinPart`, `OffsetRow`),
   and conformance cases.
3. `on!`.
4. `#[column(references)]` and inferred joins.
5. `#[derive(Joined)]`, since replaced by `#[derive(Model)]` (#214).
6. `#[query]` joins.
7. Self-join aliases in `#[query]` and `Joined` (now models).
