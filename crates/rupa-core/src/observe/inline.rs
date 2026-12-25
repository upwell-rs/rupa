//! [`inline_when_silent`]: `#[inline]` on a function only in a build where
//! nothing listens to observations.

/// Puts `#[inline]`, or `#[inline(always)]` after `always:`, on the function
/// it is given when no feature listens. With one, the function is left to the
/// compiler: an attribute there would change the code generated for it.
macro_rules! inline_when_silent {
    (always: $($function:tt)*) => {
        #[cfg_attr(
            not(any(feature = "tracing", feature = "log", feature = "metrics")),
            inline(always)
        )]
        $($function)*
    };
    ($($function:tt)*) => {
        #[cfg_attr(
            not(any(feature = "tracing", feature = "log", feature = "metrics")),
            inline
        )]
        $($function)*
    };
}

pub(super) use inline_when_silent;
