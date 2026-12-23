//! Trim note titles in Rust.
//! rupa: { schema: none }

use rupa::migrate::Error;
use rupa::migrate::sync::{Context, Migration, Session};
use rupa::{Execute as _, raw};

/// Trims every note title.
#[derive(Debug)]
pub struct TrimTitles;

impl<S: Session> Migration<S> for TrimTitles {
    type Error = Error<S::Error>;

    fn up(&self, context: &mut Context<'_, S>) -> Result<(), Self::Error> {
        raw()
            .sql("UPDATE notes SET title = trim(title)")
            .affected()
            .execute(context)?;

        Ok(())
    }
}
