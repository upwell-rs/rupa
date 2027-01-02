//! Several values in one write: the ids or models of all of them in the order
//! given, and every row or none.

use rupa::{DatabaseError, repository};

use super::flat::note;
use super::*;

/// A line that changes its article, by its id.
#[derive(Debug, Clone, rupa::Updatable)]
#[updatable(entity = CartLine)]
pub struct ChangedSku {
    #[id]
    id: i64,
    sku: Option<String>,
}

/// The change of line `id` to `sku`.
fn change(id: i64, sku: &str) -> ChangedSku {
    ChangedSku {
        id,
        sku: Some(sku.into()),
    }
}

/// Every line's article, by id.
async fn skus<E: Executor>(e: &E) -> Vec<(i64, String)> {
    select::<CartLine>()
        .order_by(CartLine::ID.asc())
        .all()
        .execute(e)
        .await
        .expect("lines")
        .into_iter()
        .map(|line| (line.id, line.sku))
        .collect()
}

/// A code of cart 1 for nobody yet.
fn code_row(code: &str) -> CartCode {
    CartCode {
        code: code.into(),
        cart_id: 1,
        amount: 5,
        buyer_id: None,
    }
}

/// Generated keys come back in the order of the values, as ids and in the
/// models, for a model and for an entity.
pub async fn case_write_several_generated_keys<E: Transactional>(e: &E) {
    let notes = vec![note("b"), note("a"), note("c")];
    let ids = insert()
        .values(&notes)
        .returning_id()
        .execute(e)
        .await
        .expect("inserts the carts");

    assert_eq!(ids, [1, 2, 3]);
    assert_eq!(
        tables(e).await.carts,
        notes
            .into_iter()
            .zip(ids)
            .map(|(cart, id)| CartNote {
                id: Some(id),
                ..cart
            })
            .collect::<Vec<_>>()
    );

    let models = insert()
        .values(&[note("e"), note("d")])
        .returning_model()
        .execute(e)
        .await
        .expect("inserts the carts");

    assert_eq!(
        models,
        [
            CartNote {
                id: Some(4),
                ..note("e")
            },
            CartNote {
                id: Some(5),
                ..note("d")
            }
        ]
    );

    let entity = Cart {
        id: 0,
        note: "f".into(),
    };
    let entities = insert()
        .values([&entity])
        .returning_model()
        .execute(e)
        .await
        .expect("inserts the cart");

    assert_eq!(entities, [Cart { id: 6, ..entity }]);
}

/// Keys the application supplies come back in the order of the values, not
/// in that of the keys, and a taken one undoes all.
pub async fn case_write_several_supplied_keys<E: Transactional>(e: &E) {
    add(e, &note("cart")).await;

    let ids = insert()
        .values(&[code_row("z"), code_row("a")])
        .returning_id()
        .execute(e)
        .await
        .expect("inserts the codes");
    let given = [code_row("y"), code_row("b")];
    let models = insert()
        .values(given.iter())
        .returning_model()
        .execute(e)
        .await
        .expect("inserts the codes");

    assert_eq!(ids, ["z", "a"]);
    assert_eq!(models, given);

    let before = tables(e).await;
    let refused = insert()
        .values(&[code_row("new"), code_row("a")])
        .returning_id()
        .execute(e)
        .await;

    assert_unique_violation(refused);
    assert_eq!(tables(e).await, before);
}

/// The key of two columns comes back whole for each row.
pub async fn case_write_several_composite_keys<E: Transactional>(e: &E) {
    add(e, &note("cart")).await;

    let slot = |slot, name: &str| CartSlot {
        cart_id: 1,
        slot,
        name: name.into(),
    };
    let ids = insert()
        .values(&[slot(2, "b"), slot(1, "a")])
        .returning_id()
        .execute(e)
        .await
        .expect("inserts the slots");
    let given = [slot(4, "d"), slot(3, "c")];
    let models = insert()
        .values(&given)
        .returning_model()
        .execute(e)
        .await
        .expect("inserts the slots");

    assert_eq!(ids, [(1, 2), (1, 1)]);
    assert_eq!(models, given);
}

/// An empty list writes nothing and gives an empty list, or no row.
pub async fn case_write_several_of_an_empty_list<E: Transactional>(e: &E) {
    let notes: Vec<CartNote> = Vec::new();
    let ids = insert().values(&notes).returning_id().execute(e).await;
    let models = insert().values(&notes).returning_model().execute(e).await;
    let changed = update().values(&notes).execute(e).await;

    assert_eq!(ids.expect("inserts nothing"), [0_i64; 0]);
    assert_eq!(models.expect("inserts nothing"), []);
    assert_eq!(changed.expect("updates nothing"), 0);
    assert_eq!(tables(e).await.carts, []);
}

/// When one of several updates fails, the ones before it are undone.
pub async fn case_write_several_undone<E: Transactional>(e: &E) {
    stored(e, new_cart("welcome")).await;

    let written = update()
        .values(&[change(1, "screw"), change(2, "screw")])
        .execute(e)
        .await;

    assert_unique_violation(written);
    assert_eq!(skus(e).await, [(1, "bolt".into()), (2, "nut".into())]);
}

/// Several updates count the rows they match: one that is not there counts
/// none and leaves the others written.
pub async fn case_write_several_updates<E: Transactional>(e: &E) {
    stored(e, new_cart("welcome")).await;

    let matched = update()
        .values(&[change(2, "screw"), change(99, "none"), change(1, "washer")])
        .execute(e)
        .await
        .expect("updates the lines");

    assert_eq!(matched, 2);
    assert_eq!(skus(e).await, [(1, "washer".into()), (2, "screw".into())]);
}

/// Several models with nested rows are saved together and can give
/// themselves back; one whose row is not there undoes all.
pub async fn case_write_several_nested_updates<E: Transactional>(e: &E) {
    let mut first = stored(e, new_cart("a")).await;
    let mut second = stored(e, new_cart("b")).await;

    first.note = "changed".into();
    first.lines.remove(0);
    second.slots.clear();

    let saved = update()
        .values([&second, &first])
        .returning_model()
        .execute(e)
        .await
        .expect("saves the carts");

    assert_eq!(saved.iter().collect::<Vec<_>>(), [&second, &first]);
    assert_eq!(load(e, 1).await, first);

    let before = tables(e).await;

    first.note = "again".into();
    second.id = Some(99);

    let refused = update().values(&[first, second]).execute(e).await;

    assert!(matches!(
        result_error(refused),
        ResultError::Write(WriteError::NotFound { .. })
    ));
    assert_eq!(tables(e).await, before);
}

/// Several updated models that name the same row can't each be read back,
/// and the write is undone.
pub async fn case_write_several_naming_one_row_keeps_nothing<E: Transactional>(e: &E) {
    let mut cart = stored(e, new_cart("welcome")).await;
    let before = tables(e).await;

    cart.note = "changed".into();
    cart.lines.remove(0);

    let refused = update()
        .values([&cart, &cart])
        .returning_model()
        .execute(e)
        .await;

    assert!(matches!(
        result_error(refused),
        ResultError::Write(WriteError::SameRow { .. })
    ));
    assert_eq!(tables(e).await, before);
}

/// Carts and lines, several at once.
#[repository]
pub trait WrittenCarts {
    #[query(insert)]
    async fn add_all(&self, carts: &[CartNote]) -> Result<Vec<i64>, DatabaseError>;

    #[query(update)]
    async fn change_all(&self, lines: &[ChangedSku]) -> Result<u64, DatabaseError>;

    #[query(update)]
    async fn change_any(&self, lines: &[ChangedSku]) -> Result<bool, DatabaseError>;

    #[query(update)]
    async fn save_all(&self, carts: &[CartEdit]) -> Result<(), DatabaseError>;

    #[query(update, returning)]
    async fn edit_all(&self, carts: &[CartEdit]) -> Result<Vec<CartEdit>, DatabaseError>;
}

/// Repository methods take several flat values or models too.
pub async fn case_write_several_through_a_repository<E: Transactional>(e: &E) {
    let repo = WrittenCartsRepo::new(e);
    let dynamic: &dyn WrittenCarts = &repo;

    stored(e, new_cart("welcome")).await;

    let ids = dynamic
        .add_all(&[note("a"), note("b")])
        .await
        .expect("inserts the carts");

    assert_eq!(ids, [2, 3]);

    let changed = repo
        .change_all(&[change(1, "screw"), change(99, "none")])
        .await
        .expect("changes the line");

    assert_eq!(changed, 1);

    let found = dynamic
        .change_any(&[change(2, "washer"), change(99, "none")])
        .await
        .expect("changes the line");
    let missing = dynamic
        .change_any(&[change(98, "none"), change(99, "none")])
        .await
        .expect("changes nothing");

    assert!(found);
    assert!(!missing);

    let mut cart = load(e, 1).await;

    cart.note = "saved".into();
    dynamic
        .save_all(std::slice::from_ref(&cart))
        .await
        .expect("saves the cart");

    assert_eq!(load(e, 1).await, cart);

    cart.slots.clear();

    let edited = dynamic
        .edit_all(std::slice::from_ref(&cart))
        .await
        .expect("saves the cart");

    assert_eq!(edited, [cart]);
}
