//! Derive macros for RUPA. Use them through the `rupa` crate.
//!
//! - `#[derive(Entity)]`: table mapping (`Entity`, `FromRow`), and the
//!   capabilities named in `#[entity(..)]`. No read-by-id or write surface
//!   without them.
//!   `insert` and `update` also make the entity its own whole-row write shape.
//! - `#[derive(Insertable)]`, `#[derive(Updatable)]`: separate write shapes,
//!   one trait impl each. Inserting needs a shape and the entity's `insert`
//!   capability.
//!
//! - `#[derive(EnumValue)]`: an enum without data as a column type, stored
//!   as its variants' labels.
//! - `#[derive(Composite)]`: a struct as a PostgreSQL composite column
//!   type, stored field by field.
//!
//! - `table!`: a typed table snapshot with no row type (`Relation`).
//! - `schema_change!`: a migration written as steps (`PlannedMigration`).
//!
//! Generated code refers to `::rupa`. Every macro takes another root:
//! `#[rupa(crate = path)]` on a derive's item, before `table!`'s marker and
//! before `on!`'s condition; `crate = path` in the arguments of
//! `#[repository]`, `#[query]` and `#[function]`.

use proc_macro::TokenStream;
use syn::{DeriveInput, parse_macro_input};

mod capability;
mod column;
mod composite;
mod dsl;
mod dsl_fn;
mod entity;
mod enum_value;
mod filter;
mod foreign_key;
mod model;
mod on;
mod query;
mod read_model;
mod repository;
mod schema_change;
mod table;

fn run(
    input: TokenStream,
    f: fn(DeriveInput) -> syn::Result<proc_macro2::TokenStream>,
) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    f(input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Maps a struct to a table.
///
/// ```ignore
/// #[derive(Entity)]
/// #[entity(table = "users", schema = "app")]
/// struct User {
///     #[id(generated)] id: i64,
///     email: String,
///     #[column(name = "created", generated)] created_at: DateTime<Utc>,
///     #[column(json)] prefs: Prefs, // the same column as `prefs: Json<Prefs>`
/// }
/// ```
///
/// - `#[entity(table = "..", schema = "..")]`: the table is required, never inferred.
/// - `#[entity(get, insert, update, update_columns, delete)]`: the entity
///   capabilities, each a flag implementing one marker trait on the entity
///   (table below). Without them the entity can be selected, but not
///   fetched by id or written.
/// - `#[id]` / `#[id(generated)]`: the id field. Several `#[id]` fields (up
///   to four) make a composite key, `Entity::Id = (A, B, ..)` in field order;
///   a composite key is never generated.
/// - `#[entity(unique_keys(..))]`: every unique key besides the primary key.
/// - `#[entity(foreign_key(fields = (a, b), references = E, relation = name))]`:
///   a foreign key of several fields onto `E`'s composite key, checked part by
///   part against `E::Id`, with a declared relation for joins. A foreign key
///   of one field is `#[column(references = E)]`.
/// - `#[column(name = "..")]`: column name (defaults to the field name).
/// - `#[column(json)]`: a JSON column holding a `Serialize + DeserializeOwned`
///   field, the same column as a field of type `Json<T>`. Every other field
///   must be of a column type, one that implements `ScalarColumn`.
/// - `#[column(scalar)]`: a scalar column, whatever the type says.
/// - `#[column(generated)]`: the database supplies the value; skipped by
///   entity-level inserts and updates.
///
/// Each entity capability and each write-shape derive has one meaning:
///
/// | declared | means |
/// |---|---|
/// | `#[entity(get)]` (`CanGet`) | rows may be fetched by id: `get::<E>(&id)`, `#[query(get)]` |
/// | `#[entity(insert)]` (`CanInsert`) | the table may be inserted into, through any `Insertable<E>` shape: `insert::<E>()`, upserts, `#[query(insert)]`, `#[query(upsert)]`; and `E` is an insert shape for itself: whole rows, id included unless generated |
/// | `#[entity(update)]` | `E` is an update shape for itself: whole rows written back by id (`update::<E>().one(&row)`, `#[query(update)]`) |
/// | `#[entity(update_columns)]` (`CanUpdateColumns`) | columns may be set without a shape: `update::<E>().set(..)` / `.set_expr(..)`, an upsert's `do_update` / `do_update_set` |
/// | `#[entity(delete)]` (`CanDelete`) | rows may be deleted: by id, by entity value or filtered; `#[query(delete)]` |
/// | `#[derive(Insertable)]` + `#[insertable(entity = E)]` | the struct is an insert shape for `E` |
/// | `#[derive(Updatable)]` + `#[updatable(entity = E)]` | the struct is a patch for `E`: by its `#[id]` fields, or applied to a filter |
///
/// `#[derive(Insertable)]` or `#[derive(Updatable)]` on the entity itself is
/// refused: its own shapes are the `insert` and `update` flags.
///
/// Inserting needs both a shape and `insert`. Updating through a shape
/// (`update::<E>().one(&patch)`, `.apply(&patch)`, `#[query(update)]`) needs
/// only the shape: declaring it is the opt-in to the columns it writes.
#[proc_macro_derive(Entity, attributes(entity, id, column, rupa))]
pub fn derive_entity(input: TokenStream) -> TokenStream {
    run(input, entity::derive)
}

/// An insert shape. On a struct with `#[insertable(entity = E)]`:
/// `impl Insertable<E> for Self`, checking that each field exists on `E` with
/// the same type, and that every non-nullable, non-generated field of `E` is
/// present. An entity is not derived: `#[entity(insert)]` makes it an insert
/// shape for itself (the whole row, generated columns skipped).
///
/// A field may borrow what it writes, so the struct may take lifetimes:
/// `&'a T` or `Cow<'a, T>` for a `T` field, `&'a str` or `Cow<'a, str>` for
/// `String`, and `Option<&'a T>` (or `&'a str`) for a nullable one. A field
/// for bytes, `Vec<u8>` or `bytes::Bytes` in the entity, is either of them,
/// a reference to one, `&'a [u8]` or `Cow<'a, [u8]>`, or an `Option` of any
/// for a nullable one. Values are lent to the statement, not copied.
///
/// The struct may take type and const parameters too. A field whose type
/// mentions one is bounded to match the entity field of its name, in any
/// of the forms above: `struct NewUser<E> { email: E, .. }` is an insert
/// shape of `User` as `NewUser<String>`, `NewUser<&str>` or
/// `NewUser<Cow<str>>`, and `NewUser<i64>` fails to compile where it is
/// used, at the field. A repository method takes such a shape at a
/// concrete type, built once like any other.
///
/// `#[insertable(entity = User, from)]` also converts from the entity: a
/// shape with one lifetime gets `From<&'a User>`, each field borrowed from
/// the entity's (`&'a str` from a `String`, `Option<&'a str>` from an
/// `Option<String>`, `Cow::Borrowed`) or copied; a shape without lifetimes
/// gets `From<User>`, each field moved, also from `Vec<u8>` to `Bytes` or
/// back (a generic field converted with `Into`).
///
/// A shape does not make the table writable: inserting through it also needs
/// `#[entity(insert)]` on `E`.
#[proc_macro_derive(Insertable, attributes(insertable, id, column, rupa))]
pub fn derive_insertable(input: TokenStream) -> TokenStream {
    run(input, capability::insertable)
}

/// An update shape. On a patch struct with `#[updatable(entity = E)]`:
/// `impl Updatable<E> for Self`. Patch fields are `Option<_>` (`None` =
/// unchanged); an `#[id]` field makes the patch target one row, without one
/// it applies to a filter. An entity is not derived: `#[entity(update)]`
/// makes it an update shape for itself (the whole row written back by id).
///
/// Fields may borrow, as for `Insertable`: `Option<&'a str>` sets a `String`
/// column, `Option<Option<&'a str>>` sets or clears an `Option<String>` one,
/// and an `#[id]` field may borrow its id too (`&'a str` for a `String`
/// id). Type and const parameters are accepted as for `Insertable`, a
/// patch field's `Option` inner type bounded to match.
///
/// `#[updatable(entity = User, from)]` converts from the entity as for
/// `Insertable`, every patch field `Some`: the whole row written back.
///
/// Updating through a shape needs no entity capability; setting columns
/// without one (`set`, `set_expr`) needs `#[entity(update_columns)]`.
#[proc_macro_derive(Updatable, attributes(updatable, id, column, rupa))]
pub fn derive_updatable(input: TokenStream) -> TokenStream {
    run(input, capability::updatable)
}

/// A sans-IO query from a declared signature: `fn f(args) -> R;` becomes
/// `fn f(args) -> Query<R>`.
///
/// ```ignore
/// #[query(filter = email == $email)]
/// fn by_email(email: &str) -> Option<User>;
///
/// #[query(filter = active == $active && prefs.theme == $theme,
///         order_by = created_at desc, limit = 50)]
/// fn active_by_theme(active: bool, theme: &str) -> Vec<User>;
///
/// #[query(sql = "SELECT .. FROM users WHERE email = $email")]
/// fn raw_by_email(email: &str) -> Vec<User>;
/// ```
///
/// Without `entity = Type`, the rows are the return type's: an entity, or
/// a `#[derive(Model)]` struct, whose joins and aggregates the query reads
/// as `select::<Model>()` does. The qualifier of `path::column` is read by
/// its spelling, as Rust spells fields and types:
///
/// - **every segment in lower case** (or starting with `_`): a walk
///   through the model's handles, one joined field or alias per step
///   (`customer::manager::name`), lowered to field accesses that rustc
///   checks;
/// - **anything else**, a segment that starts with a capital, `crate::`,
///   `self::`, `super::` or a leading `::`: a type, naming a table, the base
///   or a global join without an alias, found by type (`Order::placed`,
///   `crate::schema::Order::placed`; also a column the model has no field
///   for; on an entity's rows, the entity's own `User::email`).
///
/// A table spelled in lower case, or a field in upper case, is read the
/// other way, and rustc reports the field or the type it can't find.
/// `having` takes the model's aggregate fields:
///
/// ```ignore
/// #[query(filter = customer::manager::name == $boss, order_by = when desc)]
/// fn under(boss: &str) -> Vec<Summary>;
///
/// #[query(filter = Order::reviewed_by is_null && Line::qty > 1)]
/// fn unreviewed() -> Vec<Summary>;
///
/// #[query(having = lines > 2, order_by = lines desc)]
/// fn busy() -> Vec<OrderTotals>;
/// ```
///
/// A function returning `impl Iterator` or `impl Stream` streams: its
/// result is `Query<impl Iterator<Item = ..>>` (or `Stream`), and
/// `.execute(&tx)` reads it as the caller goes. The entity is the item
/// type; `Vec<T>` items are batches sized by `batches = $param` (a
/// `NonZeroUsize` argument) or `batches = n`, and `Batch<N, T>` items
/// batches of `N`:
///
/// ```ignore
/// #[query(filter = active == true, order_by = id)]
/// fn active() -> impl Iterator<Item = User>;
///
/// #[query(order_by = id, batches = $size)]
/// fn in_batches(size: NonZeroUsize) -> impl Stream<Item = Vec<User>>;
///
/// #[query(order_by = id)]
/// fn in_pairs() -> impl Iterator<Item = Batch<2, User>>;
/// ```
///
/// A query function runs nothing, so it has no result to open: unlike a
/// repository method, it can't return `Result<impl Iterator, E>` or
/// `Result<impl Stream, E>`.
///
/// Generated code refers to `::rupa` (the facade crate); `crate = path` in
/// the attribute names another root, e.g. `#[query(crate = rupa::core, ..)]`.
/// In a repository, set it on `#[repository]` instead.
#[proc_macro_attribute]
pub fn query(attr: TokenStream, item: TokenStream) -> TokenStream {
    query::query_fn(attr.into(), item.into())
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// A repository trait, and one repository type over any connection.
///
/// ```ignore
/// #[repository]
/// pub trait UserRepository: Send + Sync {
///     #[query(filter = email == $email)]
///     async fn by_email(&self, email: &str) -> Result<Option<User>, rupa::DatabaseError>;
///
///     #[query(filter = active == $active, order_by = id)]
///     async fn active(&self, active: bool) -> Result<Vec<User>, rupa::DatabaseError>;
/// }
///
/// let users = UserRepositoryRepo::new(&pool);
/// let tx = users.open_tx(None).await?;   // the same repository, in a transaction
/// tx.by_email("ada@x").await?;
/// tx.commit().await?;
/// ```
///
/// Every repository trait is dyn-compatible: in the trait, an `async fn`
/// returns a `RepoFuture<'rupa, Result<R, E>>` (every elided input lifetime
/// becomes `'rupa`), so it works as `Arc<dyn Trait>`. `{Trait}Repo<C>` has
/// inherent methods of the same names returning unboxed futures, so calls on
/// a concrete repository don't box. Query methods can't be named like the
/// repository type's own methods (`new`, `connection`, `into_connection`,
/// `tx`, `open_tx`, `commit`, `rollback`).
///
/// A plain `fn` returning `impl Iterator<Item = Result<T, E>>` (sync
/// repositories) or `impl Stream<Item = Result<T, E>>` (async ones) streams
/// its rows, borrowing the connection; in the trait it returns a boxed
/// `RepoIter` or `RepoStream` borrowing `'rupa`, which every input lifetime
/// becomes, as for an `async fn`, so a mock's iterator may borrow its
/// arguments. Connections, transactions and pools stream:
/// on a pool the stream checks a connection out on its first read, and a
/// stream holds its pool connection until it's dropped. Through the trait,
/// a connection that can't lend its portal (`Blocking`, or a sync
/// connection under an async repository) yields one
/// `TxError::CannotStream`.
///
/// A streamed method can open its result before it is read: it sends the
/// statement and reads the first row, which is decoded then and yielded
/// first (a decode error stays an item). An empty result is an empty
/// iterator or stream.
///
/// - A sync repository's `fn` returning `Result<impl Iterator<Item =
///   Result<T, E>>, O>` opens it when called: an error opening the result
///   (a statement error, `Busy`, a pool checkout) is its `Err`. In the
///   trait it returns `Result<RepoIter<'rupa, ..>, O>`.
/// - An async repository's `async fn` returning `Result<impl Stream<Item =
///   Result<T, E>>, O>` opens it when awaited, with the error opening it
///   the `.await`'s `Err`. In the trait it returns `RepoFuture<'rupa,
///   Result<RepoStream<'rupa, ..>, O>>`.
/// - An async repository's `async fn` returning a bare `impl Stream<Item =
///   Result<T, E>>` opens it when awaited too; with no `Result` to carry
///   it, the error opening the result is the stream's only item. In the
///   trait it returns `RepoFuture<'rupa, RepoStream<'rupa, ..>>`.
///
/// An async repository never returns an `impl Iterator`, which would block
/// while it reads, and a plain `fn` can't return `Result<impl Stream, O>`:
/// opening a stream awaits its first row.
///
/// ```ignore
/// #[repository]
/// pub trait UserRows: Send + Sync {
///     #[query(order_by = id)]
///     fn each(&self) -> impl Stream<Item = Result<User, rupa::DatabaseError>>;
///
///     #[query(order_by = id)]
///     async fn opened(
///         &self,
///     ) -> Result<impl Stream<Item = Result<User, rupa::DatabaseError>>, rupa::DatabaseError>;
///
///     #[query(order_by = id)]
///     async fn opened_inline(&self) -> impl Stream<Item = Result<User, rupa::DatabaseError>>;
/// }
///
/// let users: Vec<User> = UserRowsRepo::new(&pool).each().try_collect().await?;
/// let rows = UserRowsRepo::new(&pool).opened().await?;
/// let rows = UserRowsRepo::new(&pool).opened_inline().await;
///
/// #[repository]
/// pub trait SyncUserRows {
///     #[query(order_by = id)]
///     fn opened(
///         &self,
///     ) -> Result<impl Iterator<Item = Result<User, rupa::DatabaseError>>, rupa::DatabaseError>;
/// }
///
/// let rows = SyncUserRowsRepo::new(&tx).opened()?;
/// ```
///
/// On an `impl Trait for Type` block, `#[repository]` turns each `async fn`
/// into the trait's `RepoFuture` signature, and each `fn` returning
/// `impl Iterator` or `impl Stream` into its `RepoIter` or `RepoStream` (in
/// a `Result` for a `Result<impl Iterator, O>`, and in a `RepoFuture` for an
/// `async fn`), for hand-written implementations and mocks:
///
/// ```ignore
/// #[repository]
/// impl UserRepository for FakeUsers {
///     async fn by_email(&self, email: &str) -> Result<Option<User>, rupa::DatabaseError> {
///         Ok(self.0.iter().find(|u| u.email == email).cloned())
///     }
/// }
/// ```
///
/// The only option is `crate = path`, the root generated code names. See
/// the `rupa_macros::repository` module docs for the rules on receivers,
/// sync and async repositories and errors.
///
/// Keep the trait so code using it still resolves; only the
/// macro's own error is reported.
#[proc_macro_attribute]
pub fn repository(attr: TokenStream, item: TokenStream) -> TokenStream {
    let item: proc_macro2::TokenStream = item.into();
    repository::repository(attr.into(), item.clone())
        .unwrap_or_else(|e| {
            let mut out = e.into_compile_error();
            out.extend(repository::strip_query_attrs(item));
            out
        })
        .into()
}

/// A reusable filter: a struct of criteria, each adding a condition. A plain
/// field is required and always adds it; an `Option` field adds it only when
/// it is `Some`.
///
/// ```ignore
/// #[derive(Filter)]
/// #[filter(entity = Book)]
/// struct BookFilter {
///     #[filter(eq = Book::shelf_id)] shelf: i64,                 // required
///     #[filter(eq = Book::author_id)] author: Option<i64>,
///     #[filter(ilike = title)] title: Option<String>,             // a field of `Book`
///     #[filter(gte = published)] published_from: Option<NaiveDate>,
///     #[filter(is_in = status)] statuses: Option<Vec<Status>>,    // empty: left out
///     #[filter(is_in = tag, empty = match_none)] tags: Option<Vec<String>>, // empty: no row
///     #[filter(is_null = retired_at)] retired: Option<bool>,      // `false`: IS NOT NULL
///     #[filter(with = by_decade)] decade: Option<i32>,            // fn(&i32) -> condition
///     #[filter(flatten)] dates: DateRange,                        // another filter
/// }
///
/// select::<Book>().filter(&filter).all();
/// ```
///
/// - `#[filter(entity = Type)]` names the entity. Every field names its
///   operator: `eq`, `ne`, `lt`, `lte`, `gt`, `gte`, `like`, `ilike`,
///   `is_in` (with `empty = absent`, the default, or `empty = match_none`),
///   `is_null` (an `Option<bool>`), `with = path::to::fn` or `flatten`.
///   The value's type must match its column's; a borrowed field (`&'a str`,
///   `Cow<'a, str>`, `&'a T`) compares as what it borrows, so the filter may
///   take lifetimes. A compared field may also mention a type or const
///   parameter: it is bounded to compare with its column (`ByEmail<&str>`
///   and `ByEmail<String>` both fit a `String` column) and compares a clone
///   of its value. `with` and `flatten` fields take the bounds the struct
///   declares.
/// - The conditions of the set fields are ANDed; a filter with none set is
///   no condition (`TRUE`).
/// - It implements `Filter` and `IntoExpr<bool>` (as does `&Self`), so it
///   composes with other conditions and goes into `filter(&f)` and
///   `#[query(filter = $f && ..)]`.
/// - A field of another entity (`eq = Author::name`) needs that entity
///   joined: the filter then implements only `JoinFilter`, which joined
///   builders take with `filter_by(&f)` and joined `#[query]`s with
///   `filter = $f`. Every filter implements `JoinFilter`.
#[proc_macro_derive(Filter, attributes(filter, rupa))]
pub fn derive_filter(input: TokenStream) -> TokenStream {
    run(input, filter::derive)
}

/// Stores an enum without data as a column of labels: an enum type on
/// PostgreSQL, `ENUM(..)` on MySQL and `VARCHAR(256)` on SQLite.
///
/// ```ignore
/// #[derive(EnumValue, Debug, Clone, Copy, PartialEq, Eq, Hash)]
/// #[enum_value(schema = "sales", name = "order_status", rename_all = "kebab-case")]
/// pub enum OrderStatus {
///     New,
///     InProgress,                         // `in-progress`
///     #[enum_value(rename = "on hold")]
///     Paused,
/// }
///
/// select::<Order>().filter(Order::STATUS.eq(OrderStatus::Paused)).all();
/// ```
///
/// - `name = ".."` is the PostgreSQL type, and `schema = ".."` the schema it
///   is in; without one, the search path finds it. The type must exist.
///   Without a `name`, a PostgreSQL column is `text`. MySQL and SQLite ignore
///   both.
/// - A label is the variant's name as written. `rename_all = ".."` puts every
///   name in one of serde's casings: `lowercase`, `UPPERCASE`, `PascalCase`,
///   `camelCase`, `snake_case`, `SCREAMING_SNAKE_CASE`, `kebab-case` or
///   `SCREAMING-KEBAB-CASE`. `#[enum_value(rename = "..")]` on a variant is
///   its label exactly, whatever `rename_all` says.
/// - Labels must differ; a variant has no fields.
/// - It implements `EnumValue`, `ScalarColumn`, `Comparable` and `FromRow`,
///   so the enum is a column type: in an entity, as an id, in filters, `in_`
///   and `set`, as a selected column, and as an argument of a repository
///   method. It is not `Ordered`: engines order enums differently, so `lt`,
///   `le`, `gt`, `ge`, `min` and `max` don't compile on one.
/// - An enum a field stores as JSON needs no derive but serde's; mark the
///   field `#[column(json)]`.
#[proc_macro_derive(EnumValue, attributes(enum_value, rupa))]
pub fn derive_enum_value(input: TokenStream) -> TokenStream {
    run(input, enum_value::derive)
}

/// Stores a struct as a PostgreSQL composite type, field by field. Only
/// PostgreSQL has composite types; plans refuse such a column elsewhere.
///
/// ```ignore
/// #[derive(Composite, Debug, Clone, PartialEq)]
/// #[composite(schema = "sales", name = "address")]
/// pub struct Address {
///     pub street: Option<String>,
///     #[composite(rename = "zip code")]
///     pub zip: Option<String>,
///     pub status: Option<OrderStatus>,
/// }
///
/// select::<Order>().filter(Order::SHIP_TO.eq(address)).all();
/// ```
///
/// - `name = ".."` is the PostgreSQL type, and `schema = ".."` the schema it
///   is in; without one, the search path finds it. The type must exist, with
///   the same fields in the same order: a database that has others is a typed
///   error when a value is written or read, never a value in the wrong field.
/// - A field's name in the type is its name as written, or what
///   `#[composite(rename = "..")]` on it says. Names must differ.
/// - Every field is an `Option` of a column type, since PostgreSQL cannot
///   make a field of a composite `NOT NULL`. An enum and another composite
///   are column types too.
/// - It implements `Composite`, `ScalarColumn`, `Comparable` and `FromRow`,
///   so the struct is a column type: in an entity, as an id, in `eq`, `ne`,
///   `in_`, `not_in` and `set`, as a selected column, and as an argument of a
///   repository method. Two `NULL` fields are equal in a comparison, as
///   PostgreSQL compares composite values. It is not `Ordered`.
#[proc_macro_derive(Composite, attributes(composite, rupa))]
pub fn derive_composite(input: TokenStream) -> TokenStream {
    run(input, composite::derive)
}

/// What a query reads: a struct of columns of a base table, columns of
/// tables joined for it, and whole entities or nested models joined to one
/// of its fields, read in one `SELECT`.
///
/// ```ignore
/// #[derive(Model)]
/// #[model(entity = Order, left_join = Coupon)]     // global join: a source, not a field
/// struct OrderSummary {
///     id: i64,                                     // Order's `id` column, by name
///     #[from(placed_at)] placed: Timestamp,        // Order's `placed_at`, renamed
///     #[from(Coupon::code)] coupon: Option<String>,// a column of a global join
///     #[inner_join] customer: CustomerBrief,       // a nested model, by the declared relation
///     #[left_join(via = Order::reviewer)]
///     reviewer: Option<User>,                      // a whole entity; a left join is an `Option`
/// }
///
/// let rows = select::<OrderSummary>()
///     .filter(|o| o.customer.name.eq("Ada"))
///     .all()
///     .execute(&db)?;
/// ```
///
/// - `#[model(entity = Base)]` names the table the rows come from: an
///   `Entity` or a `rupa::table!` marker. `inner_join = Table [as alias]
///   [via Entity::relation | on <condition>]` and `left_join = ..` join
///   further tables, as `#[query]` does; they bring columns into reach of
///   `#[from(..)]` and never become fields. An alias makes a handle field
///   of that name, which `#[from(alias::column)]` reads.
/// - A field without an attribute is the base's column of the same name,
///   `#[from(column)]` another of its columns. `#[from(Table::column)]`
///   reads a column of the base or a global join, found by type;
///   `source = N` picks one of a table joined twice. A column of a
///   left-joined table is an `Option`.
/// - `#[inner_join]` and `#[left_join]` fill the field with a whole entity
///   or a nested model joined to the base or a global join, through the
///   one declared relation, `via = Entity::relation`, or `on = <condition>`.
///   The join is to-one: the earlier table holds the reference, so a field
///   is one row, and a self-relation (`via = User::manager`) has one
///   direction. A
///   left-joined field is an `Option`: `None` when the join finds no match,
///   or when a table the nested model joins inner is missing.
/// - `#[count]` (every row), `#[count(column)]`, `#[count_distinct(..)]`,
///   `#[sum(..)]`, `#[avg(..)]`, `#[min(..)]` and `#[max(..)]` are
///   aggregates, over a column named as in `#[from(..)]`; the field has the
///   aggregate's type (`i64` for a count, an `Option` for the others). A
///   model with one yields a row per group: grouped by the primary key of
///   every table its other fields read (the base and the joined fields), so
///   the aggregates run over the rows a global join adds:
///
///   ```ignore
///   #[derive(Model)]
///   #[model(entity = Order, left_join = Line)]
///   struct OrderTotals {
///       id: i64,
///       #[count(Line::id)] lines: i64,
///       #[sum(Line::qty)] items: Option<i64>,
///   }
///   ```
///
///   `#[group_by(column)]` reads a column and groups by it; with one, the
///   model groups by its `#[group_by]` fields only.
/// - A join condition (`on`) reads a plain field as a column of the base,
///   a path that starts with an alias (a global join's, or a joined
///   field's name) through the model's handles (`boss::id`), and another
///   path as a table among the base and the global joins, found by type
///   (`Order::id`). It takes no `$param` and no aggregate:
///
///   ```ignore
///   #[derive(Model)]
///   #[model(entity = Order, inner_join = User as buyer on buyer::id == user_id)]
///   struct Bought {
///       id: i64,
///       #[from(buyer::name)] buyer_name: String,
///       #[left_join(on = boss::id == reviewer)] boss: Option<Brief>,
///   }
///   ```
///   A condition reads the sources joined up to its own: a table or an
///   alias joined later fails to compile. A joined field's condition that
///   walks into the field's own nested joins (`boss::manager::id` in
///   `boss`'s) reads a source joined after it, and fails at run time,
///   before the query reaches the database, with
///   `RenderError::UnknownSource`.
/// - `#[loaded]` fills a `Vec<M>` with the rows of an entity or model `M`
///   that refer to the row (to-many), or an `Option<M>` with the one that
///   does (a reverse to-one; more than one fails with
///   `LoadError::TooManyChildren`). They are read by one more statement
///   per field, after the rows: `WHERE fk IN (..)` over the distinct keys
///   of the rows read (a row-value `IN` for a composite key), in chunks
///   under the dialect's parameter limit. Outside a transaction a driver's
///   connection runs them all in one read-only snapshot, so every load
///   sees the database as the rows did; `#[model(snapshot = false)]`,
///   `#[query(snapshot = false)]` or `.snapshot(false)` turn that off (the
///   query's choice wins), and inside a transaction they run in it. A pool
///   runs them on one connection. `M`'s own `#[loaded]` fields
///   load the same way, a level at a time. Arguments: `via =
///   Child::relation` when `M` refers to the base more than one way,
///   `filter = <condition>` over `M`'s fields (no `$param`), `order_by =
///   key [asc|desc]` (repeatable) and `limit = n`, at most `n` rows per
///   parent, kept as the rows are read. The rows come in order of the
///   relation's key, then `order_by`, then their own key; a row without
///   any gets an empty `Vec`. Paging applies to the base rows. A model with
///   `#[loaded]` fields can't be streamed yet, nor nested in a joined
///   field:
///
///   ```ignore
///   #[derive(Model)]
///   #[model(entity = User)]
///   struct Author {
///       id: i64,
///       name: String,
///       #[loaded(order_by = id desc, limit = 3)]
///       latest: Vec<Post>,
///       #[loaded]
///       profile: Option<Profile>,
///   }
///   ```
/// - `select::<Model>()` returns a `ModelSelect`, whose `filter`, `having`
///   and `order_by` closures receive the model's handles: `o.when`,
///   `o.customer.name`, an alias's `o.order.id`, an aggregate's `o.lines`.
///   `filter` refuses an aggregate; `having` takes it.
///
/// Every name resolves through the types: a misspelled column is rustc's
/// `no field` error, a field of the wrong type a type mismatch, a missing
/// or ambiguous relation an unsatisfied `JoinTo`, an aggregate field of
/// another type than the aggregate's a type mismatch. A `#[left_join]`
/// field that is not an `Option` is refused.
///
/// A model may take type parameters (not lifetimes: it owns what it
/// decodes). A column or `#[from]` field of a parameter's type reads as
/// any type its column decodes into: its own, or an `Option` of it. A
/// joined or `#[loaded]` field of one is any part, entity or model, whose
/// table the struct declares (`where W: Part<Base = Writer>`); a generic
/// `#[loaded]` child's `filter` and `order_by` read that table's columns.
/// An aggregate field has its aggregate's type and is never generic. The
/// handles struct takes the same parameters, and a type that doesn't fit
/// fails where the model is used, on the field:
///
/// ```ignore
/// #[derive(Model)]
/// #[model(entity = Article)]
/// struct Credited<T, W: Part<Base = Writer>> {
///     title: T,
///     #[inner_join(via = Article::writer)]
///     writer: W,
/// }
///
/// select::<Credited<String, Pen>>();
/// ```
/// A plain field neither grouped nor determined by a grouped key (beside a
/// `#[group_by]` field) is refused when the query runs, as
/// `SourceError::UngroupedColumn`.
#[proc_macro_derive(
    Model,
    attributes(
        model,
        from,
        group_by,
        count,
        count_distinct,
        sum,
        avg,
        min,
        max,
        inner_join,
        left_join,
        loaded,
        rupa
    )
)]
pub fn derive_model(input: TokenStream) -> TokenStream {
    run(input, read_model::derive)
}

/// A join condition: `on!(Order::user_id == User::id)`.
///
/// ```ignore
/// select::<User>()
///     .left_join_on::<Order>(on!(Order::user_id == User::id))
///     .filter(on!(Order::total > $min && User::active))
/// ```
///
/// The grammar is `#[query(filter = ..)]`'s, with fields written
/// `Entity::field` (`Entity::field.key` for JSON paths). It expands to a
/// closure over the join's source handles; each entity must be a source
/// exactly once. `$name` binds a variable in scope. A leading
/// `#[rupa(crate = path)]` names the crate root generated code uses, as on
/// the derives: `on!(#[rupa(crate = rupa::core)] Order::user_id == User::id)`.
#[proc_macro]
pub fn on(input: TokenStream) -> TokenStream {
    on::on(input.into())
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// A typed table snapshot with no row type: a unit marker implementing
/// `Relation`, and one typed column handle constant per field, built exactly
/// as `#[derive(Entity)]` builds them.
///
/// ```ignore
/// rupa::table!(Accounts = "accounts" {
///     #[id] id: i64,
///     nick: Option<VarChar<64>>,
///     #[column(json)] prefs: Prefs,
/// });
///
/// update::<Accounts>().set(Accounts::NICK, &None).filter(Accounts::ID.gt(10))
/// ```
///
/// The grammar is `[#[doc]]* [vis] Marker = ["schema" .] "table" [as Row] { field, .. }`,
/// where a field is `[attribute]* name: Type` and the attributes are the
/// derive's `#[id]`, `#[id(generated)]` and `#[column(name, scalar, json,
/// generated, references)]`, parsed by the same code. More than one `#[id]`
/// declares a composite key. `relation = ..` is refused without `as Row`.
/// Handle constants are the upper-cased field names (`Accounts::NICK`). A
/// `#[rupa(crate = path)]` before the marker names the crate root generated
/// code uses, as on the derives.
///
/// The marker has the `insert`, `update_columns` and `delete` capabilities:
/// `update::<Accounts>()` and `delete::<Accounts>()` write through `set`
/// calls and filters, and `#[derive(Insertable)]` input structs can target
/// it. It has no row to read, so selects, `get`,
/// `update(..).one(..)` and `delete(..).one(..)` need an `Entity`. A
/// `references` target must have exactly one id of the field's SQL type.
///
/// With `as Row` the macro instead emits a struct `Row` with the fields (at
/// the table's visibility), the `Entity` derive with every capability,
/// so the row is its own whole-row insert and update shape, and
/// `type Marker = Row;`: one type, with selects,
/// `get` and keyed writes. Use it to read rows in a data-shifting migration;
/// plain snapshots stay a zero-sized marker. It needs at least one `#[id]`;
/// several make a composite key, as on the derive. `references` accepts a
/// target of any form, a derived entity, a plain marker or a row.
#[proc_macro]
pub fn table(input: TokenStream) -> TokenStream {
    table::table(input.into())
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// A migration written as steps: the whole of one migration file.
///
/// ```ignore
/// //! Create the tags table.
/// use rupa::VarChar;
///
/// rupa::schema_change! {
///     pub CreateTags;
///
///     up {
///         /// Labels attached to notes.
///         #[derive(serde::Serialize)]
///         create_table "tags" {
///             #[id(generated)] id: i64,
///             #[column(references = "notes"."id", on_delete = cascade)] note_id: i64,
///             #[comment = "Shown in lists"] label: VarChar<64>,
///         }
///         create_unique_index "tags_note_label" on "tags" (note_id, label);
///         alter_table "notes" {
///             add slug: Option<String>;
///             rename body to content;
///         }
///     }
///
///     down { drop_table "tags"; }
/// }
/// ```
///
/// It expands to the struct, which is a `PlannedMigration`: each step is one
/// call of a `Plan` builder, so a plan written by hand has the same checksum.
/// Without `down` the migration can't be reverted. `rupa-build` reads the
/// same file, so the entities it generates follow without a build of the
/// migration.
///
/// The steps, each ended with `;` or a block:
///
/// | Step | |
/// |---|---|
/// | `create_table "t" { .. }`, `drop_table "t"`, `rename_table "t" to "u"` | columns as the fields of `table!` |
/// | `alter_table "t" { add c: T; rename c to d; drop c; }` | |
/// | `create_index "i" on "t" (c, d)`, `create_unique_index ..`, `drop_index "i" on "t"` | |
/// | `add_unique "u" on "t" (c, d)` | a unique constraint |
/// | `create_type "t" enum E { A, B }`, `create_type "t" struct S { f: Option<T> }` | `E` and `S` are types of later steps |
/// | `alter_type "t" { .. }`, `rename_type enum "t" to "u"`, `drop_type enum "t"` | |
/// | `sql ".."` | |
/// | `transaction { .. }` | the steps commit together; those outside a block form transactions of their own |
///
/// A name in quotes may have a schema: `"app"."tags"`. A column's type is a
/// Rust type rupa knows by its name (an alias doesn't compile), an enum or
/// struct the migration created before, or a type the database has:
/// `type "order_status"`, `set "order_status"`.
///
/// Columns take `#[id]`, `#[id(generated)]`, `#[comment = ".."]` and
/// `#[column(name, json, default, references, on_delete)]`. All other
/// attributes and doc comments, on tables, columns and types, go to the
/// entities and types generated from the schema, where their paths resolve;
/// `#[entity(..)]` takes the table's capabilities. They are
/// `ENTITY_ATTRIBUTES` on the struct and no part of the checksum. A doc
/// comment on any other step, `alter_table` among them, is about the step
/// and goes nowhere.
///
/// `#[rupa(crate = path)]` before the name takes another crate root.
#[proc_macro]
pub fn schema_change(input: TokenStream) -> TokenStream {
    schema_change::expand(input.into())
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// A dialect-aware DSL function; use as `#[rupa::dsl::function]`.
/// See the `dsl_fn` module docs for the generated items.
#[proc_macro_attribute]
pub fn function(attr: TokenStream, item: TokenStream) -> TokenStream {
    dsl_fn::function(attr.into(), item.into())
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}
