# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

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
