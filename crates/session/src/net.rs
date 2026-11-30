//! Wire protocol for online rooms, shared by the browser client and the `server` crate.
//!
//! Everything is JSON text over a WebSocket. The server is authoritative: it checks every
//! move against its own [`engine::Position`] and relays it to the other player.
//!
//! Flow:
//! 1. Host sends [`ClientMsg::Create`] → gets [`ServerMsg::Welcome`] (room code, seat token,
//!    colour) and a [`ServerMsg::Room`] snapshot.
//! 2. Guest sends [`ClientMsg::Join`] with the code → same two replies; the host gets a new
//!    [`ServerMsg::Room`] with the game started.
//! 3. Moves go up as [`ClientMsg::Move`] and come back to both players as [`ServerMsg::Moved`].
//! 4. A dropped player reconnects with [`ClientMsg::Join`] and their seat token.

use std::sync::Arc;

use engine::variants::{self, Setup};
use engine::{Color, DrawReason, GameOutcome, Ruleset, WinReason};
use serde::{Deserialize, Serialize};

/// Rules version. Both sides must match, so a balance patch can't mix rule sets in one game.
pub const PROTOCOL_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NetSetup {
    Standard,
    Chess960 { index: u16 },
}

impl NetSetup {
    pub fn to_setup(self) -> Setup {
        match self {
            NetSetup::Standard => Setup::Standard,
            NetSetup::Chess960 { index } => Setup::Chess960(index.min(959)),
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorPref {
    White,
    Black,
    Random,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetResult {
    /// `None` for a draw.
    pub winner: Option<Color>,
    pub reason: String,
}

impl NetResult {
    pub fn from_outcome(o: GameOutcome) -> Self {
        match o {
            GameOutcome::Win { winner, reason: WinReason::Checkmate } => {
                NetResult { winner: Some(winner), reason: "checkmate".into() }
            }
            GameOutcome::Draw(r) => NetResult {
                winner: None,
                reason: match r {
                    DrawReason::Stalemate => "stalemate",
                    DrawReason::FiftyMove => "fifty-move rule",
                    DrawReason::Repetition => "threefold repetition",
                    DrawReason::BareRoyals => "insufficient material",
                }
                .into(),
            },
        }
    }

    pub fn resignation(loser: Color) -> Self {
        NetResult { winner: Some(loser.opposite()), reason: format!("{} resigned", loser.name()) }
    }
}

/// Full snapshot of a room, from one player's point of view.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomView {
    pub code: String,
    /// Your colour in the current game.
    pub you: Color,
    /// Army names, indexed by [`Color::index`]; `None` while that seat is empty.
    pub armies: [Option<String>; 2],
    pub setup: NetSetup,
    /// Moves of the current game in UCI notation (empty until both players are in).
    pub moves: Vec<String>,
    pub result: Option<NetResult>,
    pub opponent_connected: bool,
    /// Who has asked for a rematch, indexed by [`Color::index`].
    pub rematch: [bool; 2],
    /// Counts games played in this room (colours swap on every rematch).
    pub game_no: u32,
}

impl RoomView {
    /// Both seats are taken, so the game is on.
    pub fn started(&self) -> bool {
        self.armies.iter().all(Option::is_some)
    }

    /// The ruleset for the current game, once both armies are known.
    pub fn rules(&self) -> Option<Arc<Ruleset>> {
        let [Some(w), Some(b)] = &self.armies else { return None };
        variants::matchup_by_name(w, b, self.setup.to_setup()).ok()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMsg {
    Create { version: String, army: String, color: ColorPref, setup: NetSetup },
    /// Join a room by code. With the `token` from an earlier [`ServerMsg::Welcome`], this
    /// reclaims your seat after a disconnect (and `army` is ignored).
    Join { version: String, code: String, army: String, token: Option<String> },
    /// `ply` is the index this move will have in [`RoomView::moves`].
    Move { ply: u32, uci: String },
    Resign,
    Rematch,
    Leave,
    Ping,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMsg {
    /// Your seat: keep the token to reconnect.
    Welcome { code: String, token: String, you: Color },
    Room(RoomView),
    Moved { ply: u32, uci: String },
    Opponent { connected: bool },
    Error { message: String },
    Pong,
}

impl ClientMsg {
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("message serialises")
    }
    pub fn from_json(s: &str) -> Result<Self, String> {
        serde_json::from_str(s).map_err(|e| e.to_string())
    }
}

impl ServerMsg {
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("message serialises")
    }
    pub fn from_json(s: &str) -> Result<Self, String> {
        serde_json::from_str(s).map_err(|e| e.to_string())
    }
}

/// Normalises a typed room code (case, spaces, a pasted link's `?room=` part).
pub fn clean_code(input: &str) -> String {
    let s = input.trim();
    let s = s.rsplit("room=").next().unwrap_or(s);
    s.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_uppercase()).take(8).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_roundtrip() {
        let msgs = [
            ClientMsg::Create { version: "x".into(), army: "Robotic".into(), color: ColorPref::Random, setup: NetSetup::Chess960 { index: 7 } },
            ClientMsg::Move { ply: 3, uci: "e7e8q".into() },
            ClientMsg::Resign,
        ];
        for m in msgs {
            assert_eq!(ClientMsg::from_json(&m.to_json()).unwrap(), m);
        }
        let s = ServerMsg::Welcome { code: "ABCD".into(), token: "t".into(), you: Color::Black };
        assert_eq!(ServerMsg::from_json(&s.to_json()).unwrap(), s);
        assert!(ClientMsg::Ping.to_json().contains("\"type\":\"ping\""));
    }

    #[test]
    fn codes_are_cleaned() {
        assert_eq!(clean_code(" k7qx "), "K7QX");
        assert_eq!(clean_code("https://example.com/?room=ab-12"), "AB12");
    }

    #[test]
    fn room_view_builds_rules() {
        let v = RoomView {
            code: "A".into(),
            you: Color::White,
            armies: [Some("Angelic".into()), Some("Necrotic".into())],
            setup: NetSetup::Standard,
            moves: vec![],
            result: None,
            opponent_connected: true,
            rematch: [false; 2],
            game_no: 1,
        };
        assert!(v.started());
        assert!(v.rules().is_some());
    }
}
