use rupa::prelude::*;
#[allow(unused_imports)]
use rupa::DatabaseError;

pub struct Fake;

#[repository]
impl Fake {
    async fn a(&self) -> Result<(), DatabaseError> {
        Ok(())
    }
}
fn main() {}
