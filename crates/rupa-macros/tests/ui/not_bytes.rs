use rupa::prelude::*;
/// A table with byte columns.
#[derive(Entity)]
#[entity(table = "files", update_columns)]
struct File { #[id] id: i64, body: Vec<u8>, thumbnail: Option<Vec<u8>> }
/// A shape giving byte columns values that are not bytes.
#[derive(Insertable)]
#[insertable(entity = File)]
struct NewFile<'a> { id: i64, body: &'a str, thumbnail: Option<i32> }
/// A shape taking a byte column as text.
#[derive(Insertable)]
#[insertable(entity = File, from)]
struct TakenFile { id: i64, body: String, thumbnail: Option<Vec<u8>> }
fn main() {
    let _ = update::<File>().set(File::BODY, "text");
}
