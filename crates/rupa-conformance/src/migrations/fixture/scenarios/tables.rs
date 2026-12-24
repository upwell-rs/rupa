//! Scenarios of tables, their columns, keys and indexes.

use rupa::core::ir::{BinOp, ColumnRef, ExprNode, TableRef, UnOp};
use rupa::migrate::Plan;
use rupa::migrate::schema::{
    Check, ColumnDef, ColumnType, ConstraintKind, DdlExpr, ForeignKey, Index, IndexColumn,
    IndexExpr, Table, Unique,
};
use rupa::{DialectId, Reference, Value};

use DialectId::{MySql, Postgres, Sqlite};

use super::Scenario;

pub(super) const NOTES: TableRef = TableRef::new("notes");

pub(super) const USERS: TableRef = TableRef::new("users");

pub(super) const SCENARIOS: &[Scenario] = &[
    Scenario {
        name: "a dropped column takes its checks and unique constraints",
        dialects: &[Postgres, MySql],
        plans: &[
            notes,
            constrain_grade,
            drop_grade,
            add_grade,
            constrain_grade,
        ],
        folds: true,
    },
    Scenario {
        name: "a dropped column takes a check over two columns",
        dialects: &[Postgres],
        plans: &[notes, compare_grade, drop_grade, add_grade, compare_grade],
        folds: true,
    },
    Scenario {
        name: "a dropped column takes the indexes whose expression or condition names it",
        dialects: &[Postgres],
        plans: &[
            notes,
            index_expressions,
            drop_grade,
            add_grade,
            index_expressions,
        ],
        folds: true,
    },
    Scenario {
        name: "a renamed column is renamed in expressions and conditions",
        dialects: &[Postgres, Sqlite],
        plans: &[
            notes,
            index_expressions,
            || Plan::new().rename_column(NOTES, "grade", "place"),
            || Plan::new().rename_column(NOTES, "score", "grade"),
        ],
        folds: true,
    },
    Scenario {
        name: "a renamed column dropped takes the indexes that named it",
        dialects: &[Postgres],
        plans: &[notes, index_expressions, replace_grade, index_expressions],
        folds: true,
    },
    Scenario {
        name: "an index is dropped by its name alone",
        dialects: &[Postgres, Sqlite],
        plans: &[notes, index_grade, || {
            Plan::new()
                .rename_table(NOTES, "entries")
                .drop_index(NOTES, "notes_grade")
        }],
        folds: true,
    },
    Scenario {
        name: "a dropped table frees the names of its indexes",
        dialects: &[Postgres, MySql, Sqlite],
        plans: &[
            notes,
            index_grade,
            || Plan::new().drop_table(NOTES),
            notes,
            index_grade,
        ],
        folds: true,
    },
    Scenario {
        name: "a unique index is dropped as a constraint on MySQL",
        dialects: &[MySql],
        plans: &[
            notes,
            unique_grade,
            || Plan::new().drop_constraint(NOTES, "notes_grade", ConstraintKind::Unique),
            unique_grade,
        ],
        folds: true,
    },
    Scenario {
        name: "a unique constraint takes no index name on SQLite",
        dialects: &[Sqlite],
        plans: &[
            || {
                Plan::new().create_table(
                    Table::at(USERS)
                        .column(ColumnDef::new("grade", ColumnType::Int).unique())
                        .column(ColumnDef::new("score", ColumnType::Int))
                        .constraint(Unique::new("users_score", [int("score")])),
                )
            },
            || {
                Plan::new()
                    .create_index(Index::new("users_grade_key", USERS, [int("grade")]))
                    .create_index(Index::new("users_score", USERS, [int("score")]))
            },
        ],
        folds: true,
    },
    Scenario {
        name: "PostgreSQL names a foreign key past constraints, not indexes",
        dialects: &[Postgres],
        plans: &[
            || {
                Plan::new()
                    .create_table(
                        Table::at(USERS)
                            .column(id())
                            .column(ColumnDef::new("grade", ColumnType::Int))
                            .primary_key(["id"]),
                    )
                    .create_index(Index::new("notes_user_id_fkey", USERS, [int("grade")]))
                    .add_constraint(USERS, Check::new("drafts_user_id_fkey", above("grade", 0)))
            },
            || owned(TableRef::new("notes")),
            || owned(TableRef::new("drafts")),
        ],
        folds: true,
    },
    Scenario {
        name: "a column's unique constraint is named past what its engine compares",
        dialects: &[Postgres, MySql],
        plans: &[|| {
            Plan::new().create_table(
                Table::at(USERS)
                    .column(ColumnDef::new("grade", ColumnType::Int).unique())
                    .column(ColumnDef::new("score", ColumnType::Int).unique())
                    .constraint(Check::new("users_grade_key", above("score", 0)))
                    .constraint(Check::new("grade", above("score", 1))),
            )
        }],
        folds: true,
    },
    Scenario {
        name: "a dropped column of one table isn't one of the table that takes its name",
        dialects: &[Postgres, MySql, Sqlite],
        plans: &[
            || {
                Plan::new()
                    .create_table(graded(NOTES))
                    .create_table(Table::at(USERS).column(ColumnDef::new("score", ColumnType::Int)))
            },
            || Plan::new().sql("ALTER TABLE users ADD COLUMN grade INT"),
            || {
                Plan::new()
                    .drop_column(NOTES, "grade")
                    .drop_table(NOTES)
                    .rename_table(USERS, "notes")
                    .drop_column(NOTES, "grade")
            },
        ],
        folds: false,
    },
    Scenario {
        name: "a dropped column of one schema's table isn't one of another's",
        dialects: &[Postgres],
        plans: &[
            || {
                Plan::new()
                    .create_table(graded(USERS))
                    .sql("CREATE SCHEMA tenant")
                    .create_table(
                        Table::at(TableRef::with_schema("tenant", "users"))
                            .column(ColumnDef::new("score", ColumnType::Int)),
                    )
                    .sql("ALTER TABLE tenant.users ADD COLUMN grade INT")
            },
            || {
                Plan::new()
                    .drop_column(USERS, "grade")
                    .drop_column(TableRef::with_schema("tenant", "users"), "grade")
            },
            || Plan::new().sql("DROP SCHEMA tenant CASCADE"),
        ],
        folds: false,
    },
    Scenario {
        name: "a table goes by a name with and without its schema on PostgreSQL",
        dialects: &[Postgres],
        plans: &[
            notes,
            index_grade,
            || {
                Plan::new()
                    .drop_index(TableRef::with_schema("public", "notes"), "notes_grade")
                    .create_index(Index::new("notes_grade", NOTES, [int("grade")]))
                    .drop_column(TableRef::with_schema("public", "notes"), "grade")
                    .add_column_to(NOTES, ColumnDef::new("grade", ColumnType::Int).nullable())
            },
            || Plan::new().drop_table(TableRef::with_schema("public", "notes")),
            notes,
            || {
                Plan::new()
                    .rename_table(TableRef::with_schema("public", "notes"), "entries")
                    .drop_table(TableRef::new("entries"))
            },
            notes,
        ],
        folds: false,
    },
    Scenario {
        name: "a table goes by a name with and without its schema on SQLite",
        dialects: &[Sqlite],
        plans: &[
            notes,
            || Plan::new().drop_table(TableRef::with_schema("main", "notes")),
            notes,
        ],
        folds: false,
    },
    Scenario {
        name: "SQLite references a table that is gone",
        dialects: &[Sqlite],
        plans: &[
            || Plan::new().create_table(graded(USERS)),
            || Plan::new().drop_table(USERS),
            || owned(NOTES),
        ],
        folds: true,
    },
    Scenario {
        name: "SQLite indexes the name of a dropped column as a string",
        dialects: &[Sqlite],
        plans: &[notes, drop_grade, index_grade],
        folds: false,
    },
    Scenario {
        name: "a comment on a dropped table runs nothing on SQLite",
        dialects: &[Sqlite],
        plans: &[notes, || {
            Plan::new()
                .drop_table(NOTES)
                .comment_table(NOTES, Some("Gone"))
        }],
        folds: true,
    },
    Scenario {
        name: "PostgreSQL drops a foreign key by its name",
        dialects: &[Postgres],
        plans: &[
            || keyed(USERS),
            || owned(NOTES),
            || Plan::new().drop_constraint(NOTES, "notes_user_id_fkey", ConstraintKind::Check),
        ],
        folds: true,
    },
    Scenario {
        name: "MySQL gives its own index up for one of the same name",
        dialects: &[MySql],
        plans: &[
            || keyed(USERS),
            || owned(NOTES),
            || {
                Plan::new().create_index(Index::new(
                    "user_id",
                    NOTES,
                    [IndexColumn::new("user_id", ColumnType::BigInt)],
                ))
            },
        ],
        folds: true,
    },
    Scenario {
        name: "MySQL gives its own index up once a dropped column leaves another",
        dialects: &[MySql],
        plans: &[
            || keyed(USERS),
            || owned(NOTES),
            || {
                Plan::new()
                    .add_column_to(NOTES, ColumnDef::new("grade", ColumnType::Int).nullable())
                    .create_index(Index::new(
                        "notes_pair",
                        NOTES,
                        [
                            int("grade"),
                            IndexColumn::new("user_id", ColumnType::BigInt),
                        ],
                    ))
                    .drop_column(NOTES, "grade")
            },
        ],
        folds: true,
    },
    Scenario {
        name: "a dropped column a SQL step made takes its keys",
        dialects: &[Postgres, MySql],
        plans: &[
            scored,
            grade_by_sql,
            constrain_grade,
            drop_grade,
            add_grade,
            constrain_grade,
        ],
        folds: false,
    },
    Scenario {
        name: "a dropped column a SQL step made takes its indexes",
        dialects: &[Postgres, MySql],
        plans: &[
            scored,
            grade_by_sql,
            index_grade,
            drop_grade,
            add_grade,
            index_grade,
        ],
        folds: false,
    },
    Scenario {
        name: "a renamed column a SQL step made is renamed in keys",
        dialects: &[Postgres],
        plans: &[
            scored,
            grade_by_sql,
            constrain_grade,
            replace_grade,
            constrain_grade,
        ],
        folds: false,
    },
    Scenario {
        name: "a renamed column a SQL step made is renamed in indexes",
        dialects: &[Postgres],
        plans: &[
            scored,
            grade_by_sql,
            index_expressions,
            replace_grade,
            index_expressions,
        ],
        folds: false,
    },
    Scenario {
        name: "a check a SQL step moved to another column outlives the dropped one",
        dialects: &[Postgres, MySql],
        plans: &[
            notes,
            constrain_grade,
            || {
                Plan::new()
                    .sql("ALTER TABLE notes DROP CONSTRAINT grade_checked")
                    .sql("ALTER TABLE notes ADD CONSTRAINT grade_checked CHECK (score > 0)")
            },
            drop_grade,
            || Plan::new().drop_constraint(NOTES, "grade_checked", ConstraintKind::Check),
        ],
        folds: false,
    },
    Scenario {
        name: "an index a SQL step moved to another table outlives the dropped one",
        dialects: &[Postgres, Sqlite],
        plans: &[
            notes,
            || keyed(USERS),
            index_grade,
            || {
                Plan::new()
                    .sql("DROP INDEX notes_grade")
                    .sql("CREATE INDEX notes_grade ON users (grade)")
            },
            || Plan::new().drop_table(NOTES),
            || Plan::new().drop_index(USERS, "notes_grade"),
        ],
        folds: false,
    },
    Scenario {
        name: "an index a SQL step moved to another column outlives the dropped one",
        dialects: &[Postgres],
        plans: &[
            notes,
            index_grade,
            || {
                Plan::new()
                    .sql("DROP INDEX notes_grade")
                    .sql("CREATE INDEX notes_grade ON notes (score)")
            },
            drop_grade,
            || Plan::new().drop_index(NOTES, "notes_grade"),
        ],
        folds: false,
    },
    Scenario {
        name: "PostgreSQL names a key past a relation a SQL step made",
        dialects: &[Postgres],
        plans: &[
            scored,
            || Plan::new().sql("CREATE TABLE notes_grade_key (id INT)"),
            || {
                Plan::new()
                    .add_constraint(NOTES, Unique::new("notes_grade_key1", [int("score")]))
                    .drop_constraint(NOTES, "notes_grade_key1", ConstraintKind::Unique)
            },
            || {
                Plan::new().add_column_to(
                    NOTES,
                    ColumnDef::new("grade", ColumnType::Int).nullable().unique(),
                )
            },
            || Plan::new().drop_constraint(NOTES, "notes_grade_key1", ConstraintKind::Unique),
        ],
        folds: false,
    },
];

pub(super) fn id() -> ColumnDef {
    ColumnDef::new("id", ColumnType::BigInt).identity()
}

fn int(name: &'static str) -> IndexColumn {
    IndexColumn::new(name, ColumnType::Int)
}

fn column(name: &'static str) -> Box<ExprNode> {
    Box::new(ExprNode::Column(ColumnRef::new(name)))
}

/// `column > value`.
fn above(name: &'static str, value: i32) -> DdlExpr {
    DdlExpr::new(ExprNode::Binary(
        BinOp::Gt,
        column(name),
        Box::new(ExprNode::Value(Value::I32(value))),
    ))
}

/// Table `at` with a grade and a score.
pub(super) fn graded(at: TableRef) -> Table {
    Table::at(at)
        .column(ColumnDef::new("grade", ColumnType::Int).nullable())
        .column(ColumnDef::new("score", ColumnType::Int).nullable())
}

/// Table `at` with a grade and a score, keyed by an id.
fn keyed(at: TableRef) -> Plan {
    Plan::new().create_table(graded(at).column(id()).primary_key(["id"]))
}

pub(super) fn notes() -> Plan {
    keyed(NOTES)
}

/// Table `at`, each row of a user.
fn owned(at: TableRef) -> Plan {
    Plan::new().create_table(
        Table::at(at)
            .column(id())
            .column(ColumnDef::new("user_id", ColumnType::BigInt))
            .primary_key(["id"])
            .foreign_key(ForeignKey::new(
                ["user_id"],
                Reference {
                    table: USERS,
                    columns: &["id"],
                },
            )),
    )
}

/// Notes without a grade, for a SQL step to add.
fn scored() -> Plan {
    Plan::new().create_table(
        Table::at(NOTES)
            .column(ColumnDef::new("score", ColumnType::Int).nullable())
            .column(id())
            .primary_key(["id"]),
    )
}

fn grade_by_sql() -> Plan {
    Plan::new().sql("ALTER TABLE notes ADD COLUMN grade INT")
}

fn drop_grade() -> Plan {
    Plan::new().drop_column(NOTES, "grade")
}

fn add_grade() -> Plan {
    Plan::new().add_column_to(NOTES, ColumnDef::new("grade", ColumnType::Int).nullable())
}

/// Renames the grade, drops it by the new name and adds another.
fn replace_grade() -> Plan {
    Plan::new()
        .rename_column(NOTES, "grade", "place")
        .drop_column(NOTES, "place")
        .add_column_to(NOTES, ColumnDef::new("grade", ColumnType::Int).nullable())
}

fn constrain_grade() -> Plan {
    Plan::new()
        .add_constraint(NOTES, Check::new("grade_checked", above("grade", 0)))
        .add_constraint(NOTES, Unique::new("grade_unique", [int("grade")]))
}

fn compare_grade() -> Plan {
    let compared = ExprNode::Binary(BinOp::Gt, column("grade"), column("score"));

    Plan::new().add_constraint(NOTES, Check::new("grades_compared", DdlExpr::new(compared)))
}

fn index_grade() -> Plan {
    Plan::new().create_index(Index::new("notes_grade", NOTES, [int("grade")]))
}

fn unique_grade() -> Plan {
    Plan::new().create_index(Index::new("notes_grade", NOTES, [int("grade")]).unique())
}

/// One index over an expression of the grade, and one with a condition on it.
fn index_expressions() -> Plan {
    let mut expression = Index::new("notes_graded", NOTES, [int("score")]);
    let present = ExprNode::Unary(UnOp::IsNotNull, column("grade"));

    expression.parts.push(
        IndexExpr {
            expr: above("grade", 0),
            ty: ColumnType::Bool,
        }
        .into(),
    );

    Plan::new().create_index(expression).create_index(
        Index::new("notes_present", NOTES, [int("score")]).filter(DdlExpr::new(present)),
    )
}
