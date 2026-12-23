//! Writing generated source into `OUT_DIR`, where the runtime crate's
//! `include_*!` macro reads it.

use std::path::Path;

use crate::Error;

/// What a message is to Cargo.
#[derive(Debug, Clone, Copy)]
enum Directive {
    /// It fails the build.
    Error,
    /// It is only shown.
    #[cfg(feature = "schema")]
    Warning,
}

impl Directive {
    /// The key of the directive: `cargo::<key>=<message>`.
    const fn key(self) -> &'static str {
        match self {
            Self::Error => "error",
            #[cfg(feature = "schema")]
            Self::Warning => "warning",
        }
    }
}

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
        print(Directive::Error, &error.to_string());
    }

    result
}

/// Reports `message` as a warning of the build.
#[cfg(feature = "schema")]
pub(crate) fn warn(message: &str) {
    print(Directive::Warning, message);
}

fn print(directive: Directive, message: &str) {
    for line in directives(directive, message) {
        println!("{line}");
    }
}

/// The lines of `text`, which `\r\n`, `\n` or `\r` end.
pub(crate) fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.split("\r\n").flat_map(|line| line.split(['\n', '\r']))
}

/// `message` as directives of the kind `directive`, one per line. Cargo reads build
/// script output line by line, so a line break in a message, which can hold
/// database text, would otherwise start a directive of its own.
fn directives(directive: Directive, message: &str) -> impl Iterator<Item = String> {
    let key = directive.key();

    lines(message).map(move |line| format!("cargo::{key}={line}"))
}

#[cfg(test)]
mod tests;
