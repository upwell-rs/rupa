//! The record of one schema operation: a tag, then its parts.

use rupa_core::schema::SchemaOp;

use super::Encoder;

impl Encoder<'_> {
    pub(in crate::catalog) fn schema(&mut self, op: &SchemaOp) {
        match op {
            SchemaOp::CreateTable(table) => {
                self.str("create-table");
                self.table(table);
            }
            SchemaOp::DropTable(table) => {
                self.str("drop-table");
                self.table_ref(*table);
            }
            SchemaOp::RenameTable { table, to } => {
                self.str("rename-table");
                self.table_ref(*table);
                self.str(to);
            }
            SchemaOp::AddColumn { table, column } => {
                self.str("add-column");
                self.table_ref(*table);
                self.column(column);
                self.column_comment(column);
            }
            SchemaOp::DropColumn { table, column } => {
                self.str("drop-column");
                self.table_ref(*table);
                self.str(column);
            }
            SchemaOp::RenameColumn { table, from, to } => {
                self.str("rename-column");
                self.table_ref(*table);
                self.str(from);
                self.str(to);
            }
            SchemaOp::CreateIndex(index) => {
                self.str("create-index");
                self.index(index);
            }
            SchemaOp::DropIndex { table, name } => {
                self.str("drop-index");
                self.table_ref(*table);
                self.str(name);
            }
            SchemaOp::AddConstraint { table, constraint } => {
                self.str("add-constraint");
                self.table_ref(*table);
                self.constraint(constraint);
            }
            SchemaOp::DropConstraint { table, name, kind } => {
                self.str("drop-constraint");
                self.table_ref(*table);
                self.str(name);
                self.constraint_kind(*kind);
            }
            SchemaOp::CommentTable { table, comment } => {
                self.str("comment-table");
                self.table_ref(*table);
                self.opt(*comment);
            }
            SchemaOp::CommentColumn { table, column } => {
                self.str("comment-column");
                self.table_ref(*table);
                self.column(column);
                self.column_comment(column);
            }
            SchemaOp::CreateType(ty) => {
                self.str("create-type");
                self.custom(ty);
            }
            SchemaOp::AlterType { ty, change } => {
                self.str("alter-type");
                self.type_ref(*ty);
                self.type_change(change);
            }
            SchemaOp::RenameType { ty, kind, to } => {
                self.str("rename-type");
                self.type_ref(*ty);
                self.type_kind(*kind);
                self.str(to);
            }
            SchemaOp::DropType { ty, kind } => {
                self.str("drop-type");
                self.type_ref(*ty);
                self.type_kind(*kind);
            }
        }
    }
}
