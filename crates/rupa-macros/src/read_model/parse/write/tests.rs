//! Tests of the write options and `#[id]`.

use syn::{DeriveInput, parse_quote};

use super::*;
use crate::read_model::parse::ReadModel;

fn parsed(input: DeriveInput) -> ReadModel {
    ReadModel::parse(input).unwrap_or_else(|error| panic!("a model: {error}"))
}

fn refused(input: DeriveInput) -> String {
    match ReadModel::parse(input) {
        Ok(_) => panic!("the input should be refused"),
        Err(error) => error.to_string(),
    }
}

fn options(input: DeriveInput) -> Vec<WriteOption> {
    parsed(input)
        .writes
        .0
        .into_iter()
        .map(|(option, _)| option)
        .collect()
}

fn with_options(options: proc_macro2::TokenStream) -> DeriveInput {
    parse_quote! {
        #[model(entity = Line, #options)]
        struct LineEdit {
            sku: String,
        }
    }
}

#[test]
fn a_model_without_options_writes_nothing() {
    let input = parse_quote! {
        #[model(entity = Line)]
        struct LineRow {
            sku: String,
        }
    };

    let options = options(input);

    assert_eq!(options, []);
}

#[test]
fn each_option_is_recorded_in_order() {
    let parent = || vec![parse_quote!(order_id)];
    let cases = [
        (
            quote::quote!(insert),
            vec![WriteOption::Insert { parent: Vec::new() }],
        ),
        (quote::quote!(update), vec![WriteOption::Update]),
        (
            quote::quote!(insert(parent = order_id)),
            vec![WriteOption::Insert { parent: parent() }],
        ),
        (
            quote::quote!(insert(parent = (order_id))),
            vec![WriteOption::Insert { parent: parent() }],
        ),
        (
            quote::quote!(insert(parent = (stack, key,)), update),
            vec![
                WriteOption::Insert {
                    parent: vec![parse_quote!(stack), parse_quote!(key)],
                },
                WriteOption::Update,
            ],
        ),
        (
            quote::quote!(update, insert(parent = order_id,), snapshot = false),
            vec![
                WriteOption::Update,
                WriteOption::Insert { parent: parent() },
            ],
        ),
    ];

    for (given, expected) in cases {
        let name = given.to_string();

        let recorded = options(with_options(given));

        assert_eq!(recorded, expected, "{name}");
    }
}

#[test]
fn options_of_several_attributes_are_one_list() {
    let input = parse_quote! {
        #[model(entity = Line, insert)]
        #[model(update)]
        struct LineEdit {
            sku: String,
        }
    };

    let options = options(input);

    assert_eq!(
        options,
        [
            WriteOption::Insert { parent: Vec::new() },
            WriteOption::Update
        ]
    );
}

#[test]
fn wrong_options_are_refused() {
    let cases = [
        (quote::quote!(insert, insert), "`insert` given twice"),
        (
            quote::quote!(insert, insert(parent = order_id)),
            "`insert` given twice",
        ),
        (quote::quote!(update, update), "`update` given twice"),
        (
            quote::quote!(upsert),
            "unknown `model` option; expected `entity`, `inner_join`, `left_join`, `snapshot`, \
             `insert` or `update`",
        ),
        (
            quote::quote!(insert = true),
            "`insert` takes no value; the columns the parent supplies are `insert(parent = column)` \
             or `insert(parent = (a, b))`",
        ),
        (
            quote::quote!(update = true),
            "`update` is a flag and takes no value",
        ),
        (
            quote::quote!(update(parent = order_id)),
            "`update` is a flag and takes no value",
        ),
        (
            quote::quote!(insert()),
            "name the columns the parent supplies: `insert(parent = column)` or \
             `insert(parent = (a, b))`",
        ),
        (
            quote::quote!(insert(child = order_id)),
            "expected `parent = column` or `parent = (a, b)`",
        ),
        (
            quote::quote!(insert(parent = order_id, parent = tenant_id)),
            "`parent` given twice",
        ),
        (
            quote::quote!(insert(parent = (stack, key), parent = tenant_id)),
            "`parent` given twice",
        ),
        (
            quote::quote!(insert(parent = (stack, stack))),
            "`stack` given twice",
        ),
        (
            quote::quote!(insert(parent = ())),
            "expected at least one field",
        ),
        (quote::quote!(insert(parent)), "expected `=`"),
        (
            quote::quote!(insert(parent = Line::order_id)),
            "expected `,`",
        ),
    ];

    for (given, expected) in cases {
        let name = given.to_string();

        let error = refused(with_options(given));

        assert_eq!(error, expected, "{name}");
    }
}

#[test]
fn id_marks_a_column_of_the_base() {
    let input = parse_quote! {
        #[model(entity = Line)]
        struct LineRow {
            #[id]
            id: Option<i64>,
            #[id]
            #[from(order_id)]
            order: i64,
            sku: String,
        }
    };

    let ids: Vec<bool> = parsed(input)
        .fields
        .iter()
        .map(|f| f.id.is_some())
        .collect();

    assert_eq!(ids, [true, true, false]);
}

#[test]
fn wrong_ids_are_refused() {
    let not_a_column = "`#[id]` marks a key column of the base: a plain field or `#[from(column)]`";
    let cases: [(DeriveInput, &str); 5] = [
        (
            parse_quote! {
                #[model(entity = Line)]
                struct LineRow { #[id] #[id] id: i64 }
            },
            "`#[id]` given twice",
        ),
        (
            parse_quote! {
                #[model(entity = Line)]
                struct LineRow { #[id(generated)] id: i64 }
            },
            "`#[id]` takes no value on a model: the entity says which columns the database \
             generates",
        ),
        (
            parse_quote! {
                #[model(entity = Line)]
                struct LineRow { #[id] #[from(Order::id)] id: i64 }
            },
            not_a_column,
        ),
        (
            parse_quote! {
                #[model(entity = Line)]
                struct LineRow { #[id] #[inner_join] order: Order }
            },
            not_a_column,
        ),
        (
            parse_quote! {
                #[model(entity = Line)]
                struct LineRow { #[id] #[count] rows: i64 }
            },
            not_a_column,
        ),
    ];

    for (input, expected) in cases {
        let error = refused(input);

        assert_eq!(error, expected);
    }
}
