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
    within_join::<InJoinWith<Doc>, Doc>();
    within_join::<Free, Doc>();
    within_join::<Unscoped, Doc>();
}

#[test]
fn a_plain_column_joins_the_source_handles_as_the_first_source() {
    let with = TypeId::of::<InJoinWith<Doc>>();
    let aggregate = TypeId::of::<Agg<InJoinWith<Doc>>>();

    assert_eq!(merged::<Doc, InJoin>(), with);
    assert_eq!(merged::<InJoin, Doc>(), with);
    assert_eq!(merged::<InJoinWith<Doc>, Doc>(), with);
    assert_eq!(merged::<InJoin, InJoinWith<Doc>>(), with);
    assert_eq!(merged::<InJoinWith<Doc>, Free>(), with);
    assert_eq!(merged::<Agg<InJoin>, Doc>(), aggregate);
    assert_eq!(merged::<InJoinWith<Doc>, Agg<InJoin>>(), aggregate);
    assert_eq!(
        merged::<InJoinWith<Doc>, Unscoped>(),
        TypeId::of::<Unscoped>()
    );
}

struct Note;

impl Relation for Note {
    const TABLE: TableRef = TableRef::new("notes");
    const ID_COLUMNS: &'static [&'static str] = &["id"];
    const COLUMNS: &'static [ColumnMeta] = &[];
}

fn within_correlated<X: WithinCorrelated<E, S>, E, S>() {}

fn projected_correlated<X: ProjectedCorrelated<E, S>, E, S>() {}

fn correlates<X: CorrelatesWith<E, S>, E: Relation, S>() {}

#[test]
fn an_outer_column_beside_an_inner_one_is_correlated() {
    assert_eq!(
        merged::<Doc, Outer<Note>>(),
        TypeId::of::<Correlated<Doc, Note>>()
    );
    assert_eq!(
        merged::<Outer<Note>, Doc>(),
        TypeId::of::<Correlated<Doc, Note>>()
    );
    assert_eq!(
        merged::<Correlated<Doc, Note>, Doc>(),
        TypeId::of::<Correlated<Doc, Note>>()
    );
    assert_eq!(
        merged::<Correlated<Doc, Note>, Outer<Note>>(),
        TypeId::of::<Correlated<Doc, Note>>()
    );
    assert_eq!(
        merged::<Correlated<Doc, Note>, Correlated<Doc, Note>>(),
        TypeId::of::<Correlated<Doc, Note>>()
    );
    assert_eq!(
        merged::<Outer<Note>, Outer<Note>>(),
        TypeId::of::<Outer<Note>>()
    );
    assert_eq!(merged::<Outer<Note>, Free>(), TypeId::of::<Outer<Note>>());
    assert_eq!(merged::<Outer<Note>, Unscoped>(), TypeId::of::<Unscoped>());
    assert_eq!(
        merged::<Agg<Doc>, Outer<Note>>(),
        TypeId::of::<Agg<Correlated<Doc, Note>>>()
    );
}

#[test]
fn a_correlated_subquery_reads_its_table_and_the_enclosing_one() {
    correlates::<Outer<Note>, Doc, Note>();
    correlates::<Correlated<Doc, Note>, Doc, Note>();

    within_correlated::<Doc, Doc, Note>();
    within_correlated::<Free, Doc, Note>();
    within_correlated::<Outer<Note>, Doc, Note>();
    within_correlated::<Correlated<Doc, Note>, Doc, Note>();

    projected_correlated::<Agg<Correlated<Doc, Note>>, Doc, Note>();
    projected_correlated::<Outer<Note>, Doc, Note>();
}
