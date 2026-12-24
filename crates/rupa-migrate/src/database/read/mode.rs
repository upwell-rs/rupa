//! Reading the catalog in each mode, emitted from a single body.

/// Emits `read_schema` for one mode. Expands inside the mode module, whose
/// `Session` it uses; `.await` follows each query in async mode only.
macro_rules! read {
    (sync) => {
        $crate::database::read::read!(@emit [] []);
    };
    (async) => {
        $crate::database::read::read!(@emit [async] [.await]);
    };
    (@emit [$($async:tt)*] [$($await:tt)*]) => {
        /// Reads the tables and types of the database `session` is connected
        /// to and the names of what else it holds, whatever created them.
        ///
        /// rupa's own `_rupa_` tables, system tables and what a PostgreSQL
        /// extension owns are left out. PostgreSQL's other schemas are read
        /// too; on MySQL only the selected database and on SQLite only `main`.
        ///
        /// Nothing is locked: change the schema from no other connection
        /// meanwhile. The session must not be inside a migration run.
        pub $($async)* fn read_schema<S: Session>(
            session: &mut S,
        ) -> Result<crate::DatabaseSchema, crate::ReadError<S::Error>> {
            let dialect = rupa_core::dialect::Dialect::id(session.dialect());
            let work = crate::runner::run(
                dialect,
                None,
                rupa_core::observe::MigrationCommand::ReadSchema,
            );

            $crate::runner::observed!([$($await)*] work, read_catalog(session, dialect))
        }

        $($async)* fn read_catalog<S: Session>(
            session: &S,
            dialect: rupa_core::dialect::DialectId,
        ) -> Result<crate::DatabaseSchema, crate::ReadError<S::Error>> {
            let queries = crate::database::read::queries(dialect)?;
            let rows = crate::database::read::Rows {
                namespace: catalog_rows(session, queries.namespace) $($await)*?,
                types: match queries.types {
                    Some(types) => catalog_rows(session, types) $($await)*?,
                    None => Vec::new(),
                },
                labels: match queries.labels {
                    Some(labels) => catalog_rows(session, labels) $($await)*?,
                    None => Vec::new(),
                },
                tables: catalog_rows(session, queries.tables) $($await)*?,
                columns: catalog_rows(session, queries.columns) $($await)*?,
                keys: catalog_rows(session, queries.keys) $($await)*?,
                indexes: catalog_rows(session, queries.indexes) $($await)*?,
                objects: catalog_rows(session, queries.objects) $($await)*?,
            };

            crate::database::read::assemble(queries.engine, rows)
        }

        /// The rows of one catalog query, written as `fragments`.
        $($async)* fn catalog_rows<S: Session, R: rupa_core::FromRow + Send>(
            session: &S,
            fragments: &[&'static str],
        ) -> Result<Vec<R>, crate::ReadError<S::Error>> {
            let query = crate::database::read::statement(fragments);

            session
                .run(query.rows::<Vec<R>>())
                $($await)*
                .map_err(crate::ReadError::Database)
        }
    };
}

pub(crate) use read;
