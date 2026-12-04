use rupa::fetch::Stream;
use rupa::prelude::*;

#[derive(Entity)]
#[entity(table = "users")]
struct User {
    #[id]
    id: i64,
}

#[repository]
trait AwaitedIterator {
    #[query(order_by = id)]
    async fn each(
        &self,
    ) -> Result<impl Iterator<Item = Result<User, rupa::DatabaseError>>, rupa::DatabaseError>;
}

#[repository]
trait NotResults {
    #[query(order_by = id)]
    fn each(&self) -> impl Iterator<Item = User>;
}

#[repository]
trait IteratorInAsync {
    #[query(order_by = id)]
    async fn all(&self) -> Result<Vec<User>, rupa::DatabaseError>;

    #[query(order_by = id)]
    fn each(&self) -> impl Iterator<Item = Result<User, rupa::DatabaseError>>;
}

#[repository]
trait StreamInSync {
    #[query(order_by = id)]
    fn all(&self) -> Result<Vec<User>, rupa::DatabaseError>;

    #[query(order_by = id)]
    fn each(&self) -> impl Stream<Item = Result<User, rupa::DatabaseError>>;
}

#[repository]
trait AwaitedBareIterator {
    #[query(order_by = id)]
    async fn each(&self) -> impl Iterator<Item = Result<User, rupa::DatabaseError>>;
}

#[repository]
trait OpenedStreamFromPlainFn {
    #[query(order_by = id)]
    async fn all(&self) -> Result<Vec<User>, rupa::DatabaseError>;

    #[query(order_by = id)]
    fn each(
        &self,
    ) -> Result<impl Stream<Item = Result<User, rupa::DatabaseError>>, rupa::DatabaseError>;
}

fn main() {}
