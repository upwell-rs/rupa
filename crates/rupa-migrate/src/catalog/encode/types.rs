//! The records of the steps that create and change types of one's own.

use rupa_core::schema::{TypeChange, TypeKind, TypeRef, ValuePosition};

use super::Encoder;

impl Encoder<'_> {
    pub(super) fn type_ref(&mut self, ty: TypeRef) {
        self.opt(ty.schema);
        self.str(ty.name);
    }

    pub(super) fn type_kind(&mut self, kind: TypeKind) {
        self.str(kind.as_str());
    }

    pub(super) fn type_change(&mut self, change: &TypeChange) {
        match change {
            TypeChange::AddValue { value, position } => {
                self.str("add-value");
                self.str(value);

                match position {
                    ValuePosition::Before(other) => {
                        self.str("before");
                        self.str(other);
                    }
                    ValuePosition::After(other) => {
                        self.str("after");
                        self.str(other);
                    }
                    ValuePosition::Last => self.str("last"),
                    other => {
                        self.str("other");
                        self.str(&format!("{other:?}"));
                    }
                }
            }
            TypeChange::RenameValue { from, to } => {
                self.str("rename-value");
                self.str(from);
                self.str(to);
            }
            TypeChange::AddAttribute { name, ty } => {
                self.str("add-attribute");
                self.str(name);
                self.ty(*ty);
            }
            TypeChange::RenameAttribute { from, to } => {
                self.str("rename-attribute");
                self.str(from);
                self.str(to);
            }
            TypeChange::DropAttribute { name } => {
                self.str("drop-attribute");
                self.str(name);
            }
            TypeChange::AlterAttribute { name, ty } => {
                self.str("alter-attribute");
                self.str(name);
                self.ty(*ty);
            }
            other => {
                self.str("other");
                self.str(&format!("{other:?}"));
            }
        }
    }
}
