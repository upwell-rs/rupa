# Observability

rupa can report the work it does on a database: statements, transactions,
connections, pools and migrations. It reports through the `tracing` crate or the
`log` crate, and counts and times through the `metrics` crate. All three are
cargo features of `rupa`, off by default and not part of `full`. Without them
nothing is measured: no clock is read and nothing is allocated.

## Turning it on

Enable the feature that matches the application:

```toml
rupa = { version = "0.1.0-pre.5", features = ["sqlite", "tracing"] }
```

This section is about events. For counts and times, see [Metrics](#metrics).

Choose `tracing` if the application has a `tracing` subscriber, `log` if it
has a logger such as `env_logger`. rupa installs neither: the application sets
up its own subscriber or logger.

Most of them read a filter from the environment variable `RUST_LOG`:

| `RUST_LOG` | what it shows |
|---|---|
| `rupa=warn` | only what went wrong or was slow |
| `rupa=debug` | everything |
| `rupa=warn,rupa::migration=debug` | warnings, and every migration |
| `rupa::statement=debug,rupa::transaction=debug` | statements and transactions |

## What is reported

Each piece of work is one event, written when the work ends:

| target | what it is about |
|---|---|
| `rupa::statement` | a statement |
| `rupa::fetch` | a stream that failed after its first rows |
| `rupa::transaction` | a transaction or savepoint |
| `rupa::connection` | opening a connection |
| `rupa::pool` | waiting for a connection of a pool, only if none was free in time |
| `rupa::migration` | a migration command, a migration, or a schema change |

Messages look like this:

```text
select on sqlite took 412µs: SELECT "id", "name" FROM "users" WHERE "id" = ?1
slow raw on postgresql took 1.2s
transaction on sqlite committed after 3.1ms
connecting to mysql failed after 2.1ms (Connection(Refused))
waiting for a connection to postgresql failed after 5s (Timeout(Pool))
create_table on postgresql took 5.2ms
apply of migration 0007 of app on postgresql took 18.4ms
migration run apply of app on postgresql took 31.9ms
```

### Warnings

Events are `DEBUG`, except for these, which are `WARN`:

- a statement that failed or was slow
- a stream that failed after its first rows
- a transaction or savepoint that failed to begin, commit or roll back
- a connection that could not be opened, or whose opening was cancelled
- a pool that had no connection to hand out within its `acquire_timeout`
- a migration command or migration that failed or was cancelled
- a schema change that failed

A cancelled statement is a warning only if it was also slow. A transaction
that is dropped and rolled back ends as `dropped`, which is not a warning.

Work is cancelled when its future is dropped before it is done, or when it
panics. An async pool drops a connection attempt when its `acquire_timeout`
passes, so that attempt is reported as cancelled, and the wait as timed out.

### Connections

rupa reports the connections it opens: those of its pools, and those from
`connect`, `open` and `open_in_memory`. What rupa sends to set a connection up
is part of opening it. A connection the application opens itself and hands to
rupa is not reported.

### Pools

A statement, stream or transaction on a pool first waits for one of its
connections. If the pool's `acquire_timeout` passes, there is a warning with
the target `rupa::pool`. It says how long the wait was. A wait that ends in any
other way has no event: it got a connection, failed for another reason, or was
cancelled. [Metrics](#metrics) count and time every checkout, however it ends.

### Migrations

A migration command reports up to three kinds of events:

- one for the command, such as applying or reverting
- one for each migration it applies or undoes
- one for each schema change in a migration

SQL scripts and queries in a migration are reported as statements, but
without their text. A script is one statement, however many it holds. They
never count as slow, since the threshold is meant for the application's own
statements.

`read_schema` is a command too. Its queries are fixed SQL of rupa, so they are
reported like any other statement.

### Spans

With `tracing` there is also a `DEBUG` span around each piece of work, with
the same target as its event:

| span | around |
|---|---|
| `statement` | a statement |
| `transaction` | a transaction or savepoint |
| `connect` | opening a connection |
| `migration_run` | a migration command |
| `migration` | a migration |
| `schema_change` | a schema change |

Spans are nested as the work is: a statement is inside the span of its
transaction, and a schema change inside its migration, which is inside its
command. A failed stream and a wait for a pool have no span of their own. Spans
are created only once a `tracing` subscriber has been set. `log` has no spans.

## Fields

All events have these fields:

| field | meaning |
|---|---|
| `db.system.name` | the database: `sqlite`, `postgresql`, `mysql` or `memory` |
| `outcome` | how the work ended: `succeeded`, `failed` or `cancelled`; transactions have their own |
| `error.type` | the `ErrorKind` of a failure, only if the work failed |
| `elapsed_seconds` | how long the work took; not on `rupa::fetch` |

`rupa::statement` and `rupa::fetch` add:

| field | meaning |
|---|---|
| `db.operation.name` | what the statement does, see below |
| `db.query.text` | the SQL, only if it was fixed when the program was built |
| `slow` | whether the statement was slow; not on `rupa::fetch` |

The operations are:

| operation | statement |
|---|---|
| `select` | reads rows |
| `exists` | asks whether there are rows |
| `count` | counts rows |
| `insert`, `update`, `delete` | writes rows |
| `raw` | SQL written by hand, scripts included |
| `lock` | takes or releases an advisory lock |
| `security` | applies a security context |

`rupa::transaction` adds:

| field | meaning |
|---|---|
| `depth` | `0` for a transaction, `n` for the `n`th nested savepoint |
| `outcome` | `committed`, `rolled_back`, `dropped` or `failed` |
| `failed_step` | what failed: `begin`, `commit` or `rollback`; only if the outcome is `failed` |

`rupa::migration` adds, for a migration command:

| field | meaning |
|---|---|
| `command` | `apply`, `revert`, `recover`, `adopt`, `inspect` or `read_schema` |
| `stream` | the stream of the migrations; not for `inspect` and `read_schema` |

`inspect` reads which migrations are applied, for a status or a plan. For a
migration:

| field | meaning |
|---|---|
| `stream` | the stream it belongs to |
| `version` | its version, such as `0007` |
| `direction` | `apply` or `undo` |

And for a schema change:

| field | meaning |
|---|---|
| `kind` | what it does, such as `create_table`, `add_column` or `drop_index` |

Spans hold the same fields except `elapsed_seconds` and `slow`. With `log`,
the fields follow the message as `name=value`.

## Slow statements

`slow_statement` in `PoolConfig` is the threshold. A statement that runs that
long or longer is reported at `WARN` with `slow` set to true. It is off by
default:

```toml
[database.pool]
slow_statement = "500ms"
```

A connection opened without a pool takes the threshold from
`with_slow_statement`. The setting has no effect unless `tracing` or `log` is
on. The time of a streamed query runs up to its first row or batch; reading
later rows is not timed.

## Metrics

The `metrics` feature counts and times the same work, and every pool checkout:

```toml
rupa = { version = "0.1.0-pre.5", features = ["sqlite", "metrics"] }
```

rupa installs no recorder. The application installs one for the `metrics`
crate, such as an exporter like `metrics-exporter-prometheus`. Without a
recorder nothing is recorded.

With `tracing` or `log` also on, metrics count beside them. A migration's
statements are counted as statements too.

### The metrics

| metric | type | labels | what it means |
|---|---|---|---|
| `rupa_statement_duration_seconds` | histogram | `dialect`, `operation`, `outcome` | how long statements took; for a stream, up to its first row or batch |
| `rupa_fetch_failures_total` | counter | `dialect`, `operation` | streams that failed after their first rows |
| `rupa_transactions_total` | counter | `dialect`, `kind`, `outcome`, `failed_step` | transactions and savepoints that ended |
| `rupa_transaction_duration_seconds` | histogram | `dialect`, `kind`, `outcome` | how long they were open, from sending `BEGIN` |
| `rupa_connection_open_duration_seconds` | histogram | `dialect`, `outcome` | how long opening connections took |
| `rupa_pool_acquire_duration_seconds` | histogram | `dialect`, `outcome` | how long pool checkouts took |
| `rupa_pool_timeouts_total` | counter | `dialect` | checkouts that found no connection within `acquire_timeout` |
| `rupa_migration_run_duration_seconds` | histogram | `dialect`, `command`, `outcome` | how long migration commands took |
| `rupa_migration_duration_seconds` | histogram | `dialect`, `direction`, `outcome` | how long single migrations took |
| `rupa_schema_change_duration_seconds` | histogram | `dialect`, `kind`, `outcome` | how long schema changes took |

Durations are in seconds. A histogram also counts how often something
happened.

### The labels

| label | values |
|---|---|
| `dialect` | `postgresql`, `mysql`, `sqlite` or `memory` |
| `operation` | `select`, `exists`, `count`, `insert`, `update`, `delete`, `raw`, `lock` or `security` |
| `outcome`, of transactions | `committed`, `rolled_back`, `dropped` or `failed` |
| `outcome`, of all else | `succeeded`, `failed` or `cancelled` |
| `failed_step` | `begin`, `commit` or `rollback` if the outcome is `failed`, else `none` |
| `kind`, of transactions | `transaction` or `savepoint` |
| `kind`, of schema changes | `create_table`, `drop_table`, `rename_table`, `add_column`, `drop_column`, `rename_column`, `create_index`, `drop_index`, `add_constraint`, `drop_constraint`, `comment_table`, `comment_column`, `create_type`, `alter_type`, `rename_type` or `drop_type` |
| `command` | `apply`, `revert`, `recover`, `adopt`, `inspect` or `read_schema` |
| `direction` | `apply` or `undo` |

The labels rupa sets never hold text made at run time. So none of them has SQL
text, a migration's stream or version, or an error kind. There is no label for
slow statements.

Some recorders also add the fields of `tracing` spans as labels, such as the one
of the `metrics-tracing-context` crate. With `tracing` on, rupa counts work that
is part of other rupa work while the spans around it are still entered. Such a
recorder then adds their fields too, such as `stream`, `version` and `depth`.
Set its label filter to leave them out: a migration's `version` would make one
series for each migration.

rupa registers no descriptions or units. Set them in the application if the
recorder should show them.

### Checkouts

The time of a checkout is not only waiting. It includes opening or cleaning a
connection, if the checkout does that.

The async pools check one connection out when they open, so it is counted too.
A checkout made directly on the underlying `r2d2` or `deadpool` pool is not
seen.

The sync pools report every failed checkout as a timeout. So a server that
can't be reached counts in `rupa_pool_timeouts_total`.

## `tracing` and `log` together

Nothing is written twice. rupa emits the `tracing` event only. While no
`tracing` subscriber has been set, `tracing` itself passes the event on to
`log`, so a logger still gets it, with the same text. Once any subscriber has
been set, even one for a single scope, records stop and do not come back. The
exception is when any crate in the build turns on `tracing`'s `log-always`
feature: then `tracing` writes to both.

Also, sqlx turns on `tracing`'s `log` feature. So with a sqlx driver and only
rupa's `tracing` feature, a logger gets the records too while no subscriber is
set.

## What is never reported

These may hold data or secrets, so no event, span or record has them:

- Bound values.
- SQL text made at run time, such as what `sql_unchecked` and `ident` add to a
  raw query. Such a statement is reported without its text.
- SQL text of a migration or a script.
- The names of the tables, columns and other things a schema change is about.
- Error messages from the database. Only the kind of the error is reported.
- Connection settings, such as the URL, host, user and password.

The stream and version of a migration are reported, so keep secrets out of
them.

rupa's own reports hold no values, but a driver crate such as sqlx may log on
its own, which rupa does not control.

Some work has no event of its own:

- `BEGIN`, `COMMIT`, `ROLLBACK` and the statements for savepoints. The
  transaction or savepoint is reported instead.
- The rollback of an async transaction that was dropped. It is sent later, and
  the transaction is already reported as `dropped`.
- Statements a migration command sends for itself, such as its journal and its
  lock. If one fails, the command is reported as failed.
- Reading the later rows of a stream, unless it fails.
- Closing a server cursor.
- Waiting for a connection of a pool, unless none was free in time.
- A statement that rupa refuses before it is sent, for example because a
  stream is still open on the connection.
- Statements the application sends through the driver's own connection.
- Statements on the `memory` driver, which sends no SQL. Its transactions are
  reported.

## Endings to know

A snapshot read's transaction ends as `dropped` with sync drivers and as
`committed` with async ones.

The release of an advisory lock is reported as `lock`. If an async guard is
dropped, its release is sent, and reported, before the connection is used
again.

## Stability

Targets, span names, field names, texts, metric names and labels may change
until 1.0. Do not parse the messages.
