use rupa::fetch::Stream;
use rupa::prelude::*;

#[derive(Entity)]
#[entity(table = "users")]
struct User {
    #[id]
    id: i64,
}

#[repository]
trait Users {
    #[query(order_by = id)]
    async fn all(&self) -> Result<Vec<User>, rupa::DatabaseError>;

    #[query(order_by = id)]
    fn each(&self) -> impl Stream<Item = Result<User, rupa::DatabaseError>>;
}

fn main() {
    let db = rupa::asynchronous::Blocking(rupa_driver_memory::MemoryDb::new());
    let users = UsersRepo::new(&db);
    let _ = users.all();
    let _ = users.each();
}
