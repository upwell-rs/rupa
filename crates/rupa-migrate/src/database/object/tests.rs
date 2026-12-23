//! How an object is named in an error or a warning.

use super::*;

#[test]
fn an_object_is_shown_with_all_that_is_part_of_its_name() {
    let view = DatabaseObject::new(ObjectKind::View, "totals");
    let sequence = DatabaseObject {
        schema: Some("app".to_owned()),
        ..DatabaseObject::new(ObjectKind::Sequence, "numbers")
    };
    let function = DatabaseObject {
        schema: Some("app".to_owned()),
        arguments: Some(vec!["integer".to_owned(), "text[]".to_owned()]),
        ..DatabaseObject::new(ObjectKind::Function, "sum")
    };
    let procedure = DatabaseObject {
        arguments: Some(Vec::new()),
        ..DatabaseObject::new(ObjectKind::Procedure, "clean")
    };
    let trigger = DatabaseObject {
        table: Some("users".to_owned()),
        ..DatabaseObject::new(ObjectKind::Trigger, "touch")
    };
    let elsewhere = DatabaseObject {
        schema: Some("app".to_owned()),
        ..trigger.clone()
    };

    assert_eq!(view.to_string(), "view `totals`");
    assert_eq!(sequence.to_string(), "sequence `app.numbers`");
    assert_eq!(function.to_string(), "function `app.sum(integer, text[])`");
    assert_eq!(procedure.to_string(), "procedure `clean()`");
    assert_eq!(trigger.to_string(), "trigger `touch` on table `users`");
    assert_eq!(
        elsewhere.to_string(),
        "trigger `touch` on table `app.users`"
    );
}
