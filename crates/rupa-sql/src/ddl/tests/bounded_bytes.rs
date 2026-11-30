use rupa_core::schema::ForeignKey;

use super::*;

fn tokens() -> Table {
    Table::named("tokens")
        .column(ColumnDef::new("digest", ColumnType::Binary(32)))
        .column(ColumnDef::new("key", ColumnType::VarBinary(16)).unique())
        .column(ColumnDef::new("salt", ColumnType::VarBinary(8)).nullable())
        .primary_key(["digest"])
}

fn length(column: &'static str, ty: ColumnType, max: u32) -> RenderError {
    RenderError::Schema(Box::new(SchemaError::TypeLength {
        column,
        ty,
        dialect: DialectId::MySql,
        max,
    }))
}

#[test]
fn bounded_bytes_render_per_dialect_with_a_length_check_where_the_type_has_none() {
    let [pg, my, lite] = ok(&SchemaOp::CreateTable(tokens()));

    assert_eq!(
        pg,
        concat!(
            r#"CREATE TABLE "tokens" ("digest" BYTEA NOT NULL CHECK (octet_length("digest") = 32), "#,
            r#""key" BYTEA NOT NULL UNIQUE CHECK (octet_length("key") <= 16), "#,
            r#""salt" BYTEA CHECK (octet_length("salt") <= 8), PRIMARY KEY ("digest"))"#,
        )
    );
    assert_eq!(
        my,
        "CREATE TABLE `tokens` (`digest` VARBINARY(32) NOT NULL CHECK (length(`digest`) = 32), \
         `key` VARBINARY(16) NOT NULL UNIQUE, `salt` VARBINARY(8), PRIMARY KEY (`digest`))"
    );
    assert_eq!(
        lite,
        concat!(
            r#"CREATE TABLE "tokens" ("digest" BLOB NOT NULL CHECK (length(CAST("digest" AS BLOB)) = 32), "#,
            r#""key" BLOB NOT NULL UNIQUE CHECK (length(CAST("key" AS BLOB)) <= 16), "#,
            r#""salt" BLOB CHECK (length(CAST("salt" AS BLOB)) <= 8), PRIMARY KEY ("digest"))"#,
        )
    );
}

#[test]
fn an_added_bounded_column_keeps_its_length_check() {
    let add = SchemaOp::AddColumn {
        table: NOTES,
        column: ColumnDef::new("token", ColumnType::Binary(16)).nullable(),
    };
    let [pg, my, lite] = ok(&add);

    assert_eq!(
        pg,
        r#"ALTER TABLE "app"."notes" ADD COLUMN "token" BYTEA CHECK (octet_length("token") = 16)"#
    );
    assert_eq!(
        my,
        "ALTER TABLE `app`.`notes` ADD COLUMN `token` VARBINARY(16) CHECK (length(`token`) = 16)"
    );
    assert_eq!(
        lite,
        r#"ALTER TABLE "app"."notes" ADD COLUMN "token" BLOB CHECK (length(CAST("token" AS BLOB)) = 16)"#
    );
}

#[test]
fn zero_lengths_are_invalid_everywhere() {
    for ty in [ColumnType::VarBinary(0), ColumnType::Binary(0)] {
        let op = SchemaOp::CreateTable(Table::named("t").column(ColumnDef::new("c", ty)));

        for result in all(&op) {
            assert_eq!(
                result,
                Err(RenderError::Schema(Box::new(SchemaError::InvalidType {
                    column: "c",
                    ty,
                })))
            );
        }
    }
}

#[test]
fn mysql_refuses_lengths_beyond_varbinary() {
    let at_most = |ty| SchemaOp::CreateTable(Table::named("t").column(ColumnDef::new("c", ty)));
    let [pg_binary, my_binary, lite_binary] = all(&at_most(ColumnType::Binary(65_536)));
    let [_, my_varbinary, _] = all(&at_most(ColumnType::VarBinary(65_536)));
    let [_, my_widest_binary, _] = all(&at_most(ColumnType::Binary(65_535)));
    let [_, my_widest_varbinary, _] = all(&at_most(ColumnType::VarBinary(65_535)));

    assert_eq!(
        my_binary,
        Err(length("c", ColumnType::Binary(65_536), 65_535))
    );
    assert_eq!(
        my_varbinary,
        Err(length("c", ColumnType::VarBinary(65_536), 65_535))
    );
    assert!(pg_binary.is_ok() && lite_binary.is_ok());
    assert_eq!(
        my_widest_binary.as_deref(),
        Ok("CREATE TABLE `t` (`c` VARBINARY(65535) NOT NULL CHECK (length(`c`) = 65535))")
    );
    assert_eq!(
        my_widest_varbinary.as_deref(),
        Ok("CREATE TABLE `t` (`c` VARBINARY(65535) NOT NULL)")
    );
}

#[test]
fn mysql_indexes_bounded_bytes_but_not_unbounded_bytes() {
    let bounded = SchemaOp::CreateIndex(
        index(
            "notes_tokens",
            BTree::METHOD,
            [
                ("digest", ColumnType::Binary(32)),
                ("key", ColumnType::VarBinary(16)),
            ],
        )
        .unique(),
    );
    let unbounded = SchemaOp::CreateIndex(index(
        "notes_blob",
        BTree::METHOD,
        [("blob", ColumnType::Bytes)],
    ));

    assert_eq!(
        render_schema(&bounded, &MySql).as_deref(),
        Ok("CREATE UNIQUE INDEX `notes_tokens` ON `app`.`notes` (`digest`, `key`)")
    );
    assert_eq!(
        render_schema(&unbounded, &MySql),
        Err(refusal(
            "notes_blob",
            DialectId::MySql,
            IndexRefusal::Unbounded {
                column: "blob",
                ty: ColumnType::Bytes,
            },
        ))
    );
}

#[test]
fn mysql_keys_bounded_bytes_but_not_unbounded_bytes() {
    let keyed = |ty| {
        SchemaOp::CreateTable(
            Table::named("t")
                .column(ColumnDef::new("c", ty))
                .primary_key(["c"]),
        )
    };

    assert!(render_schema(&keyed(ColumnType::Binary(32)), &MySql).is_ok());
    assert!(render_schema(&keyed(ColumnType::VarBinary(32)), &MySql).is_ok());
    assert_eq!(
        render_schema(&keyed(ColumnType::Bytes), &MySql),
        Err(RenderError::Schema(Box::new(SchemaError::Unindexable {
            column: "c",
            ty: ColumnType::Bytes,
            dialect: DialectId::MySql,
        })))
    );
}

/// Sessions whose `digest` references `tokens.digest` with `action`.
fn sessions(action: ReferentialAction) -> Table {
    Table::named("sessions")
        .column(ColumnDef::new("id", ColumnType::BigInt))
        .column(ColumnDef::new("digest", ColumnType::Binary(32)).nullable())
        .primary_key(["id"])
        .foreign_key(
            ForeignKey::new(
                ["digest"],
                Reference {
                    table: TableRef::new("tokens"),
                    columns: &["digest"],
                },
            )
            .on_delete(action),
        )
}

#[test]
fn mysql_refuses_a_fixed_length_column_in_a_foreign_key_with_a_referential_action() {
    for action in [ReferentialAction::Cascade, ReferentialAction::SetNull] {
        let [pg, my, lite] = all(&SchemaOp::CreateTable(sessions(action)));

        assert_eq!(
            my,
            Err(RenderError::Schema(Box::new(
                SchemaError::LengthCheckedKey {
                    column: "digest",
                    ty: ColumnType::Binary(32),
                    dialect: DialectId::MySql,
                }
            ))),
            "{action:?}"
        );
        assert!(pg.is_ok() && lite.is_ok(), "{action:?}");
    }
}

#[test]
fn mysql_keeps_the_length_check_of_a_fixed_length_column_in_a_restricting_foreign_key() {
    for action in [ReferentialAction::NoAction, ReferentialAction::Restrict] {
        let [_, my, _] = ok(&SchemaOp::CreateTable(sessions(action)));

        assert!(
            my.contains("`digest` VARBINARY(32) CHECK (length(`digest`) = 32)"),
            "{action:?}: {my}"
        );
    }
}

/// MySQL restricts only the referencing columns: a checked key may still be
/// referenced by a cascading or nulling foreign key of another table.
#[test]
fn mysql_keeps_the_length_check_of_a_fixed_length_key_that_others_reference() {
    let [_, my, _] = ok(&SchemaOp::CreateTable(tokens()));

    assert!(my.contains("CHECK (length(`digest`) = 32)"), "{my}");
}
