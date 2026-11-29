use rupa_core::{Column, JsonKind};

struct Opaque;

fn main() {
    let _: Column<(), Opaque, JsonKind> = Column::json_in(rupa_core::ir::TableRef::new("t"), "blob");
}
