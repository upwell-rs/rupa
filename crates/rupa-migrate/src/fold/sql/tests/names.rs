//! Quoted, unquoted, qualified and generated names.

use super::{fold, folded, refusal, table};
use crate::{DatabaseColumnType, DatabaseTypeKind};

#[test]
fn an_unquoted_name_is_lower_case_and_a_quoted_one_is_kept() {
    let schema = folded(
        r#"CREATE TABLE Notes ("Id" int, TITLE text, "a ""b""" int);
           ALTER TABLE NOTES RENAME COLUMN "Id" TO "ID";
           ALTER TABLE "notes" DROP COLUMN Title;"#,
    );
    let names: Vec<_> = table(&schema, "notes")
        .columns
        .iter()
        .map(|column| column.name.as_str())
        .collect();

    assert_eq!(names, ["ID", "a \"b\""]);
    assert_eq!(
        refusal(&["CREATE TABLE notes (id int)", r#"DROP TABLE "Notes""#]).to_string(),
        "2, line 1 (`DROP TABLE \"Notes\"`): no earlier migration creates table `Notes`"
    );
}

#[test]
fn public_is_the_schema_of_names_without_one() {
    let schema = folded(
        "CREATE TYPE public.mood AS ENUM ('a');
         CREATE TABLE public.t (id int PRIMARY KEY, m mood, other public.mood);
         CREATE TABLE u (t_id int REFERENCES public.t);
         CREATE INDEX t_m ON t (m);
         ALTER TABLE t DROP COLUMN other;
         DROP INDEX public.t_m;",
    );
    let mood = DatabaseColumnType::Named {
        schema: None,
        name: "mood".to_owned(),
    };

    assert_eq!(table(&schema, "t").schema, None);
    assert_eq!(table(&schema, "t").columns[1].ty, mood);
    assert_eq!(table(&schema, "t").indexes, []);
    assert_eq!(table(&schema, "u").foreign_keys[0].schema, None);
}

#[test]
fn a_later_migration_drops_a_constraint_by_its_generated_name() {
    let table_name = "a_table_whose_name_is_so_long_that_postgresql_has_to_cut_it_somewhere";
    let column = "a_column_whose_name_is_so_long_that_postgresql_has_to_cut_it_somewhere_too";
    let create = format!(
        "CREATE TABLE {table_name} (
             {column} int UNIQUE,
             other int REFERENCES {table_name} ({column})
         )"
    );
    let drop = format!(
        "ALTER TABLE {table_name}
             DROP CONSTRAINT a_table_whose_name_is_so_long_that_postgresql_has_to_other_fkey,
             DROP CONSTRAINT a_table_whose_name_is_so_long_a_column_whose_name_is_so_lon_key"
    );
    let schema = fold(&[&create, &drop]).unwrap_or_else(|error| panic!("{error}"));
    let cut = table(&schema, &table_name[..63]);

    assert_eq!(cut.columns[0].name, column[..63]);
    assert_eq!((cut.uniques.len(), cut.foreign_keys.len()), (0, 0));
}

#[test]
fn labels_go_before_after_and_last() {
    let schema = folded(
        "CREATE TYPE mood AS ENUM ('b', 'd');
         ALTER TYPE mood ADD VALUE 'a' BEFORE 'b';
         ALTER TYPE mood ADD VALUE 'c' AFTER 'b';
         ALTER TYPE mood ADD VALUE 'e';
         ALTER TYPE mood ADD VALUE IF NOT EXISTS 'a';
         ALTER TYPE mood RENAME VALUE 'e' TO 'it''s f';",
    );

    assert_eq!(
        schema.types[0].kind,
        DatabaseTypeKind::Enum(["a", "b", "c", "d", "it's f"].map(str::to_owned).to_vec())
    );
}
