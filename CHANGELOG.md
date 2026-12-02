# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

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
