//! Variant-agnostic chess engine core.
//!
//! - [`rules`]: data-driven piece/army/ruleset definitions.
//! - [`position`]: board state, FEN, make/unmake, attack detection, game outcome.
//! - [`movegen`]: move generation driven entirely by piece definitions.
//! - [`search`] / [`eval`]: generic alpha-beta search and evaluation.
//! - [`variants`]: concrete rulesets (standard chess, Chess960, ...).
//!
//! This crate has no knowledge of any frontend.

pub mod book;
pub mod eval;
pub mod movegen;
pub mod perft;
pub mod position;
pub mod rng;
pub mod rules;
pub mod search;
pub mod types;
pub mod variants;

pub use position::{GameOutcome, DrawReason, Position, WinReason};
pub use rules::{Army, PieceDef, Ruleset, RulesetSpec};
pub use types::{Color, Move, MoveFlag, Piece, PieceKind, Sq};
