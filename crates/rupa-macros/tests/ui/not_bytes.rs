use rupa::prelude::*;
#[derive(Entity)]
#[entity(table = "files", update_columns)]
struct File { #[id] id: i64, body: Vec<u8>, thumbnail: Option<Vec<u8>> }
#[derive(Insertable)]
#[insertable(entity = File)]
struct NewFile<'a> { id: i64, body: &'a str, thumbnail: Option<i32> }
#[derive(Insertable)]
#[insertable(entity = File, from)]
struct TakenFile { id: i64, body: String, thumbnail: Option<Vec<u8>> }
fn main() {
    let _ = update::<File>().set(File::BODY, "text");
}
