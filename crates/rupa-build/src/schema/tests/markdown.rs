//! Tests that database text is escaped in generated rustdoc.

use crate::schema::docs;

#[test]
fn database_text_in_docs_shows_as_written() {
    assert_eq!(
        docs::escaped("> ```\n- a <b> & 1. #"),
        "\\> \\`\\`\\`\n\\- a \\<b\\> \\& 1\\. \\#"
    );
    assert_eq!(docs::escaped("plain words"), "plain words");
}

#[test]
fn a_code_span_holds_any_name_on_one_line() {
    assert_eq!(docs::code("notes"), "`notes`");
    assert_eq!(docs::code("back`tick"), "``back`tick``");
    assert_eq!(docs::code("`edge``"), "``` `edge`` ```");
    assert_eq!(docs::code("a\r\nb\nc\rd"), "`a b c d`");
    assert_eq!(docs::code("<script>"), "`<script>`");
    assert_eq!(docs::code(""), "` `");
}
