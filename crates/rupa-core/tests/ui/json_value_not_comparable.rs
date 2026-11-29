#[path = "../fixtures/mod.rs"]
mod fixtures;
use fixtures::{Prefs, User};
use rupa_core::column::{Column, Scalar};
use rupa_core::{ExprOps, Json, Relation, bind};

const DOC: Column<User, Json<Prefs>, Scalar> = Column::scalar_in(<User as Relation>::TABLE, "doc");
const PREVIOUS: Column<User, Option<Json<Prefs>>, Scalar> =
    Column::scalar_in(<User as Relation>::TABLE, "previous");

fn main() {
    let prefs = || Json(Prefs { theme: "dark".into(), beta: false });

    // A SQL NULL test means the same on every dialect.
    let _ = DOC.is_null();
    let _ = PREVIOUS.is_not_null();

    // Comparisons and orderings do not.
    let _ = DOC.eq(prefs());
    let _ = PREVIOUS.in_([prefs()]);
    let _ = DOC.asc();
    let _ = bind(prefs()).ne(DOC);
}
