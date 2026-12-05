//! caissora-core: logica di CaissoraChess indipendente da Tauri (testabile senza WebView).
pub mod adaptive;
pub mod analysis;
pub mod backup;
pub mod chess;
pub mod companion;
pub mod db;
pub mod dna;
pub mod download;
pub mod engine;
pub mod error;
pub mod games;
pub mod historical;
pub mod id_filter;
pub mod locale;
pub mod memory;
pub mod openings;
pub mod personality;
pub mod puzzle;
pub mod puzzle_index;
pub mod puzzle_store;
pub mod scenario;
pub mod stress;
pub mod theme;
pub mod tournament;

pub use error::{Error, Result};
pub use rusqlite; // riesportato: stessa versione ovunque
