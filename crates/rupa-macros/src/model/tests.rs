//! Tests of how field types are recognized.

use super::*;

fn ty(source: &str) -> Type {
    syn::parse_str(source).expect("a type")
}

#[test]
fn scalar_types_are_recognized_by_name() {
    for source in [
        "i64",
        "String",
        "std::string::String",
        "Option<bool>",
        "Vec<u8>",
        "uuid::Uuid",
        "chrono::DateTime<chrono::Utc>",
        "Option<NaiveDateTime>",
    ] {
        assert!(known_scalar(&ty(source)), "{source}");
    }
}

#[test]
fn other_types_are_asked_for_their_kind() {
    for source in [
        "Prefs",
        "Json<Prefs>",
        "Option<Json<Prefs>>",
        "Vec<String>",
        "Option<Prefs>",
        "DateTime<FixedOffset>",
        "u32",
        "<T as Trait>::Assoc",
        "String<X>",
    ] {
        assert!(!known_scalar(&ty(source)), "{source}");
    }
}

/// Every macro, expanded with the crate root `my::root`: generated code names
/// `my::root::__macro_support` and never `::rupa`.
#[test]
fn every_macro_names_its_crate_root() {
    let entity: DeriveInput = syn::parse_quote! {
        #[rupa(crate = my::root)]
        #[entity(table = "labels", get, insert, update, update_columns, delete)]
        struct Label {
            #[id]
            id: i64,
            name: String,
        }
    };
    let model: DeriveInput = syn::parse_quote! {
        #[rupa(crate = my::root)]
        #[model(entity = Label)]
        struct Line {
            #[from(Label::id)]
            id: i64,
            #[count]
            labels: i64,
        }
    };
    let written: DeriveInput = syn::parse_quote! {
        #[rupa(crate = my::root)]
        #[model(entity = Label, insert, update)]
        struct LabelEdit<N> {
            #[id]
            id: i64,
            name: N,
        }
    };
    let filter: DeriveInput = syn::parse_quote! {
        #[rupa(crate = my::root)]
        #[filter(entity = Label)]
        struct LabelFilter {
            #[filter(eq = name)]
            name: Option<String>,
        }
    };
    let new_label: DeriveInput = syn::parse_quote! {
        #[rupa(crate = my::root)]
        #[insertable(entity = Label)]
        struct NewLabel {
            name: String,
        }
    };
    let rename: DeriveInput = syn::parse_quote! {
        #[rupa(crate = my::root)]
        #[updatable(entity = Label)]
        struct Rename {
            #[id]
            id: i64,
            name: Option<String>,
        }
    };
    let expansions = [
        ("Entity", crate::entity::derive(entity)),
        ("Filter", crate::filter::derive(filter)),
        ("Insertable", crate::capability::insertable(new_label)),
        ("Updatable", crate::capability::updatable(rename)),
        ("Model", crate::read_model::derive(model)),
        ("Model that writes", crate::read_model::derive(written)),
        (
            "query",
            crate::query::query_fn(
                quote!(crate = my::root, filter = id == $id),
                quote!(
                    fn by_id(id: i64) -> Option<Label>;
                ),
            ),
        ),
        (
            "repository",
            crate::repository::repository(
                quote!(crate = my::root),
                quote! {
                    trait Labels {
                        #[query(filter = name == $name, order_by = id)]
                        fn named(&self, name: &str) -> Result<Vec<Label>, E>;
                    }
                },
            ),
        ),
        (
            "on",
            crate::on::on(quote!(
                #[rupa(crate = my::root)]
                Label::id
                    == Line::id
            )),
        ),
        (
            "table",
            crate::table::table(
                quote!(#[rupa(crate = my::root)] Labels = "labels" { #[id] id: i64 }),
            ),
        ),
        (
            "table as Row",
            crate::table::table(quote! {
                #[rupa(crate = my::root)]
                Labels = "labels" as LabelRow { #[id] id: i64, name: String }
            }),
        ),
        (
            "function",
            crate::dsl_fn::function(
                quote!(crate = my::root),
                quote! {
                    fn shout(text: Expr<String>) -> Expr<String> {
                        Expr::call("upper", [text])
                    }
                },
            ),
        ),
    ];

    for (name, expansion) in expansions {
        let code = match expansion {
            Ok(code) => code.to_string(),
            Err(e) => panic!("{name} does not expand: {e}"),
        };

        assert!(
            code.contains("my :: root :: __macro_support"),
            "{name}: {code}"
        );
        assert!(
            !code.contains(":: rupa ::"),
            "{name} names `::rupa`: {code}"
        );
    }
}
