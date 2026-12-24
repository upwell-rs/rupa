//! The tokens of a type a statement names.

use rupa_core::SqlType;
use rupa_core::custom::CustomType;

use super::Shape;

impl<'a, 'b> Shape<'a, 'b> {
    /// The target of a cast. PostgreSQL names a custom type in it, and an
    /// array by its element; the other dialects write the same for every
    /// type of a kind.
    pub(super) fn cast_type(&mut self, ty: SqlType) {
        self.push(u64::from(ty.tag()));

        if let SqlType::Custom(custom @ CustomType { name, .. }) = ty {
            self.text(name.map_or("", |name| name.quoted()));
            self.push(u64::from(custom.is_set()));

            if let Some(element) = custom.element() {
                self.cast_type(element);
            }
        }
    }
}
