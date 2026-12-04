use super::*;
use std::path::PathBuf;

#[test]
fn urls() {
    assert_eq!(
        SqliteTarget::parse("sqlite::memory:"),
        Ok(SqliteTarget::Memory)
    );
    assert_eq!(
        SqliteTarget::parse("sqlite://:memory:"),
        Ok(SqliteTarget::Memory)
    );
    let file = |p: &str, mode| SqliteTarget::File {
        path: PathBuf::from(p),
        mode,
    };
    assert_eq!(
        SqliteTarget::parse("sqlite://data/app.db"),
        Ok(file("data/app.db", OpenMode::ReadWriteCreate))
    );
    assert_eq!(
        SqliteTarget::parse("SQLITE:app.db?mode=ro"),
        Ok(file("app.db", OpenMode::ReadOnly))
    );
    assert_eq!(
        SqliteTarget::parse("sqlite:///var/app.db?mode=rw"),
        Ok(file("/var/app.db", OpenMode::ReadWrite))
    );
    assert_eq!(
        SqliteTarget::parse("sqlite://"),
        Err(SqliteUrlError::MissingPath)
    );
    assert_eq!(
        SqliteTarget::parse("sqlite://x.db?cache=shared"),
        Err(SqliteUrlError::UnsupportedParameter {
            parameter: "cache=shared".into()
        })
    );
    assert_eq!(
        SqliteTarget::parse("postgres://app:hunter2@db/app"),
        Err(SqliteUrlError::NotSqlite {
            url: "postgres://app:***@db/app".into()
        }),
        "the URL is kept without its password"
    );
}
