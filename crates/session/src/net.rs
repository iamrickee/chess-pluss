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

/// A chess clock setting: `base_secs` each, plus `increment_secs` after every move.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeControl {
    pub base_secs: u32,
    pub increment_secs: u32,
}

impl TimeControl {
    pub const fn new(minutes: u32, increment_secs: u32) -> Self {
        TimeControl { base_secs: minutes * 60, increment_secs }
    }

    /// "5+3" style label (minutes + seconds).
    pub fn label(&self) -> String {
        format!("{}+{}", self.base_secs / 60, self.increment_secs)
    }
}

/// The time controls offered when creating a room.
/// (Shown as a grid, three per row, with "No clock" as the last tile.)
pub const TIME_CONTROLS: [TimeControl; 11] = [
    TimeControl::new(1, 0),
    TimeControl::new(2, 1),
    TimeControl::new(3, 0),
    TimeControl::new(3, 2),
    TimeControl::new(5, 0),
    TimeControl::new(5, 3),
    TimeControl::new(10, 0),
    TimeControl::new(10, 5),
    TimeControl::new(15, 10),
    TimeControl::new(30, 0),
    TimeControl::new(30, 20),
];

impl TimeControl {
    /// Speed category from the estimated game length (base + 40 moves of increment),
    /// using the same thresholds as most chess sites.
    pub fn category(&self) -> &'static str {
        match self.base_secs + 40 * self.increment_secs {
            0..180 => "Bullet",
            180..480 => "Blitz",
            480..1500 => "Rapid",
            _ => "Classical",
        }
    }
}

/// Clock state at the moment the server sent it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockView {
    /// Time left, indexed by [`Color::index`].
    pub remaining_ms: [u64; 2],
    /// Whose clock is ticking (`None` before both sides have moved, and after the game).
    pub running: Option<Color>,
}

/// Longest chat message, in characters.
pub const MAX_CHAT_CHARS: usize = 200;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatLine {
    pub from: Color,
    pub text: String,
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
            GameOutcome::Win { winner, reason: WinReason::Resignation } => {
                NetResult { winner: Some(winner), reason: "resignation".into() }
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

    /// `loser` ran out of time. If the opponent has nothing left to mate with, it's a draw.
    pub fn timeout(loser: Color, opponent_can_win: bool) -> Self {
        if opponent_can_win {
            NetResult { winner: Some(loser.opposite()), reason: format!("{} ran out of time", loser.name()) }
        } else {
            NetResult { winner: None, reason: "timeout against a bare king".into() }
        }
    }

    pub fn draw_agreed() -> Self {
        NetResult { winner: None, reason: "agreement".into() }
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
    /// `None` = no clock.
    #[serde(default)]
    pub time_control: Option<TimeControl>,
    #[serde(default)]
    pub clock: Option<ClockView>,
    /// Who has offered a draw that is still open.
    #[serde(default)]
    pub draw_offer: Option<Color>,
    /// Recent chat, oldest first.
    #[serde(default)]
    pub chat: Vec<ChatLine>,
    /// Who has asked to take back their last move (still open).
    #[serde(default)]
    pub takeback_offer: Option<Color>,
    /// Counts accepted takebacks this game, so clients know to rebuild their board.
    #[serde(default)]
    pub undo_no: u32,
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
    Create {
        version: String,
        army: String,
        color: ColorPref,
        setup: NetSetup,
        #[serde(default)]
        time_control: Option<TimeControl>,
    },
    /// Join a room by code. With the `token` from an earlier [`ServerMsg::Welcome`], this
    /// reclaims your seat after a disconnect (and `army` is ignored).
    Join { version: String, code: String, army: String, token: Option<String> },
    /// `ply` is the index this move will have in [`RoomView::moves`].
    Move { ply: u32, uci: String },
    Resign,
    /// Offer a draw, or accept the opponent's open offer.
    OfferDraw,
    DeclineDraw,
    /// Ask to take back your last move, or accept the opponent's open request.
    Takeback,
    DeclineTakeback,
    Chat { text: String },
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
    Moved {
        ply: u32,
        uci: String,
        /// Clocks right after the move (rooms with a time control).
        #[serde(default)]
        clock: Option<ClockView>,
    },
    Chat(ChatLine),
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

/// Tidies a chat message: control characters out, whitespace trimmed, at most
/// [`MAX_CHAT_CHARS`] characters. `None` if nothing is left.
pub fn clean_chat(input: &str) -> Option<String> {
    let s: String = input.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let s: String = s.trim().chars().take(MAX_CHAT_CHARS).collect();
    (!s.is_empty()).then_some(s)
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
            ClientMsg::Create {
                version: "x".into(),
                army: "Robotic".into(),
                color: ColorPref::Random,
                setup: NetSetup::Chess960 { index: 7 },
                time_control: Some(TimeControl::new(5, 3)),
            },
            ClientMsg::Chat { text: "gg".into() },
            ClientMsg::OfferDraw,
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
    fn chat_is_cleaned() {
        assert_eq!(clean_chat("  gg\nwp  ").as_deref(), Some("gg wp"));
        assert_eq!(clean_chat("   "), None);
        assert_eq!(clean_chat(&"x".repeat(500)).unwrap().len(), MAX_CHAT_CHARS);
        assert_eq!(TimeControl::new(5, 3).label(), "5+3");
        let cats: Vec<&str> = TIME_CONTROLS.iter().map(TimeControl::category).collect();
        assert_eq!(cats, ["Bullet", "Bullet", "Blitz", "Blitz", "Blitz", "Blitz", "Rapid", "Rapid", "Rapid", "Classical", "Classical"]);
    }

    #[test]
    fn old_messages_without_new_fields_still_parse() {
        let m = ServerMsg::from_json(r#"{"type":"moved","ply":0,"uci":"e2e4"}"#).unwrap();
        assert_eq!(m, ServerMsg::Moved { ply: 0, uci: "e2e4".into(), clock: None });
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
            time_control: None,
            clock: None,
            draw_offer: None,
            chat: Vec::new(),
            takeback_offer: None,
            undo_no: 0,
        };
        assert!(v.started());
        assert!(v.rules().is_some());
    }
}
