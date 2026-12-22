//! The step against a scripted server, for what a real one doesn't do on
//! demand.

use rupa_core::{SqlType, Value};

use crate::protocol::SqlState;
use crate::protocol::engines::mysql::sync::relabel;
use crate::protocol::engines::mysql::{Owner, State, enums};
use crate::protocol::sync::Io;
use crate::{EnumChange, EnumColumn, EnumColumnError, EnumColumnKind, Error, StateError};

/// The table the server reports, whose column `state` lists `new`.
const CREATE: &str = "CREATE TABLE `jobs` (\n  `state` enum('new') NOT NULL\n)";

/// A server that fails the statement `refused`.
struct Server {
    state: State,
    /// The second column of `SHOW CREATE TABLE`.
    create: Value,
    refused: Option<&'static str>,
    sent: Vec<String>,
}

/// What the server answers a refused statement with.
#[derive(Debug, thiserror::Error)]
enum Refused {
    #[error("refused")]
    Statement,
    #[error(transparent)]
    State(#[from] StateError),
}

impl SqlState for Refused {
    fn sqlstate(&self) -> Option<String> {
        None
    }
}

impl Server {
    fn new(create: Value, refused: Option<&'static str>) -> Self {
        let state = State {
            owner: Some(Owner {
                lock: "lock".to_owned(),
                sql_mode: String::new(),
            }),
            attempt: Some(1),
            body: true,
            ..State::default()
        };

        Self {
            state,
            create,
            refused,
            sent: Vec::new(),
        }
    }

    fn take(&mut self, sql: &str) -> Result<(), Refused> {
        self.sent.push(sql.to_owned());

        match self.refused {
            Some(refused) if refused == sql => Err(Refused::Statement),
            _ => Ok(()),
        }
    }
}

impl Io for Server {
    type Error = Refused;
    type State = State;

    fn state(&mut self) -> &mut State {
        &mut self.state
    }

    fn query(
        &mut self,
        sql: &str,
        _params: &[Value],
        _columns: &[SqlType],
    ) -> Result<Vec<Vec<Value>>, Refused> {
        let text = |text: &str| Value::Text(text.to_owned());

        Ok(match sql {
            enums::COLUMNS => vec![vec![text("state"), text("enum('new')"), text("")]],
            enums::KEYS => Vec::new(),
            enums::SETTINGS => vec![vec![text("ANSI"), Value::I64(1)]],
            _ => vec![vec![text("jobs"), self.create.clone()]],
        })
    }

    fn execute(&mut self, sql: &str, _params: &[Value]) -> Result<u64, Refused> {
        self.take(sql).map(|()| 0)
    }

    fn batch(&mut self, sql: &str) -> Result<(), Refused> {
        self.take(sql)
    }

    fn clean(&mut self) -> Result<(), Refused> {
        Ok(())
    }
}

/// `jobs.state` with the new label `late`.
fn late() -> EnumChange {
    EnumChange {
        columns: vec![EnumColumn {
            schema: None,
            table: "jobs".to_owned(),
            column: "state".to_owned(),
            kind: EnumColumnKind::Enum,
            before: vec!["new".to_owned()],
            after: ["new", "late"].map(str::to_owned).to_vec(),
        }],
        rename: None,
    }
}

#[test]
fn a_session_whose_settings_cant_be_restored_runs_nothing_more() {
    for (refused, poisoned) in [
        (None, false),
        (Some(enums::RESTATING), false),
        (Some(enums::RESTORE), true),
    ] {
        let mut server = Server::new(Value::Text(CREATE.to_owned()), refused);
        let ran = relabel(&mut server, &late());

        assert_eq!(ran.is_err(), refused.is_some(), "{refused:?}");
        assert_eq!(
            server.sent.last().map(String::as_str),
            Some(enums::RESTORE),
            "the settings are restored whatever failed"
        );
        assert_eq!(server.state.poisoned, poisoned, "{refused:?}");

        if poisoned {
            let again = relabel(&mut server, &late());

            assert!(
                matches!(
                    again,
                    Err(Error::Database(Refused::State(StateError::Poisoned)))
                ),
                "{again:?}"
            );
        }
    }
}

#[test]
fn a_definition_that_isnt_text_is_refused_as_that_before_anything_changes() {
    let mut server = Server::new(Value::Null(SqlType::Text), None);
    let refused = relabel(&mut server, &late()).expect_err("nothing to restate");

    assert!(
        matches!(
            &refused,
            Error::Validation(crate::ValidationError::EnumColumn(error))
                if matches!(**error, EnumColumnError::Definition { .. })
        ),
        "{refused:?}"
    );
    assert!(server.sent.is_empty(), "{:?}", server.sent);
}
