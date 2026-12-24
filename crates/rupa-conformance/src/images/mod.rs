//! The database server images that container-backed tests and benchmarks
//! start. Every harness takes its tag from here, so one place decides which
//! server versions rupa is tested on.
//!
//! `RUPA_TEST_POSTGRES` and `RUPA_TEST_MYSQL` override the tag of the
//! official `postgres` and `mysql` images for one run, e.g.
//! `RUPA_TEST_POSTGRES=15-alpine cargo nextest run`. Unset or empty, each
//! falls back to its pinned default: the newest stable major. CI also runs
//! the oldest supported one ([`POSTGRES_OLDEST`], [`MYSQL_OLDEST`]).
//!
//! A case that needs a newer server than the one under test skips with a
//! recorded reason through [`requires`], never silently.

/// The PostgreSQL tag when `RUPA_TEST_POSTGRES` is unset: the newest stable
/// major.
pub const POSTGRES: &str = "19-alpine";

/// The oldest PostgreSQL major still in upstream support, which CI runs
/// beside [`POSTGRES`]. Moves up when upstream ends a major's support.
pub const POSTGRES_OLDEST: &str = "15-alpine";

/// The MySQL tag when `RUPA_TEST_MYSQL` is unset: the 8.4 long-term release.
pub const MYSQL: &str = "8.4";

/// The oldest MySQL release CI runs beside [`MYSQL`].
pub const MYSQL_OLDEST: &str = "8.0";

/// Where the `mysql` image keeps its data. Test containers mount a tmpfs
/// here: test data need not survive the container, and memory-backed
/// storage makes every flush cheap.
pub const MYSQL_DATA_DIR: &str = "/var/lib/mysql";

/// The server arguments of every MySQL test container, which replace the
/// image's default command: no binary log, which test data does not need.
/// Together with the tmpfs at [`MYSQL_DATA_DIR`] this cut the conformance
/// suite from minutes to seconds; flush and doublewrite settings added
/// nothing measurable on top. They leave limits alone (connections,
/// isolation level), which tests may rely on. Benchmarks do not use them:
/// they measure MySQL as it comes.
pub const MYSQL_ARGS: [&str; 1] = ["--skip-log-bin"];

/// The `postgres` image tag this run tests: `RUPA_TEST_POSTGRES`, or
/// [`POSTGRES`].
pub fn postgres() -> String {
    tag("RUPA_TEST_POSTGRES", POSTGRES)
}

/// The `mysql` image tag this run tests: `RUPA_TEST_MYSQL`, or [`MYSQL`].
pub fn mysql() -> String {
    tag("RUPA_TEST_MYSQL", MYSQL)
}

/// The tag `variable` names, or `default` when it is unset or blank.
fn tag(variable: &str, default: &str) -> String {
    match std::env::var(variable) {
        Ok(tag) if !tag.trim().is_empty() => tag,
        _ => default.to_owned(),
    }
}

/// Whether a server at `version` (major, minor) runs `case`, which needs
/// `minimum` or newer because of `reason`. A server too old for it prints
/// the skip and its reason, so the test output records every case that did
/// not run.
pub fn requires(case: &str, version: (u32, u32), minimum: (u32, u32), reason: &str) -> bool {
    let runs = version >= minimum;

    if !runs {
        eprintln!(
            "skipped {case}: needs {}.{} or newer, the server is {}.{}: {reason}",
            minimum.0, minimum.1, version.0, version.1
        );
    }

    runs
}

/// Whether a server at `version` runs `case`, which needs a server older
/// than `limit` because of `reason`: a feature newer servers removed. A
/// newer server prints the skip and its reason.
pub fn requires_before(case: &str, version: (u32, u32), limit: (u32, u32), reason: &str) -> bool {
    let runs = version < limit;

    if !runs {
        eprintln!(
            "skipped {case}: needs a server older than {}.{}, the server is {}.{}: {reason}",
            limit.0, limit.1, version.0, version.1
        );
    }

    runs
}

/// The (major, minor) of a server version string such as `15.20`,
/// `8.0.46` or `19.0 (Debian 19.0-1)`; a missing minor reads as zero.
pub fn version(text: &str) -> Option<(u32, u32)> {
    let digits = text
        .split(|c: char| !c.is_ascii_digit() && c != '.')
        .find(|part| part.starts_with(|c: char| c.is_ascii_digit()))?;
    let mut parts = digits.split('.').map(str::parse::<u32>);
    let major = parts.next()?.ok()?;
    let minor = parts.next().and_then(Result::ok).unwrap_or(0);

    Some((major, minor))
}

#[cfg(test)]
mod tests;
