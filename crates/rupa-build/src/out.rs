//! Writing generated source into `OUT_DIR`, where the runtime crate's
//! `include_*!` macro reads it.

use std::path::Path;

use crate::Error;

/// Refuses a stream name that can't be a generated file's name.
pub(crate) fn check_stream(stream: &str) -> Result<(), Error> {
    let valid = !stream.is_empty()
        && stream
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');

    if valid {
        Ok(())
    } else {
        Err(Error::Stream(stream.to_owned()))
    }
}

/// Writes `source` to `OUT_DIR/<dir>/<stream>.rs`.
pub(crate) fn write(dir: &str, stream: &str, source: &str) -> Result<(), Error> {
    let out = std::env::var_os("OUT_DIR").ok_or(Error::Env("OUT_DIR"))?;
    let target = Path::new(&out).join(dir);
    let file = target.join(format!("{stream}.rs"));

    std::fs::create_dir_all(&target).map_err(|source| Error::Io {
        path: target,
        source,
    })?;

    std::fs::write(&file, source).map_err(|source| Error::Io { path: file, source })
}

/// Runs `generate`, also reporting a failure as `cargo::error`, so Cargo
/// shows the readable message even when the build script returns the error
/// from `main`.
pub(crate) fn report(generate: impl FnOnce() -> Result<(), Error>) -> Result<(), Error> {
    let result = generate();

    if let Err(error) = &result {
        for directive in directives(&error.to_string()) {
            println!("{directive}");
        }
    }

    result
}

/// `message` as `cargo::error` directives, one per line. Cargo reads build
/// script output line by line, so a line break in a message, which can hold
/// database text, would otherwise start a directive of its own.
fn directives(message: &str) -> impl Iterator<Item = String> {
    message
        .split("\r\n")
        .flat_map(|line| line.split(['\n', '\r']))
        .map(|line| format!("cargo::error={line}"))
}

#[cfg(test)]
mod tests;
