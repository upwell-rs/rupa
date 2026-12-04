use std::any::TypeId;

use super::*;
use crate::column::ColumnMeta;
use crate::ir::TableRef;

struct Doc;

impl Relation for Doc {
    const TABLE: TableRef = TableRef::new("docs");
    const ID_COLUMNS: &'static [&'static str] = &["id"];
    const COLUMNS: &'static [ColumnMeta] = &[];
}

fn merged<A: Merge<B>, B>() -> TypeId
where
    Merged<A, B>: 'static,
{
    TypeId::of::<Merged<A, B>>()
}

fn within<S: Within<E>, E>() {}

fn within_join<S: WithinJoin<E>, E>() {}

#[test]
fn free_takes_the_other_scope() {
    assert_eq!(merged::<Free, Doc>(), TypeId::of::<Doc>());
    assert_eq!(merged::<Doc, Free>(), TypeId::of::<Doc>());
    assert_eq!(merged::<Free, Free>(), TypeId::of::<Free>());
    assert_eq!(merged::<Free, InJoin>(), TypeId::of::<InJoin>());
    assert_eq!(merged::<InJoin, Free>(), TypeId::of::<InJoin>());
    assert_eq!(merged::<Free, Dynamic>(), TypeId::of::<Dynamic>());
    assert_eq!(merged::<Dynamic, Free>(), TypeId::of::<Dynamic>());
}

#[test]
fn equal_scopes_stay() {
    assert_eq!(merged::<Doc, Doc>(), TypeId::of::<Doc>());
    assert_eq!(merged::<InJoin, InJoin>(), TypeId::of::<InJoin>());
    assert_eq!(merged::<Dynamic, Dynamic>(), TypeId::of::<Dynamic>());
}

#[test]
fn unscoped_makes_the_result_unscoped() {
    let unscoped = TypeId::of::<Unscoped>();

    assert_eq!(merged::<Unscoped, Doc>(), unscoped);
    assert_eq!(merged::<Doc, Unscoped>(), unscoped);
    assert_eq!(merged::<Unscoped, Free>(), unscoped);
    assert_eq!(merged::<Free, Unscoped>(), unscoped);
    assert_eq!(merged::<Unscoped, InJoin>(), unscoped);
    assert_eq!(merged::<InJoin, Unscoped>(), unscoped);
    assert_eq!(merged::<Unscoped, Dynamic>(), unscoped);
    assert_eq!(merged::<Dynamic, Unscoped>(), unscoped);
}

#[test]
fn statements_accept_their_table_free_and_unscoped() {
    within::<Doc, Doc>();
    within::<Free, Doc>();
    within::<Unscoped, Doc>();

    within_join::<Doc, Doc>();
    within_join::<InJoin, Doc>();
    within_join::<Free, Doc>();
    within_join::<Unscoped, Doc>();
}

/// The `#[derive(Aggregate)]` struct field handles are read from.
struct Fields;

fn within_aggregate<S: WithinAggregate<Fields, Doc>>() {}

#[test]
fn field_handles_mix_with_aggregates_and_keys() {
    assert_eq!(
        merged::<Out<Fields>, Agg<Doc>>(),
        TypeId::of::<Out<Fields, Agg<Doc>>>()
    );
    assert_eq!(
        merged::<Agg<Doc>, Out<Fields>>(),
        TypeId::of::<Out<Fields, Agg<Doc>>>()
    );
    assert_eq!(
        merged::<Out<Fields, Agg<Doc>>, Out<Fields>>(),
        TypeId::of::<Out<Fields, Agg<Doc>>>()
    );
    assert_eq!(
        merged::<Out<Fields>, Doc>(),
        TypeId::of::<Out<Fields, Doc>>()
    );
    assert_eq!(
        merged::<InJoin, Out<Fields>>(),
        TypeId::of::<Out<Fields, InJoin>>()
    );
    assert_eq!(merged::<Out<Fields>, Free>(), TypeId::of::<Out<Fields>>());
    assert_eq!(merged::<Out<Fields>, Unscoped>(), TypeId::of::<Unscoped>());

    within_aggregate::<Out<Fields>>();
    within_aggregate::<Out<Fields, Agg<Doc>>>();
    within_aggregate::<Out<Fields, Agg<InJoin>>>();
    within_aggregate::<Out<Fields, Doc>>();
}
