//! Paths used by `rupa-macros` output. Not public API.

pub use rupa_core::__macro_support::*;

/// Runs `future` to completion from a sync repository method of an async
/// repository. It shadows `rupa-core`'s version, which always parks the
/// thread.
#[cfg(feature = "async")]
pub fn block_in_place<F: Future>(future: F) -> F::Output {
    #[cfg(feature = "tokio")]
    if let Ok(handle) = tokio::runtime::Handle::try_current()
        && handle.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread
    {
        return tokio::task::block_in_place(|| handle.block_on(future));
    }

    pollster::block_on(future)
}
