//! Canonical records for table and column comments.

use rupa_core::schema::ColumnDef;

use super::Encoder;

impl Encoder<'_> {
    /// What a table adds to its record when it or a column of it has a
    /// comment: the table's comment, then each commented column's position
    /// and text. A table without any adds nothing, so it encodes as it did
    /// before comments existed.
    pub(super) fn table_comments(&mut self, comment: Option<&str>, columns: &[ColumnDef]) {
        let commented: Vec<_> = columns
            .iter()
            .enumerate()
            .filter_map(|(position, column)| column.comment.map(|text| (position, text)))
            .collect();

        if comment.is_none() && commented.is_empty() {
            return;
        }

        self.str("comments");
        self.opt(comment);
        self.len(commented.len());

        for (position, text) in commented {
            self.len(position);
            self.str(text);
        }
    }

    /// What a column outside a table definition adds to its record when it
    /// has a comment. One without adds nothing, so it encodes as it did
    /// before comments existed.
    pub(super) fn column_comment(&mut self, column: &ColumnDef) {
        if let Some(text) = column.comment {
            self.str("comment");
            self.str(text);
        }
    }
}
