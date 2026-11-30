use super::*;

fn raw(url: &str) -> Vec<&str> {
    url_passwords(url).iter().map(UrlPassword::raw).collect()
}

#[test]
fn userinfo_passwords_are_found_as_each_driver_reads_them() {
    for (url, expected) in [
        ("postgres://app:s3cret@db/app", vec!["s3cret"]),
        ("postgres://app:pa/ss@db/app", vec!["pa/ss"]),
        ("postgresql://app:pa?ss@db/app", vec!["pa?ss"]),
        ("POSTGRES://app:pa#ss@db/app", vec!["pa#ss"]),
        ("postgres://app:s3cr@t@db/app", vec!["s3cr@t", "s3cr"]),
        ("mysql://app:s3cr@t@db/app", vec!["s3cr@t", "s3cr"]),
        ("mysql://app:pa/ss@db/app", vec!["pa/ss"]),
        ("postgres://app@db/app", vec![]),
        ("postgres://app:@db/app", vec![]),
        ("sqlite://data/app.db", vec![]),
        ("sqlite::memory:", vec![]),
    ] {
        assert_eq!(raw(url), expected, "{url}");
    }
}

#[test]
fn query_passwords_run_to_the_next_ampersand() {
    for (url, expected) in [
        (
            "mysql://db/app?user=app&password=hunter2&ssl-mode=required",
            vec!["hunter2"],
        ),
        ("postgres://db/app?sslpassword=hunter2", vec!["hunter2"]),
        (
            "postgres://db/app?sslmode=require&PASSWORD=a#b",
            vec!["a#b"],
        ),
        ("postgres://db/app?pass%77ord=hunter2", vec!["hunter2"]),
        ("postgres://db/app?passwordless=1&password=", vec![]),
    ] {
        assert_eq!(raw(url), expected, "{url}");
    }
}

#[test]
fn password_params_match_as_query_keys_do() {
    for key in [
        "password",
        "PASSWORD",
        " Pass ",
        "sslpassword",
        "pass%77ord",
    ] {
        assert!(is_password_param(key), "{key}");
    }

    for key in ["passwordless", "user", "sslmode", ""] {
        assert!(!is_password_param(key), "{key}");
    }
}

#[test]
fn keyword_passwords_are_found_as_tokio_postgres_reads_them() {
    for (dsn, expected) in [
        ("host=db password=hunter2 dbname=app", "hunter2"),
        ("host=db password = hunter2 dbname=app", "hunter2"),
        ("host=db\tpassword=\n'two words' dbname=app", "two words"),
        ("host=db password='it\\'s two' dbname=app", "it's two"),
        ("host=db password=a\\ b dbname=app", "a b"),
        ("junk host=db password=hunter2", "hunter2"),
    ] {
        let found = url_passwords(dsn);

        assert_eq!(found.len(), 1, "{dsn}");
        assert_eq!(found[0].decoded(), expected, "{dsn}");
    }
}

#[test]
fn decoding_follows_the_encoding_of_the_span() {
    let userinfo = url_passwords("postgres://app:p%40ss+w@db/app");
    let query = url_passwords("mysql://db/app?password=p%40ss+w");

    assert_eq!(userinfo.len(), 1);
    assert_eq!(query.len(), 1);
    assert_eq!(userinfo[0].decoded(), "p@ss+w");
    assert_eq!(query[0].decoded(), "p@ss w");
    assert_eq!(query[0].raw(), "p%40ss+w");
}

#[test]
fn redact_url_masks_every_span_in_place() {
    for (url, expected) in [
        ("postgres://app:pa/ss@db/app", "postgres://app:***@db/app"),
        (
            "postgres://app:s3cr@t@db:5432/app?sslmode=require",
            "postgres://app:***@db:5432/app?sslmode=require",
        ),
        (
            "mysql://app:a@db/app?password=b&ssl-mode=required",
            "mysql://app:***@db/app?password=***&ssl-mode=required",
        ),
        (
            "host=db password = 'two words' dbname=app",
            "host=db password = '***' dbname=app",
        ),
    ] {
        assert_eq!(redact_url(url), expected, "{url}");
    }

    assert!(matches!(
        redact_url("postgres://app@db/app"),
        Cow::Borrowed("postgres://app@db/app")
    ));
}

#[test]
fn debug_never_shows_the_password() {
    let found = url_passwords("postgres://app:hunter2@db/app");

    assert_eq!(found.len(), 1);
    assert!(!format!("{found:?}").contains("hunter2"));
}

#[test]
fn secret_forms_cover_the_decoded_and_json_escaped_password() {
    let forms = secret_forms("p%40ss\"w");

    for form in ["p%40ss\"w", "p@ss\"w", "p@ss\\\"w"] {
        assert!(forms.iter().any(|f| f == form), "{form} in {forms:?}");
    }

    assert!(secret_forms("").is_empty());
}

#[test]
fn secret_forms_cover_both_cases_of_percent_escapes() {
    let forms = secret_forms("a%2fb%2Fc%zz%");

    for form in ["a%2fb%2fc%zz%", "a%2Fb%2Fc%zz%", "a/b/c%zz%"] {
        assert!(forms.iter().any(|f| f == form), "{form} in {forms:?}");
    }
}
