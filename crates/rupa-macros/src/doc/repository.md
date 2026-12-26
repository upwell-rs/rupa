A repository trait, and one repository type over any connection.

```ignore
#[repository]
pub trait UserRepository: Send + Sync {
    #[query(filter = email == $email)]
    async fn by_email(&self, email: &str) -> Result<Option<User>, rupa::DatabaseError>;

    #[query(filter = active == $active, order_by = id)]
    async fn active(&self, active: bool) -> Result<Vec<User>, rupa::DatabaseError>;
}

let users = UserRepositoryRepo::new(&pool);
let tx = users.open_tx(None).await?;   // the same repository, in a transaction
tx.by_email("ada@x").await?;
tx.commit().await?;
```

Every repository trait is dyn-compatible: in the trait, an `async fn`
returns a `RepoFuture<'rupa, Result<R, E>>` (every elided input lifetime
becomes `'rupa`), so it works as `Arc<dyn Trait>`. `{Trait}Repo<C>` has
inherent methods of the same names returning unboxed futures, so calls on
a concrete repository don't box. Query methods can't be named like the
repository type's own methods (`new`, `connection`, `into_connection`,
`tx`, `open_tx`, `commit`, `rollback`).

A method with `insert` or `update` writes its one parameter, a value or,
for `insert`, several (`&[V]` or `Vec<V>`). A `#[derive(Model)]` struct
that writes nested rows needs no option of its own: the method writes all
its rows or none, in a transaction, or a savepoint inside one. What the
method returns says what it gives back:

| Method | A model with nested rows | Any other shape |
|---|---|---|
| `insert` -> `u64` or `bool` | how many of the models' own rows were inserted, or whether any was | the same |
| `insert` -> the entity's id | the id of the model's own row | the id of the row |
| `insert` -> `Vec` of ids, for several | the ids, in the order given | the same |
| `insert, returning` | the model read back: `M`, or `Vec<M>` for several | the stored row(s) of the entity |
| `update` -> `u64` or `bool` | refused | how many rows were matched, or whether any was, for one value or several |
| `update` -> `()` | the write; a missing row is `NotFound` | refused |
| `update, returning` | the model read back: `M`, or `Vec<M>` for several | refused |

Several values are written together or not at all.

An id that is itself a `u64` can't be asked for: a `u64` always counts
rows.

```ignore
#[repository]
pub trait Orders: Send + Sync {
    #[query(insert)]
    async fn add(&self, order: &OrderEdit) -> Result<i64, rupa::DatabaseError>;

    #[query(insert, returning)]
    async fn create(&self, order: &OrderEdit) -> Result<OrderEdit, rupa::DatabaseError>;

    #[query(update)]
    async fn save(&self, order: &OrderEdit) -> Result<(), rupa::DatabaseError>;

    #[query(update)]
    async fn save_all(&self, orders: &[OrderEdit]) -> Result<(), rupa::DatabaseError>;
}
```

A plain `fn` returning `impl Iterator<Item = Result<T, E>>` (sync
repositories) or `impl Stream<Item = Result<T, E>>` (async ones) streams
its rows, borrowing the connection; in the trait it returns a boxed
`RepoIter` or `RepoStream` borrowing `'rupa`, which every input lifetime
becomes, as for an `async fn`, so a mock's iterator may borrow its
arguments. Connections, transactions and pools stream:
on a pool the stream checks a connection out on its first read, and a
stream holds its pool connection until it's dropped. Through the trait,
a connection that can't lend its portal (`Blocking`, or a sync
connection under an async repository) yields one
`TxError::CannotStream`.

A streamed method can open its result before it is read: it sends the
statement and reads the first row, which is decoded then and yielded
first (a decode error stays an item). An empty result is an empty
iterator or stream.

- A sync repository's `fn` returning `Result<impl Iterator<Item =
  Result<T, E>>, O>` opens it when called: an error opening the result
  (a statement error, `Busy`, a pool checkout) is its `Err`. In the
  trait it returns `Result<RepoIter<'rupa, ..>, O>`.
- An async repository's `async fn` returning `Result<impl Stream<Item =
  Result<T, E>>, O>` opens it when awaited, with the error opening it
  the `.await`'s `Err`. In the trait it returns `RepoFuture<'rupa,
  Result<RepoStream<'rupa, ..>, O>>`.
- An async repository's `async fn` returning a bare `impl Stream<Item =
  Result<T, E>>` opens it when awaited too; with no `Result` to carry
  it, the error opening the result is the stream's only item. In the
  trait it returns `RepoFuture<'rupa, RepoStream<'rupa, ..>>`.

An async repository never returns an `impl Iterator`, which would block
while it reads, and a plain `fn` can't return `Result<impl Stream, O>`:
opening a stream awaits its first row.

```ignore
#[repository]
pub trait UserRows: Send + Sync {
    #[query(order_by = id)]
    fn each(&self) -> impl Stream<Item = Result<User, rupa::DatabaseError>>;

    #[query(order_by = id)]
    async fn opened(
        &self,
    ) -> Result<impl Stream<Item = Result<User, rupa::DatabaseError>>, rupa::DatabaseError>;

    #[query(order_by = id)]
    async fn opened_inline(&self) -> impl Stream<Item = Result<User, rupa::DatabaseError>>;
}

let users: Vec<User> = UserRowsRepo::new(&pool).each().try_collect().await?;
let rows = UserRowsRepo::new(&pool).opened().await?;
let rows = UserRowsRepo::new(&pool).opened_inline().await;

#[repository]
pub trait SyncUserRows {
    #[query(order_by = id)]
    fn opened(
        &self,
    ) -> Result<impl Iterator<Item = Result<User, rupa::DatabaseError>>, rupa::DatabaseError>;
}

let rows = SyncUserRowsRepo::new(&tx).opened()?;
```

On an `impl Trait for Type` block, `#[repository]` turns each `async fn`
into the trait's `RepoFuture` signature, and each `fn` returning
`impl Iterator` or `impl Stream` into its `RepoIter` or `RepoStream` (in
a `Result` for a `Result<impl Iterator, O>`, and in a `RepoFuture` for an
`async fn`), for hand-written implementations and mocks:

```ignore
#[repository]
impl UserRepository for FakeUsers {
    async fn by_email(&self, email: &str) -> Result<Option<User>, rupa::DatabaseError> {
        Ok(self.0.iter().find(|u| u.email == email).cloned())
    }
}
```

The only option is `crate = path`, the root generated code names. See
the `rupa_macros::repository` module docs for the rules on receivers,
sync and async repositories and errors.

Keep the trait so code using it still resolves; only the
macro's own error is reported.
