//! Tillpoint core: all POS logic and storage, independent of any UI shell.
//! The desktop app and the browser preview bridge both call `App::call`.

pub mod app;
pub mod auth;
pub mod barcode;
pub mod catalog;
pub mod db;
pub mod demo;
pub mod error;
pub mod hardware;
pub mod inventory;
pub mod receipt;
pub mod reports;
pub mod sales;
pub mod shifts;
pub mod sync;
pub mod util;

#[cfg(test)]
pub mod testutil;

pub use app::App;
pub use error::{Error, Result};
