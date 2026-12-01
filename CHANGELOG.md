# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Changed

- **Support policy:** rupa now supports PostgreSQL 15 and newer (was 13 and
  newer). The minimum is the oldest major upstream still supports: when
  upstream ends a major's support, the next rupa release raises the minimum,
  and CI's oldest server with it. MySQL stays at 8.0.19 and newer, SQLite at
  3.38 and newer. CI tests PostgreSQL 15 and 19 and MySQL 8.0 and 8.4
  ([#106](https://github.com/upwell-rs/rupa/issues/106)).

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
