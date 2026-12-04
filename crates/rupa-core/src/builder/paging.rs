//! Pages of a select: [`Page`], a limit and an offset.

use crate::entity::Entity;
use crate::page::Page;

use super::SelectBuilder;

impl<E: Entity> SelectBuilder<E> {
    /// Returns one [`Page`]: its `limit` rows after its `offset`.
    pub fn page(self, page: Page) -> Self {
        self.limit(page.limit).offset(page.offset)
    }
}
