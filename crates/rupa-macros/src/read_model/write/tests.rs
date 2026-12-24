//! Tests of what the write options need of a model's fields.

use syn::{DeriveInput, parse_quote};

use super::*;

fn writes(input: DeriveInput) -> syn::Result<String> {
    let code = ReadModel::parse(input)?.expand_writes()?;

    Ok(code.to_string())
}

fn refused(input: DeriveInput) -> String {
    match writes(input) {
        Ok(code) => panic!("the input should be refused: {code}"),
        Err(error) => error.to_string(),
    }
}

#[test]
fn a_read_only_model_gets_no_code() {
    let input = parse_quote! {
        #[model(entity = Line)]
        struct LineRow {
            #[group_by(order_id)]
            order: i64,
            #[count]
            lines: i64,
        }
    };

    let code = writes(input).expect("a model");

    assert_eq!(code, "");
}

#[test]
fn a_model_of_groups_is_not_written() {
    let grouped = parse_quote! {
        #[model(entity = Line, update)]
        struct Lines {
            #[group_by(order_id)]
            order: i64,
        }
    };
    let counted = parse_quote! {
        #[model(entity = Line, insert(parent = order_id))]
        struct Lines {
            #[count]
            lines: i64,
        }
    };

    let grouped = refused(grouped);
    let counted = refused(counted);

    assert!(grouped.starts_with("`update` writes rows"), "{grouped}");
    assert!(
        grouped.contains("`order` is a `#[group_by]` key"),
        "{grouped}"
    );
    assert!(counted.starts_with("`insert` writes rows"), "{counted}");
    assert!(counted.contains("`lines` is an aggregate"), "{counted}");
}

#[test]
fn an_update_needs_a_key() {
    let input = parse_quote! {
        #[model(entity = Line, insert, update)]
        struct LineEdit {
            id: i64,
        }
    };

    let error = refused(input);

    assert!(
        error.contains("mark each key field with `#[id]`"),
        "{error}"
    );
}

#[test]
fn two_fields_of_one_column_are_refused_however_they_name_it() {
    let inputs: [DeriveInput; 3] = [
        parse_quote! {
            #[model(entity = Line, insert)]
            struct LineEdit { sku: String, #[from(sku)] code: String }
        },
        parse_quote! {
            #[model(entity = Line, insert)]
            struct LineEdit { sku: String, #[from(Line::sku)] code: String }
        },
        parse_quote! {
            #[model(entity = Line, left_join = Line as other on (Line::id == other::id), insert)]
            struct LineEdit { sku: String, #[from(Line::sku, source = 0)] code: String }
        },
    ];

    for input in inputs {
        let error = refused(input);

        assert!(
            error.contains("`sku` and `code` both hold the column `sku`"),
            "{error}"
        );
    }
}

#[test]
fn a_column_of_a_joined_table_is_not_written() {
    let input = parse_quote! {
        #[model(entity = Line, left_join = Line as other on (Line::id == other::id), insert)]
        struct LineEdit {
            sku: String,
            #[from(other::sku)]
            before: Option<String>,
        }
    };

    let code = writes(input).expect("a model");

    assert!(code.contains("self . sku"), "{code}");
    assert!(!code.contains("self . before"), "{code}");
}
