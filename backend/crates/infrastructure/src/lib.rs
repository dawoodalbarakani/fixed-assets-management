//! Persistence and external adapters for EFAM.
//!
//! Keep SQL dialect-specific behavior here. PostgreSQL is the reference
//! production dialect; SQLite and MySQL require independent integration tests.

pub mod asset_repository;
pub mod database;
pub mod migrations;
