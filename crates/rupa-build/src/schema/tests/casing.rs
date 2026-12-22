//! The `rename_all` a generated enum's variants take.

use super::strings;
use crate::schema::casing::{Casing, choose};

#[test]
fn the_casing_that_fits_the_most_labels_wins() {
    let variants = strings(&["InProgress", "Done", "New"]);

    assert_eq!(
        choose(&variants, &strings(&["in_progress", "done", "new"])),
        Some(Casing::Snake)
    );
    assert_eq!(
        choose(&variants, &strings(&["in_progress", "done", "NEW"])),
        Some(Casing::Snake)
    );
    assert_eq!(
        choose(&variants, &strings(&["IN-PROGRESS", "DONE", "new"])),
        Some(Casing::ScreamingKebab)
    );
}

#[test]
fn a_tie_with_the_written_form_keeps_the_variants_as_written() {
    let cases: [(&[&str], &[&str]); 3] = [
        (&["Low", "High"], &["Low", "high"]),
        (&["InProgress", "Done"], &["InProgress", "done"]),
        (&["InProgress", "Done"], &["in progress", "--"]),
    ];

    for (variants, labels) in cases {
        assert_eq!(
            choose(&strings(variants), &strings(labels)),
            None,
            "{labels:?}"
        );
    }
}
