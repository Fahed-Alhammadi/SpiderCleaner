//! End-to-end tests of the engine: the fixture adapter, a temporary sandbox, the real SQLite
//! index and the real recovery folder. Every test works inside a temporary folder that it
//! creates. Nothing outside that folder is read or changed.

#![cfg(any(unix, windows))]

mod common;
mod compat;

mod busy;
mod crash;
mod flow;
mod kill;
mod measure;
mod plans;
mod recovery;
mod refusals;
mod review;
mod windows;
