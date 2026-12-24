//! Tests of which code the options give.

use syn::parse_quote;

use super::*;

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

    let code = ReadModel::parse(input)
        .and_then(|model| model.expand_writes())
        .expect("a model");

    assert!(code.is_empty(), "{code}");
}
