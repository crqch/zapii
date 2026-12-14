//! `zapii` core library powering both the Ratatui TUI and the Clap CLI for
//! [`zapisy.ii.uni.wroc.pl`](https://zapisy.ii.uni.wroc.pl).
//!
//! Modules are organized around clean boundaries:
//! - [`api`]: HTTP client, `projektzapisy` HTML/JSON parsers, and calendar exporters.
//! - [`auth`]: USOS CAS, Django credential, and direct cookie authentication with 14-day persistence.
//! - [`config`]: TOML configuration, theme presets, icon sets, and Vim keymap trie.
//! - [`i18n`]: Embedded English and Polish catalogs with runtime overrides.
//! - [`storage`]: WAL-mode SQLite cache and durable local automation queue.
//! - [`study`]: Study plan definitions, Zapisy course classification, ECTS calculation, and requirement checks.
//! - [`queue`]: Pre-flight ECTS/conflict validator and server-clock-synced scheduler.
//! - [`cli`] & [`tui`]: Command-line and terminal user interfaces sharing the same core.

pub mod api;
pub mod auth;
pub mod cli;
pub mod config;
pub mod i18n;
pub mod queue;
pub mod storage;
pub mod study;
pub mod tui;
