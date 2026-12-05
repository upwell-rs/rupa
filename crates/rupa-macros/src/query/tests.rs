use super::*;

fn text(s: &str) -> SqlPart {
    SqlPart::Text(s.into())
}
fn param(s: &str) -> SqlPart {
    SqlPart::Param(s.into())
}

#[test]
fn splits_named_parameters() {
    assert_eq!(
        split_sql("SELECT * FROM t WHERE a = $a AND b > $b_2").unwrap(),
        [
            text("SELECT * FROM t WHERE a = "),
            param("a"),
            text(" AND b > "),
            param("b_2")
        ]
    );
    assert_eq!(split_sql("$x").unwrap(), [param("x")]);
}

#[test]
fn ignores_dollars_in_quotes_and_comments() {
    let sql = "SELECT '$no', \"$col\" -- $c\n /* $d */ FROM t WHERE x = $yes";
    let parts = split_sql(sql).unwrap();
    assert_eq!(
        parts
            .iter()
            .filter(|p| matches!(p, SqlPart::Param(_)))
            .count(),
        1
    );
    assert_eq!(parts.last(), Some(&param("yes")));
}

#[test]
fn rejects_dialect_dependent_backslash_quotes() {
    let statements = [
        r"SELECT 'O\'Brien $literal', $yes",
        r"SELECT E'O\'Brien $literal', $yes",
        r"SELECT 'a\' || $literal || \'b', $yes",
        r#"SELECT "a\"$literal", $yes"#,
        r"SELECT '\', $yes",
        r"SELECT 'a\\' AS value, $yes",
    ];

    for sql in statements {
        let error = split_sql(sql).expect_err("ambiguous quoting must not extract parameters");

        assert!(error.contains("backslash before a quote"), "{error}");
        assert!(error.contains("bind"), "{error}");
    }
}

#[test]
fn preserves_portable_quotes_and_literal_backslashes() {
    let literals = [
        r"'O''Brien $literal'",
        r#""a""$literal""#,
        r"'C:\data $literal'",
        "'東京 $literal'",
    ];

    for literal in literals {
        let sql = format!("SELECT {literal}, $yes");
        let parts = split_sql(&sql).expect("portable quoted SQL should split");

        assert_eq!(parts, [text(&format!("SELECT {literal}, ")), param("yes")]);
    }
}

#[test]
fn rejects_unsupported_placeholders() {
    assert!(
        split_sql("WHERE a = $1")
            .unwrap_err()
            .contains("positional")
    );
    assert!(
        split_sql("SELECT $tag$x$tag$")
            .unwrap_err()
            .contains("dollar-quoted")
    );
    assert!(split_sql("WHERE a = $").is_err());
    assert!(split_sql("WHERE a = 'open").is_err());
}

/// Whether `#[query(<attr>)] <item>;` is built once.
fn once(attr: &str, item: &str) -> bool {
    let attr: QueryAttr = syn::parse_str(attr).expect("the attribute parses");
    let item: syn::TraitItemFn = syn::parse_str(item).expect("the method parses");
    let sig = Signature::from_sig(&item.sig, &attr).expect("the signature reads");

    built_once(&attr, &sig, &item.sig.generics)
}

#[test]
fn statements_whose_params_only_stand_for_values_are_built_once() {
    let cases = [
        ("get", "fn f(id: i64) -> Option<User>;"),
        ("get", "fn f(key: (&str, &'a str)) -> Option<User>;"),
        ("filter = email == $e", "fn f(e: &str) -> Option<User>;"),
        (
            "filter = a == $a && (b > $b || !(c == $c))",
            "fn f(a: i64, b: i64, c: bool) -> Vec<User>;",
        ),
        (
            "filter = active == true, order_by = id, limit = 10",
            "fn f() -> Vec<User>;",
        ),
        (
            "filter = email is_null || dsl::lower(email) == $n",
            "fn f(n: &str) -> Vec<User>;",
        ),
        (
            "filter = dsl::lower(email) == dsl::lower(nick)",
            "fn f() -> Vec<User>;",
        ),
        (
            "sql = \"SELECT * FROM t WHERE a = $a\"",
            "fn f(a: String) -> Vec<User>;",
        ),
        ("filter = id == $id", "fn f(id: i64) -> Vec<Row<'static>>;"),
        ("insert", "fn f(user: &User) -> u64;"),
        ("insert, returning", "fn f(user: NewUser<'_>) -> User;"),
        (
            "upsert, on = id, update = name",
            "fn f(user: &User) -> bool;",
        ),
        ("update", "fn f(patch: &Rename<'a>) -> bool;"),
        ("delete", "fn f(user: &User) -> bool;"),
        ("delete, entity = User", "fn f(id: &str) -> bool;"),
        (
            "delete, entity = User, filter = name == $name",
            "fn f(name: &str) -> u64;",
        ),
    ];

    for (attr, item) in cases {
        assert!(once(attr, item), "{attr} / {item}");
    }
}

#[test]
fn statements_shaped_by_a_param_or_unnameable_in_a_static_are_built_per_call() {
    let cases = [
        ("filter = $f", "fn f(f: Expr<bool>) -> Vec<User>;"),
        (
            "filter = a == $a && $f",
            "fn f(a: i64, f: Expr<bool>) -> Vec<User>;",
        ),
        ("filter = !$f", "fn f(f: Expr<bool>) -> Vec<User>;"),
        ("filter = id in $ids", "fn f(ids: &[i64]) -> Vec<User>;"),
        (
            "filter = dsl::ilike(email, $p)",
            "fn f(p: &str) -> Vec<User>;",
        ),
        (
            "filter = active == true, limit = $n",
            "fn f(n: u64) -> Vec<User>;",
        ),
        (
            "filter = active == true, offset = $n",
            "fn f(n: u64) -> Vec<User>;",
        ),
        (
            "filter = active == true, page = $p",
            "fn f(p: Page) -> Vec<User>;",
        ),
        (
            "filter = id == $id",
            "fn f<T: Into<i64>>(id: T) -> Vec<User>;",
        ),
        (
            "filter = id == $id",
            "fn f<const N: usize>(id: i64) -> Vec<User>;",
        ),
        (
            "filter = id == $id",
            "fn f(id: impl Into<i64>) -> Vec<User>;",
        ),
        ("filter = id == $id", "fn f(id: Self) -> Vec<User>;"),
        ("filter = id == $id", "fn f(id: i64) -> Vec<Row<'a>>;"),
        ("insert", "fn f(users: &[User]) -> u64;"),
        ("insert", "fn f(users: Vec<NewUser<'_>>) -> u64;"),
        (
            "upsert, on = id, update = name",
            "fn f(users: &Vec<User>) -> u64;",
        ),
        (
            "filter = active == true",
            "fn f() -> impl Iterator<Item = User>;",
        ),
        ("filter = active == true", "fn f() -> Paged<User>;"),
    ];

    for (attr, item) in cases {
        assert!(!once(attr, item), "{attr} / {item}");
    }
}

#[test]
fn a_placeholder_names_its_argument_with_every_lifetime_inferred() {
    let named = |ty: &str| {
        placeholder_type(&syn::parse_str(ty).expect("the type parses")).map(|t| t.to_string())
    };

    assert_eq!(named("&'a str").as_deref(), Some("& '_ str"));
    assert_eq!(
        named("(&str, &'k [u8])").as_deref(),
        Some("(& str , & '_ [u8])")
    );
    assert_eq!(named("&'static str").as_deref(), Some("& 'static str"));
    assert_eq!(
        named("Option<&'a str>").as_deref(),
        Some("Option < & '_ str >")
    );
    assert_eq!(named("impl AsRef<str>"), None);
    assert_eq!(named("Vec<_>"), None);
}
