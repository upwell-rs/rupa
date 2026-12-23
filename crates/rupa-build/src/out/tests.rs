//! Tests of the cargo::error directives a build error becomes.

use super::*;

#[test]
fn each_line_of_a_message_is_a_directive_of_its_own() {
    let message = "the table `1\ncargo::warning=spoofed` gives no Rust name\r\nsecond\rthird";

    let directives: Vec<String> = directives(Directive::Error, message).collect();

    assert_eq!(
        directives,
        [
            "cargo::error=the table `1",
            "cargo::error=cargo::warning=spoofed` gives no Rust name",
            "cargo::error=second",
            "cargo::error=third",
        ]
    );
}
