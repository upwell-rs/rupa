# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0](https://github.com/upwell-rs/rupa/compare/v0.1.0-pre.4...v0.1.0) - 2026-12-24

Includes the changes of 0.1.0-pre.1, 0.1.0-pre.2, 0.1.0-pre.3, 0.1.0-pre.4.

### Added

- *(build,macros,migrate)* [**breaking**] write migrations as steps with schema_change! ([#355](https://github.com/upwell-rs/rupa/pull/355))
- *(build,migrate)* generate types from the migrations, without a database ([#353](https://github.com/upwell-rs/rupa/pull/353))
- *(build)* generate entities from a database schema ([#300](https://github.com/upwell-rs/rupa/pull/300))
- *(core,macros,sql,drivers)* add array and set columns ([#299](https://github.com/upwell-rs/rupa/pull/299))
- *(core,macros,sql,drivers)* add PostgreSQL composite columns ([#298](https://github.com/upwell-rs/rupa/pull/298))
- *(core,sql,migrate,drivers,macros)* [**breaking**] store enums without data as labelled columns ([#297](https://github.com/upwell-rs/rupa/pull/297))
- *(core,macros)* [**breaking**] write JSON columns explicitly ([#296](https://github.com/upwell-rs/rupa/pull/296))
- *(macros)* [**breaking**] an entity's own write shapes come from its insert and update flags ([#259](https://github.com/upwell-rs/rupa/pull/259)) ([#272](https://github.com/upwell-rs/rupa/pull/272))
- *(core)* [**breaking**] load a model's related rows after its rows, a level at a time ([#214](https://github.com/upwell-rs/rupa/pull/214)) ([#249](https://github.com/upwell-rs/rupa/pull/249))
- *(query)* [**breaking**] uncorrelated IN, EXISTS and scalar subqueries ([#23](https://github.com/upwell-rs/rupa/pull/23)) ([#230](https://github.com/upwell-rs/rupa/pull/230))
- *(macros)* [**breaking**] fold #[derive(Joined)] and #[derive(Aggregate)] into Model ([#214](https://github.com/upwell-rs/rupa/pull/214)) ([#238](https://github.com/upwell-rs/rupa/pull/238))
- *(macros)* aggregate fields in #[derive(Model)], grouped by what the model reads ([#214](https://github.com/upwell-rs/rupa/pull/214)) ([#231](https://github.com/upwell-rs/rupa/pull/231))
- *(macros)* #[derive(Model)] read models with columns and to-one joins ([#214](https://github.com/upwell-rs/rupa/pull/214)) ([#227](https://github.com/upwell-rs/rupa/pull/227))
- *(core)* [**breaking**] select takes a Model; read-model parts, plans and handles ([#214](https://github.com/upwell-rs/rupa/pull/214)) ([#226](https://github.com/upwell-rs/rupa/pull/226))
- *(query)* [**breaking**] Paged pages with a window total ([#25](https://github.com/upwell-rs/rupa/pull/25)) ([#199](https://github.com/upwell-rs/rupa/pull/199))
- *(macros)* [**breaking**] derive Aggregate structs, grouped #[query] and count ([#22](https://github.com/upwell-rs/rupa/pull/22)) ([#198](https://github.com/upwell-rs/rupa/pull/198))
- *(core)* [**breaking**] typed aggregates, group_by, having and count ([#22](https://github.com/upwell-rs/rupa/pull/22)) ([#197](https://github.com/upwell-rs/rupa/pull/197))
- *(core)* [**breaking**] aggregate, GROUP BY and HAVING in the IR ([#22](https://github.com/upwell-rs/rupa/pull/22)) ([#196](https://github.com/upwell-rs/rupa/pull/196))
- *(query)* [**breaking**] keyset cursor pages ([#25](https://github.com/upwell-rs/rupa/pull/25)) ([#195](https://github.com/upwell-rs/rupa/pull/195))
- *(query)* [**breaking**] optional filters and offset pages ([#25](https://github.com/upwell-rs/rupa/pull/25)) ([#194](https://github.com/upwell-rs/rupa/pull/194))
- *(core)* [**breaking**] type the table an expression reads ([#94](https://github.com/upwell-rs/rupa/pull/94)) ([#188](https://github.com/upwell-rs/rupa/pull/188))
- *(core)* [**breaking**] erased streaming through DynPortal and repository stream types ([#67](https://github.com/upwell-rs/rupa/pull/67)) ([#189](https://github.com/upwell-rs/rupa/pull/189))
- *(sql,migrate)* [**breaking**] change the enums of plans on MySQL and SQLite ([#304](https://github.com/upwell-rs/rupa/pull/304))
- *(core,sql,migrate)* [**breaking**] add steps that create and change types ([#302](https://github.com/upwell-rs/rupa/pull/302))
- *(build)* generate enums and composites from a database schema ([#301](https://github.com/upwell-rs/rupa/pull/301))
- *(core)* [**breaking**] make Vec<u8> and Bytes one column type ([#294](https://github.com/upwell-rs/rupa/pull/294))
- *(core,sql,drivers)* [**breaking**] raw SQL takes names and text chosen at run time ([#291](https://github.com/upwell-rs/rupa/pull/291))
- *(schema)* [**breaking**] add table and column comments to schema plans ([#290](https://github.com/upwell-rs/rupa/pull/290))
- *(core,migrate)* [**breaking**] seal Execute, publish complete_now, build ApplyOptions ([#243](https://github.com/upwell-rs/rupa/pull/243)) ([#288](https://github.com/upwell-rs/rupa/pull/288))
- *(core)* [**breaking**] type DslError and drop its string variant ([#267](https://github.com/upwell-rs/rupa/pull/267)) ([#287](https://github.com/upwell-rs/rupa/pull/287))
- *(macros)* write shapes and filters take type parameters ([#259](https://github.com/upwell-rs/rupa/pull/259)) ([#279](https://github.com/upwell-rs/rupa/pull/279))
- *(macros)* write shapes convert from their entity with `from` ([#259](https://github.com/upwell-rs/rupa/pull/259)) ([#276](https://github.com/upwell-rs/rupa/pull/276))
- *(macros)* write shapes and filters borrow their fields ([#259](https://github.com/upwell-rs/rupa/pull/259)) ([#274](https://github.com/upwell-rs/rupa/pull/274))
- *(core)* [**breaking**] write shapes lend their values and keys borrowed ([#259](https://github.com/upwell-rs/rupa/pull/259)) ([#273](https://github.com/upwell-rs/rupa/pull/273))
- *(drivers)* every driver streams models with #[loaded] fields ([#214](https://github.com/upwell-rs/rupa/pull/214)) ([#262](https://github.com/upwell-rs/rupa/pull/262))
- *(core)* [**breaking**] stream models with #[loaded] fields, each batch loaded before it is yielded ([#214](https://github.com/upwell-rs/rupa/pull/214)) ([#261](https://github.com/upwell-rs/rupa/pull/261))
- *(core)* [**breaking**] cursors run statements beside their rows and own a snapshot ([#214](https://github.com/upwell-rs/rupa/pull/214)) ([#260](https://github.com/upwell-rs/rupa/pull/260))
- *(core)* [**breaking**] statements built once, bound per call with borrowed values ([#36](https://github.com/upwell-rs/rupa/pull/36)) ([#254](https://github.com/upwell-rs/rupa/pull/254))
- *(core)* [**breaking**] DSL lowerings see slots and constants, never bound values ([#36](https://github.com/upwell-rs/rupa/pull/36)) ([#253](https://github.com/upwell-rs/rupa/pull/253))
- *(core)* #[loaded] fields load in one read-only snapshot, on one connection ([#214](https://github.com/upwell-rs/rupa/pull/214)) ([#251](https://github.com/upwell-rs/rupa/pull/251))
- *(macros)* #[loaded] fields load the rows that refer to a model's rows ([#214](https://github.com/upwell-rs/rupa/pull/214)) ([#250](https://github.com/upwell-rs/rupa/pull/250))
- *(core)* [**breaking**] row-value IN, and pending results that run several statements ([#214](https://github.com/upwell-rs/rupa/pull/214)) ([#248](https://github.com/upwell-rs/rupa/pull/248))
- *(query)* [**breaking**] correlated subqueries ([#23](https://github.com/upwell-rs/rupa/pull/23)) ([#233](https://github.com/upwell-rs/rupa/pull/233))
- *(query)* raise the join limit from 10 to 16 sources ([#210](https://github.com/upwell-rs/rupa/pull/210)) ([#229](https://github.com/upwell-rs/rupa/pull/229))
- *(macros)* #[query] reads the model its return type names; joins on conditions ([#214](https://github.com/upwell-rs/rupa/pull/214)) ([#237](https://github.com/upwell-rs/rupa/pull/237))
- *(macros)* [**breaking**] open repository results when called, and bare awaited streams ([#67](https://github.com/upwell-rs/rupa/pull/67)) ([#218](https://github.com/upwell-rs/rupa/pull/218))
- *(macros)* [**breaking**] check join and group cursor keys at compile time ([#25](https://github.com/upwell-rs/rupa/pull/25)) ([#217](https://github.com/upwell-rs/rupa/pull/217))
- *(core)* cursor keys fixed through functional dependence over joins ([#25](https://github.com/upwell-rs/rupa/pull/25)) ([#215](https://github.com/upwell-rs/rupa/pull/215))
- *(core)* [**breaking**] cursor pages over joins and groups ([#25](https://github.com/upwell-rs/rupa/pull/25)) ([#213](https://github.com/upwell-rs/rupa/pull/213))
- *(core)* [**breaking**] read columns a grouped primary key determines ([#22](https://github.com/upwell-rs/rupa/pull/22)) ([#212](https://github.com/upwell-rs/rupa/pull/212))
- *(core)* [**breaking**] count and page groups, mix handles with aggregates, drop the aggregate flag (#25, #22) ([#211](https://github.com/upwell-rs/rupa/pull/211))
- *(macros)* open repository streams by awaiting them ([#67](https://github.com/upwell-rs/rupa/pull/67)) ([#209](https://github.com/upwell-rs/rupa/pull/209))
- *(core)* single connections stream behind dyn ([#67](https://github.com/upwell-rs/rupa/pull/67)) ([#208](https://github.com/upwell-rs/rupa/pull/208))
- *(core)* [**breaking**] pools stream on a connection checked out for the stream ([#67](https://github.com/upwell-rs/rupa/pull/67)) ([#192](https://github.com/upwell-rs/rupa/pull/192))
- *(migrate,sql)* [**breaking**] read the SQL of MySQL and SQLite migrations into the schema ([#306](https://github.com/upwell-rs/rupa/pull/306))
- *(migrate)* read the SQL of PostgreSQL migrations into the schema ([#305](https://github.com/upwell-rs/rupa/pull/305))
- *(migrate,sql)* [**breaking**] fold plans into a schema and check catalogs against it ([#303](https://github.com/upwell-rs/rupa/pull/303))
- *(macros)* models take type parameters ([#259](https://github.com/upwell-rs/rupa/pull/259)) ([#280](https://github.com/upwell-rs/rupa/pull/280))
- *(macros)* streamed #[query] functions and repository methods ([#67](https://github.com/upwell-rs/rupa/pull/67)) ([#190](https://github.com/upwell-rs/rupa/pull/190))
- *(migrate)* [**breaking**] let a migration commit between its operations ([#354](https://github.com/upwell-rs/rupa/pull/354))
- *(migrate)* [**breaking**] follow views, functions, triggers and the like through SQL migrations ([#307](https://github.com/upwell-rs/rupa/pull/307))
- *(migrate)* read the schema of a database ([#293](https://github.com/upwell-rs/rupa/pull/293))
- *(core)* [**breaking**] run streamed queries with execute ([#67](https://github.com/upwell-rs/rupa/pull/67)) ([#185](https://github.com/upwell-rs/rupa/pull/185))
- *(core)* [**breaking**] typed row and stream errors ([#67](https://github.com/upwell-rs/rupa/pull/67)) ([#180](https://github.com/upwell-rs/rupa/pull/180))
- *(query)* [**breaking**] stream query results through Portal::rows ([#67](https://github.com/upwell-rs/rupa/pull/67)) ([#173](https://github.com/upwell-rs/rupa/pull/173))
- *(repo)* [**breaking**] RepoFuture, one dyn-compatible repository mode ([#33](https://github.com/upwell-rs/rupa/pull/33)) ([#172](https://github.com/upwell-rs/rupa/pull/172))
- *(sqlx)* stream query results lazily, with DECLARE/FETCH batches on PostgreSQL ([#67](https://github.com/upwell-rs/rupa/pull/67)) ([#178](https://github.com/upwell-rs/rupa/pull/178))
- *(sqlite,mysql)* stream query results lazily ([#67](https://github.com/upwell-rs/rupa/pull/67)) ([#177](https://github.com/upwell-rs/rupa/pull/177))
- *(postgres)* stream query results lazily, with DECLARE/FETCH batches in transactions ([#67](https://github.com/upwell-rs/rupa/pull/67)) ([#176](https://github.com/upwell-rs/rupa/pull/176))
- *(errors)* [**breaking**] group error kinds into a tree with Any fallbacks ([#151](https://github.com/upwell-rs/rupa/pull/151)) ([#155](https://github.com/upwell-rs/rupa/pull/155))
- *(migrate)* statement and lock timeouts for migration sessions ([#101](https://github.com/upwell-rs/rupa/pull/101)) ([#161](https://github.com/upwell-rs/rupa/pull/161))
- *(migrations)* [**breaking**] integrate explicit SQL and Rust migrations ([#19](https://github.com/upwell-rs/rupa/pull/19))

### Fixed

- *(driver-rusqlite)* [**breaking**] enforce foreign keys on every connection ([#284](https://github.com/upwell-rs/rupa/pull/284))
- *(query)* [**breaking**] refuse columns of a table a statement does not read ([#94](https://github.com/upwell-rs/rupa/pull/94)) ([#159](https://github.com/upwell-rs/rupa/pull/159))
- *(drivers)* [**breaking**] statements fail Busy instead of waiting behind a stream ([#67](https://github.com/upwell-rs/rupa/pull/67))
- *(macros)* honour crate = path in every rupa macro ([#110](https://github.com/upwell-rs/rupa/pull/110)) ([#154](https://github.com/upwell-rs/rupa/pull/154))
- *(sqlite)* [**breaking**] begin read-then-write transactions IMMEDIATE ([#90](https://github.com/upwell-rs/rupa/pull/90)) ([#153](https://github.com/upwell-rs/rupa/pull/153))
- *(release)* drop version pins from dev-dependencies between crates ([#148](https://github.com/upwell-rs/rupa/pull/148))
- *(migrate)* recheck standard_conforming_strings before each PostgreSQL script ([#142](https://github.com/upwell-rs/rupa/pull/142)) ([#163](https://github.com/upwell-rs/rupa/pull/163))
- *(migrate)* rename MySQL columns that rupa's length checks use ([#109](https://github.com/upwell-rs/rupa/pull/109)) ([#160](https://github.com/upwell-rs/rupa/pull/160))

### Other

- *(macros)* repository statements built once, checked by rupa::verify! ([#36](https://github.com/upwell-rs/rupa/pull/36)) ([#256](https://github.com/upwell-rs/rupa/pull/256))
- [**breaking**] keep typed error sources instead of stringified messages ([#204](https://github.com/upwell-rs/rupa/pull/204)) ([#245](https://github.com/upwell-rs/rupa/pull/245))
- *(core)* [**breaking**] run queries through Executor::run, unboxed on async executors ([#166](https://github.com/upwell-rs/rupa/pull/166)) ([#240](https://github.com/upwell-rs/rupa/pull/240))
- *(entity)* [**breaking**] entity capabilities as #[entity(..)] options ([#30](https://github.com/upwell-rs/rupa/pull/30)) ([#187](https://github.com/upwell-rs/rupa/pull/187))
- *(macros)* repository writes of one value built once ([#259](https://github.com/upwell-rs/rupa/pull/259)) ([#275](https://github.com/upwell-rs/rupa/pull/275))
- *(core)* [**breaking**] remove the old Joined/Aggregate builders; ModelSelect::count; base columns mix with model handles ([#214](https://github.com/upwell-rs/rupa/pull/214)) ([#239](https://github.com/upwell-rs/rupa/pull/239))
- word the Busy contract as the driver's limit, not a promise ([#222](https://github.com/upwell-rs/rupa/pull/222))
- *(core)* cursor dependence as const code over join shapes ([#25](https://github.com/upwell-rs/rupa/pull/25)) ([#216](https://github.com/upwell-rs/rupa/pull/216))
- *(drivers)* bind statements built once without copying their values ([#36](https://github.com/upwell-rs/rupa/pull/36)) ([#255](https://github.com/upwell-rs/rupa/pull/255))
- *(repo)* #26 leftovers: sync RLS through repositories, shared async transactions ([#171](https://github.com/upwell-rs/rupa/pull/171))
- [**breaking**] drivers, facade and tools on the mode modules ([#46](https://github.com/upwell-rs/rupa/pull/46)) ([#169](https://github.com/upwell-rs/rupa/pull/169))
- *(core)* [**breaking**] sync and asynchronous mode modules ([#46](https://github.com/upwell-rs/rupa/pull/46)) ([#167](https://github.com/upwell-rs/rupa/pull/167))
- *(repo)* [**breaking**] async repositories take async fn methods only ([#157](https://github.com/upwell-rs/rupa/pull/157))
- [**breaking**] remove rupa-upwell and the Upwell integration ([#152](https://github.com/upwell-rs/rupa/pull/152))
- *(errors)* [**breaking**] add DatabaseError with error kinds, replacing DynError ([#31](https://github.com/upwell-rs/rupa/pull/31)) ([#150](https://github.com/upwell-rs/rupa/pull/150))
- *(tests)* test PostgreSQL and MySQL on the oldest and newest servers ([#106](https://github.com/upwell-rs/rupa/pull/106)) ([#162](https://github.com/upwell-rs/rupa/pull/162))
- *(release)* [**breaking**] release to crates.io through retrokiller543/release-flow ([#146](https://github.com/upwell-rs/rupa/pull/146))
- *(repo)* [**breaking**] make native repository execution the default
- complete repository context flow
- reorganize modules and add SQLite examples
- Joins, step 5: #[derive(Joined)] merged entities
- Joins, step 3: on!
- Prefer async sqlx-mysql over the sync mysql driver
- Add async sqlx drivers for Postgres, MySQL and SQLite; run tests on nextest
- Upwell prep: pools, typed config, driver registry, erased transactions
- Milestone 8: native row-level security
- Milestone 7: MySQL and SQLite dialects and renderers
- Milestone 6: #[dsl::function] and rupa-dsl-std
- Milestone 5: #[query] grammar and #[repository]
- Milestone 4: transactions
- Milestone 3: Entity and capability derives
- Milestone 2: executors, drivers, conformance suite, tour example
- Set up workspace and complete milestone 1

## [0.1.0-pre.4](https://github.com/upwell-rs/rupa/compare/v0.1.0-pre.3...v0.1.0-pre.4) - 2026-12-03

### Added

- *(core)* [**breaking**] run streamed queries with execute ([#67](https://github.com/upwell-rs/rupa/pull/67)) ([#185](https://github.com/upwell-rs/rupa/pull/185))

## [0.1.0-pre.3](https://github.com/upwell-rs/rupa/compare/v0.1.0-pre.2...v0.1.0-pre.3) - 2026-12-03

### Added

- *(core)* [**breaking**] typed row and stream errors ([#67](https://github.com/upwell-rs/rupa/pull/67)) ([#180](https://github.com/upwell-rs/rupa/pull/180))
- *(query)* [**breaking**] stream query results through Portal::rows ([#67](https://github.com/upwell-rs/rupa/pull/67)) ([#173](https://github.com/upwell-rs/rupa/pull/173))
- *(repo)* [**breaking**] RepoFuture, one dyn-compatible repository mode ([#33](https://github.com/upwell-rs/rupa/pull/33)) ([#172](https://github.com/upwell-rs/rupa/pull/172))
- *(sqlx)* stream query results lazily, with DECLARE/FETCH batches on PostgreSQL ([#67](https://github.com/upwell-rs/rupa/pull/67)) ([#178](https://github.com/upwell-rs/rupa/pull/178))
- *(sqlite,mysql)* stream query results lazily ([#67](https://github.com/upwell-rs/rupa/pull/67)) ([#177](https://github.com/upwell-rs/rupa/pull/177))
- *(postgres)* stream query results lazily, with DECLARE/FETCH batches in transactions ([#67](https://github.com/upwell-rs/rupa/pull/67)) ([#176](https://github.com/upwell-rs/rupa/pull/176))

### Fixed

- *(query)* [**breaking**] refuse columns of a table a statement does not read ([#94](https://github.com/upwell-rs/rupa/pull/94)) ([#159](https://github.com/upwell-rs/rupa/pull/159))
- *(drivers)* [**breaking**] statements fail Busy instead of waiting behind a stream ([#67](https://github.com/upwell-rs/rupa/pull/67))

### Other

- *(repo)* #26 leftovers: sync RLS through repositories, shared async transactions ([#171](https://github.com/upwell-rs/rupa/pull/171))
- [**breaking**] drivers, facade and tools on the mode modules ([#46](https://github.com/upwell-rs/rupa/pull/46)) ([#169](https://github.com/upwell-rs/rupa/pull/169))
- *(core)* [**breaking**] sync and asynchronous mode modules ([#46](https://github.com/upwell-rs/rupa/pull/46)) ([#167](https://github.com/upwell-rs/rupa/pull/167))

## [0.1.0-pre.2](https://github.com/upwell-rs/rupa/compare/v0.1.0-pre.1...v0.1.0-pre.2) - 2026-12-02

### Added

- *(errors)* [**breaking**] group error kinds into a tree with Any fallbacks ([#151](https://github.com/upwell-rs/rupa/pull/151)) ([#155](https://github.com/upwell-rs/rupa/pull/155))
- *(migrate)* statement and lock timeouts for migration sessions ([#101](https://github.com/upwell-rs/rupa/pull/101)) ([#161](https://github.com/upwell-rs/rupa/pull/161))

### Fixed

- *(macros)* honour crate = path in every rupa macro ([#110](https://github.com/upwell-rs/rupa/pull/110)) ([#154](https://github.com/upwell-rs/rupa/pull/154))
- *(sqlite)* [**breaking**] begin read-then-write transactions IMMEDIATE ([#90](https://github.com/upwell-rs/rupa/pull/90)) ([#153](https://github.com/upwell-rs/rupa/pull/153))
- *(release)* drop version pins from dev-dependencies between crates ([#148](https://github.com/upwell-rs/rupa/pull/148))
- *(migrate)* recheck standard_conforming_strings before each PostgreSQL script ([#142](https://github.com/upwell-rs/rupa/pull/142)) ([#163](https://github.com/upwell-rs/rupa/pull/163))
- *(migrate)* rename MySQL columns that rupa's length checks use ([#109](https://github.com/upwell-rs/rupa/pull/109)) ([#160](https://github.com/upwell-rs/rupa/pull/160))

### Other

- *(repo)* [**breaking**] async repositories take async fn methods only ([#157](https://github.com/upwell-rs/rupa/pull/157))
- [**breaking**] remove rupa-upwell and the Upwell integration ([#152](https://github.com/upwell-rs/rupa/pull/152))
- *(errors)* [**breaking**] add DatabaseError with error kinds, replacing DynError ([#31](https://github.com/upwell-rs/rupa/pull/31)) ([#150](https://github.com/upwell-rs/rupa/pull/150))
- *(tests)* test PostgreSQL and MySQL on the oldest and newest servers ([#106](https://github.com/upwell-rs/rupa/pull/106)) ([#162](https://github.com/upwell-rs/rupa/pull/162))

## [0.1.0-pre.1](https://github.com/upwell-rs/rupa/releases/tag/v0.1.0-pre.1) - 2026-11-30

### Added

- *(migrations)* [**breaking**] integrate explicit SQL and Rust migrations ([#19](https://github.com/upwell-rs/rupa/pull/19))

### Other

- *(release)* [**breaking**] release to crates.io through retrokiller543/release-flow ([#146](https://github.com/upwell-rs/rupa/pull/146))
- *(repo)* [**breaking**] make native repository execution the default
- complete repository context flow
- reorganize modules and add SQLite examples
- Joins, step 5: #[derive(Joined)] merged entities
- Joins, step 3: on!
- Prefer async sqlx-mysql over the sync mysql driver
- Add async sqlx drivers for Postgres, MySQL and SQLite; run tests on nextest
- Upwell prep: pools, typed config, driver registry, erased transactions
- Milestone 8: native row-level security
- Milestone 7: MySQL and SQLite dialects and renderers
- Milestone 6: #[dsl::function] and rupa-dsl-std
- Milestone 5: #[query] grammar and #[repository]
- Milestone 4: transactions
- Milestone 3: Entity and capability derives
- Milestone 2: executors, drivers, conformance suite, tour example
- Set up workspace and complete milestone 1
