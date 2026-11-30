use super::*;
use crate::column::{ColumnMeta, Generated, ScalarCodec, column_meta};
use crate::entity::UniqueKey;
use crate::error::ConflictError;
use crate::ir::TableRef;
use crate::value::Value;

/// A relation with a generated identity key and a unique `(stack, key)`.
struct Setting;

impl Relation for Setting {
    const TABLE: TableRef = TableRef::new("settings");
    const ID_COLUMNS: &'static [&'static str] = &["id"];
    const COLUMNS: &'static [ColumnMeta] = &[
        column_meta::<i64, ScalarCodec<i64>>("id", "id")
            .primary_key()
            .generated(Generated::Identity),
        column_meta::<String, ScalarCodec<String>>("stack", "stack"),
        column_meta::<String, ScalarCodec<String>>("key", "key"),
        column_meta::<String, ScalarCodec<String>>("value", "value"),
    ];
    const UNIQUE_KEYS: Option<&'static [UniqueKey]> =
        Some(&[UniqueKey::named("settings_stack_key", &["stack", "key"])]);
}

/// `Setting` without a unique-key declaration.
struct Undeclared;

impl Relation for Undeclared {
    const TABLE: TableRef = TableRef::new("settings");
    const ID_COLUMNS: &'static [&'static str] = &["id"];
    const COLUMNS: &'static [ColumnMeta] = Setting::COLUMNS;
}

/// A relation with a primary key the caller supplies and no other key.
struct Plain;

impl Relation for Plain {
    const TABLE: TableRef = TableRef::new("plain");
    const ID_COLUMNS: &'static [&'static str] = &["id"];
    const COLUMNS: &'static [ColumnMeta] = &[
        column_meta::<i64, ScalarCodec<i64>>("id", "id").primary_key(),
        column_meta::<String, ScalarCodec<String>>("value", "value"),
    ];
    const UNIQUE_KEYS: Option<&'static [UniqueKey]> = Some(&[]);
}

fn columns(names: &[&'static str]) -> ConflictTarget {
    ConflictTarget::Columns(names.to_vec())
}

/// Whether the builder's proof for `E` holds for an insert into `E`'s table
/// setting `inserted`.
fn sole_key<E: Relation>(target: &ConflictTarget, inserted: &[&'static str]) -> bool {
    KeyProof::of::<E>().is_some_and(|proof| proof.holds(&E::TABLE, inserted, target))
}

#[test]
fn sole_key_names_its_table() {
    let proof = KeyProof::of::<Setting>().expect("declared");
    let target = columns(&["stack", "key"]);
    let inserted = ["stack", "key", "value"];

    assert!(proof.holds(&Setting::TABLE, &inserted, &target));
    assert!(!proof.holds(&Plain::TABLE, &inserted, &target));
}

#[test]
fn a_built_insert_is_proven_until_it_changes() {
    let mut insert = upsert(
        &["stack", "key", "value"],
        1,
        OnConflict::new(columns(&["stack", "key"]), ConflictAction::Nothing)
            .with_proof(KeyProof::of::<Setting>()),
    );

    assert!(insert.sole_key());

    insert.columns.push("id");

    assert!(!insert.sole_key(), "the identity key is a candidate now");
}

#[test]
fn sole_key_needs_a_declaration() {
    let target = columns(&["stack", "key"]);

    assert!(sole_key::<Setting>(&target, &["stack", "key", "value"]));
    assert!(!sole_key::<Undeclared>(&target, &["stack", "key", "value"]));
}

#[test]
fn sole_key_matches_columns_as_a_set_and_constraints_by_name() {
    let inserted = ["stack", "key", "value"];

    assert!(sole_key::<Setting>(&columns(&["key", "stack"]), &inserted));
    assert!(!sole_key::<Setting>(&columns(&["stack"]), &inserted));
    assert!(sole_key::<Setting>(
        &ConflictTarget::Constraint("settings_stack_key"),
        &inserted
    ));
    assert!(!sole_key::<Setting>(
        &ConflictTarget::Constraint("other"),
        &inserted
    ));
}

#[test]
fn sole_key_counts_an_identity_key_the_insert_sets() {
    let target = columns(&["stack", "key"]);

    assert!(!sole_key::<Setting>(
        &target,
        &["id", "stack", "key", "value"]
    ));
}

#[test]
fn sole_key_accepts_the_primary_key_alone() {
    let inserted = ["id", "value"];

    assert!(sole_key::<Plain>(&columns(&["id"]), &inserted));
    assert!(!sole_key::<Plain>(&columns(&["value"]), &inserted));
}

fn upsert(columns: &[&'static str], rows: usize, conflict: OnConflict) -> Insert {
    let row = columns
        .iter()
        .map(|_| ExprNode::Param(Value::I64(1)))
        .collect::<Vec<_>>();

    Insert {
        table: TableRef::new("settings"),
        columns: columns.to_vec(),
        rows: vec![row; rows],
        returning: None,
        on_conflict: Some(conflict),
    }
}

fn conflict(target: ConflictTarget, action: ConflictAction, outcome: bool) -> OnConflict {
    let mut conflict = OnConflict::new(target, action);
    if outcome {
        conflict.report = ConflictReport::Outcome;
    }

    conflict
}

#[test]
fn check_conflict_refuses_misuse() {
    let set = |column| ConflictAction::Update(vec![("value", ExprNode::Excluded(column))]);
    let cases = [
        (
            upsert(
                &["key"],
                1,
                conflict(columns(&[]), ConflictAction::Nothing, false),
            ),
            ConflictError::EmptyTarget,
        ),
        (
            upsert(
                &["key"],
                2,
                conflict(columns(&["key"]), ConflictAction::Nothing, true),
            ),
            ConflictError::ReportNeedsOneRow { rows: 2 },
        ),
        (
            upsert(
                &["key"],
                1,
                conflict(columns(&["key"]), ConflictAction::Update(vec![]), false),
            ),
            ConflictError::EmptyUpdate,
        ),
        (
            upsert(
                &["key"],
                1,
                conflict(columns(&["key"]), set("value"), false),
            ),
            ConflictError::NotInserted { column: "value" },
        ),
    ];

    for (insert, expected) in cases {
        assert_eq!(insert.check_conflict(), Err(expected));
    }
}

#[test]
fn check_conflict_refuses_an_outcome_with_returning() {
    let mut insert = upsert(
        &["key"],
        1,
        conflict(columns(&["key"]), ConflictAction::Nothing, true),
    );
    insert.returning = Some(vec![ColumnRef::new("key")]);

    assert_eq!(
        insert.check_conflict(),
        Err(ConflictError::ReportWithReturning)
    );

    let OnConflict { report, .. } = insert.on_conflict.as_mut().expect("an upsert");
    *report = ConflictReport::Count;
    assert_eq!(
        insert.check_conflict(),
        Ok(()),
        "a count goes with RETURNING"
    );
}

#[test]
fn a_hand_built_clause_carries_no_sole_key_proof() {
    let conflict = OnConflict::new(columns(&["stack", "key"]), ConflictAction::Nothing);

    assert_eq!(conflict.report, ConflictReport::Count);
    assert!(!upsert(&["stack", "key", "value"], 1, conflict).sole_key());
}

#[test]
fn check_conflict_finds_excluded_inside_expressions() {
    let nested = [
        ExprNode::Binary(
            crate::ir::BinOp::And,
            Box::new(ExprNode::Param(Value::Bool(true))),
            Box::new(ExprNode::Excluded("value")),
        ),
        ExprNode::VarCharCast(Box::new(ExprNode::Excluded("value")), 8),
    ];

    for node in nested {
        let insert = upsert(
            &["key"],
            1,
            conflict(
                columns(&["key"]),
                ConflictAction::Update(vec![("value", node)]),
                false,
            ),
        );

        assert_eq!(
            insert.check_conflict(),
            Err(ConflictError::NotInserted { column: "value" })
        );
    }
}

#[test]
fn check_conflict_accepts_a_valid_upsert() {
    let insert = upsert(
        &["key", "value"],
        1,
        conflict(
            columns(&["key"]),
            ConflictAction::Update(vec![("value", ExprNode::Excluded("value"))]),
            true,
        ),
    );

    assert_eq!(insert.check_conflict(), Ok(()));
}
