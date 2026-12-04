use std::io;

use super::*;

/// An error holding shared sources, as rupa's errors do.
#[derive(Debug, Clone, thiserror::Error)]
enum Holder {
    #[error("typed: {0}")]
    Typed(#[source] Shared<io::Error>),
    #[error("erased")]
    Erased(#[source] Option<Shared<dyn StdError + Send + Sync>>),
}

#[test]
fn a_source_field_yields_the_shared_error_itself() {
    let typed = Holder::Typed(Shared::new(io::Error::from(io::ErrorKind::OutOfMemory)));
    let erased = Holder::Erased(Some(Shared::erase(io::Error::from(
        io::ErrorKind::TimedOut,
    ))));

    let kind = |holder: &Holder| {
        holder
            .source()
            .and_then(|source| source.downcast_ref::<io::Error>())
            .map(io::Error::kind)
    };

    assert_eq!(kind(&typed), Some(io::ErrorKind::OutOfMemory));
    assert_eq!(kind(&erased.clone()), Some(io::ErrorKind::TimedOut));
    assert!(Holder::Erased(None).source().is_none());
    assert_eq!(typed.to_string(), "typed: out of memory");
}

#[test]
fn clones_share_one_error() {
    let shared = Shared::new(io::Error::other("refused"));

    let clone = shared.clone();

    assert!(Arc::ptr_eq(shared.as_arc(), clone.as_arc()));
    assert_eq!(clone.kind(), io::ErrorKind::Other);
}
