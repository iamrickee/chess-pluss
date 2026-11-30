//! Room bookkeeping, independent of any networking so it can be unit tested.
//!
//! Every method takes the id of the connection that sent a message and returns the
//! messages to send back out, addressed by connection id.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use engine::{Color, Position};
use session::net::{ColorPref, NetResult, NetSetup, RoomView, ServerMsg, PROTOCOL_VERSION};

pub type ConnId = u64;
pub type Outbox = Vec<(ConnId, ServerMsg)>;

/// Rooms nobody is connected to are dropped after this long.
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(2 * 60 * 60);
/// Upper bound on open rooms, so a flood of creates can't exhaust memory.
pub const MAX_ROOMS: usize = 5_000;

/// Room codes avoid look-alike characters (0/O, 1/I/L).
const CODE_ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
const CODE_LEN: usize = 5;

struct Seat {
    token: String,
    army: String,
    conn: Option<ConnId>,
    rematch: bool,
}

struct Room {
    code: String,
    setup: NetSetup,
    /// Indexed by colour in the current game (they swap on a rematch).
    seats: [Option<Seat>; 2],
    /// Present once both seats are filled.
    pos: Option<Position>,
    moves: Vec<String>,
    result: Option<NetResult>,
    game_no: u32,
    /// When the last connection left (None while someone is connected).
    idle_since: Option<Instant>,
}

impl Room {
    fn view(&self, you: Color) -> RoomView {
        let opp = you.opposite().index();
        RoomView {
            code: self.code.clone(),
            you,
            armies: [0, 1].map(|i| self.seats[i].as_ref().map(|s| s.army.clone())),
            setup: self.setup,
            moves: self.moves.clone(),
            result: self.result.clone(),
            opponent_connected: self.seats[opp].as_ref().is_some_and(|s| s.conn.is_some()),
            rematch: [0, 1].map(|i| self.seats[i].as_ref().is_some_and(|s| s.rematch)),
            game_no: self.game_no,
        }
    }

    /// A `Room` snapshot for every connected player.
    fn broadcast_views(&self, out: &mut Outbox) {
        for color in Color::ALL {
            if let Some(conn) = self.conn(color) {
                out.push((conn, ServerMsg::Room(self.view(color))));
            }
        }
    }

    fn conn(&self, color: Color) -> Option<ConnId> {
        self.seats[color.index()].as_ref().and_then(|s| s.conn)
    }

    /// Sets up a fresh game for the current seats.
    fn start_game(&mut self) -> Result<(), String> {
        let [Some(w), Some(b)] = &self.seats else { return Err("waiting for an opponent".into()) };
        let rules = engine::variants::matchup_by_name(&w.army, &b.army, self.setup.to_setup())?;
        self.pos = Some(rules.start_position());
        self.moves.clear();
        self.result = None;
        self.game_no += 1;
        for s in self.seats.iter_mut().flatten() {
            s.rematch = false;
        }
        Ok(())
    }
}

#[derive(Default)]
pub struct Lobby {
    rooms: HashMap<String, Room>,
    /// Which room and seat each connection occupies.
    seated: HashMap<ConnId, (String, Color)>,
}

fn error(conn: ConnId, message: impl Into<String>) -> Outbox {
    vec![(conn, ServerMsg::Error { message: message.into() })]
}

fn random_bytes<const N: usize>() -> [u8; N] {
    let mut buf = [0u8; N];
    getrandom::fill(&mut buf).expect("OS random number generator");
    buf
}

fn new_token() -> String {
    random_bytes::<16>().iter().map(|b| format!("{b:02x}")).collect()
}

fn check_version(version: &str) -> Result<(), String> {
    if version == PROTOCOL_VERSION {
        Ok(())
    } else {
        Err(format!(
            "This page is running rules v{version} but the server has v{PROTOCOL_VERSION}. Please reload the page."
        ))
    }
}

fn check_army(army: &str) -> Result<(), String> {
    engine::variants::army(army).map(|_| ()).ok_or_else(|| format!("Unknown army '{army}'."))
}

impl Lobby {
    pub fn room_count(&self) -> usize {
        self.rooms.len()
    }

    fn new_code(&self) -> String {
        loop {
            let code: String =
                random_bytes::<CODE_LEN>().iter().map(|b| CODE_ALPHABET[*b as usize % CODE_ALPHABET.len()] as char).collect();
            if !self.rooms.contains_key(&code) {
                return code;
            }
        }
    }

    pub fn create(&mut self, conn: ConnId, version: &str, army: &str, pref: ColorPref, setup: NetSetup) -> Outbox {
        if let Err(e) = check_version(version).and_then(|_| check_army(army)) {
            return error(conn, e);
        }
        if let NetSetup::Chess960 { index } = setup
            && index >= 960
        {
            return error(conn, "Chess960 positions are numbered 0 to 959.");
        }
        if self.rooms.len() >= MAX_ROOMS {
            return error(conn, "The server is full right now. Please try again later.");
        }
        let mut out = self.leave(conn);
        let color = match pref {
            ColorPref::White => Color::White,
            ColorPref::Black => Color::Black,
            ColorPref::Random => {
                if random_bytes::<1>()[0] & 1 == 0 {
                    Color::White
                } else {
                    Color::Black
                }
            }
        };
        let code = self.new_code();
        let token = new_token();
        let mut room = Room {
            code: code.clone(),
            setup,
            seats: [None, None],
            pos: None,
            moves: Vec::new(),
            result: None,
            game_no: 0,
            idle_since: None,
        };
        room.seats[color.index()] = Some(Seat { token: token.clone(), army: army.to_string(), conn: Some(conn), rematch: false });
        out.push((conn, ServerMsg::Welcome { code: code.clone(), token, you: color }));
        out.push((conn, ServerMsg::Room(room.view(color))));
        self.seated.insert(conn, (code.clone(), color));
        self.rooms.insert(code, room);
        out
    }

    pub fn join(&mut self, conn: ConnId, version: &str, code: &str, army: &str, token: Option<&str>) -> Outbox {
        if let Err(e) = check_version(version) {
            return error(conn, e);
        }
        let code = session::net::clean_code(code);
        if !self.rooms.contains_key(&code) {
            return error(conn, format!("There is no room {code}. It may have expired; ask for a new link."));
        }
        // Leaving a different room first (joining the same room again is a reconnect).
        let mut out = match self.seated.get(&conn) {
            Some((c, _)) if *c != code => self.leave(conn),
            _ => Vec::new(),
        };
        let room = self.rooms.get_mut(&code).expect("checked above");

        // Reclaim a seat with its token.
        let reclaimed = token.and_then(|t| Color::ALL.into_iter().find(|c| room.seats[c.index()].as_ref().is_some_and(|s| s.token == t)));
        if let Some(color) = reclaimed {
            let seat = room.seats[color.index()].as_mut().expect("found above");
            if let Some(old) = seat.conn
                && old != conn
            {
                self.seated.remove(&old);
                out.push((old, ServerMsg::Error { message: "This game was opened in another tab or device.".into() }));
            }
            seat.conn = Some(conn);
            let token = seat.token.clone();
            room.idle_since = None;
            self.seated.insert(conn, (code.clone(), color));
            out.push((conn, ServerMsg::Welcome { code: code.clone(), token, you: color }));
            out.push((conn, ServerMsg::Room(room.view(color))));
            if let Some(opp) = room.conn(color.opposite()) {
                out.push((opp, ServerMsg::Opponent { connected: true }));
            }
            return out;
        }

        // Take the free seat.
        let Some(color) = Color::ALL.into_iter().find(|c| room.seats[c.index()].is_none()) else {
            out.extend(error(conn, format!("Room {code} already has two players.")));
            return out;
        };
        if let Err(e) = check_army(army) {
            out.extend(error(conn, e));
            return out;
        }
        let token = new_token();
        room.seats[color.index()] = Some(Seat { token: token.clone(), army: army.to_string(), conn: Some(conn), rematch: false });
        room.idle_since = None;
        if let Err(e) = room.start_game() {
            room.seats[color.index()] = None;
            out.extend(error(conn, e));
            return out;
        }
        self.seated.insert(conn, (code.clone(), color));
        out.push((conn, ServerMsg::Welcome { code, token, you: color }));
        room.broadcast_views(&mut out);
        out
    }

    fn seat_of(&self, conn: ConnId) -> Option<(String, Color)> {
        self.seated.get(&conn).cloned()
    }

    pub fn play(&mut self, conn: ConnId, ply: u32, uci: &str) -> Outbox {
        let Some((code, color)) = self.seat_of(conn) else { return error(conn, "You are not in a room.") };
        let Some(room) = self.rooms.get_mut(&code) else { return error(conn, "That room has closed.") };
        let resync = |room: &Room, msg: &str| vec![(conn, ServerMsg::Error { message: msg.into() }), (conn, ServerMsg::Room(room.view(color)))];
        let Some(pos) = room.pos.as_mut() else { return resync(room, "The game hasn't started yet.") };
        if room.result.is_some() {
            return resync(room, "The game is over.");
        }
        if ply as usize != room.moves.len() || pos.side_to_move() != color {
            return resync(room, "It's not your turn.");
        }
        let Some(m) = pos.parse_uci(uci) else { return resync(room, "That move isn't legal.") };
        pos.make_move(m);
        room.moves.push(uci.to_string());
        room.result = pos.outcome().map(NetResult::from_outcome);
        let mut out = Vec::new();
        for c in Color::ALL {
            if let Some(to) = room.conn(c) {
                out.push((to, ServerMsg::Moved { ply, uci: uci.to_string() }));
            }
        }
        if room.result.is_some() {
            room.broadcast_views(&mut out);
        }
        out
    }

    pub fn resign(&mut self, conn: ConnId) -> Outbox {
        let Some((code, color)) = self.seat_of(conn) else { return error(conn, "You are not in a room.") };
        let Some(room) = self.rooms.get_mut(&code) else { return Vec::new() };
        if room.pos.is_none() || room.result.is_some() {
            return Vec::new();
        }
        room.result = Some(NetResult::resignation(color));
        let mut out = Vec::new();
        room.broadcast_views(&mut out);
        out
    }

    pub fn rematch(&mut self, conn: ConnId) -> Outbox {
        let Some((code, color)) = self.seat_of(conn) else { return error(conn, "You are not in a room.") };
        let Some(room) = self.rooms.get_mut(&code) else { return Vec::new() };
        if room.result.is_none() {
            return Vec::new();
        }
        if let Some(seat) = room.seats[color.index()].as_mut() {
            seat.rematch = true;
        }
        if room.seats.iter().all(|s| s.as_ref().is_some_and(|s| s.rematch)) {
            // Swap colours; each player keeps their army.
            room.seats.swap(0, 1);
            if let Err(e) = room.start_game() {
                return error(conn, e);
            }
            for c in Color::ALL {
                if let Some(id) = room.conn(c) {
                    self.seated.insert(id, (code.clone(), c));
                }
            }
        }
        let mut out = Vec::new();
        room.broadcast_views(&mut out);
        out
    }

    /// Leaves the room for good: an unfinished game counts as resigned and the seat is freed
    /// only if the game never started.
    pub fn leave(&mut self, conn: ConnId) -> Outbox {
        let Some((code, color)) = self.seated.remove(&conn) else { return Vec::new() };
        let Some(room) = self.rooms.get_mut(&code) else { return Vec::new() };
        if room.pos.is_some() && room.result.is_none() {
            room.result = Some(NetResult::resignation(color));
        }
        if room.pos.is_none() {
            // Nobody else is here yet: close the room.
            self.rooms.remove(&code);
            return Vec::new();
        }
        if let Some(seat) = room.seats[color.index()].as_mut() {
            seat.conn = None;
            // Invalidate the token so a stale tab can't take the seat back.
            seat.token = new_token();
        }
        let mut out = Vec::new();
        room.broadcast_views(&mut out);
        if room.seats.iter().flatten().all(|s| s.conn.is_none()) {
            room.idle_since = Some(Instant::now());
        }
        out
    }

    /// The connection dropped (it may come back with its token).
    pub fn disconnect(&mut self, conn: ConnId) -> Outbox {
        let Some((code, color)) = self.seated.remove(&conn) else { return Vec::new() };
        let Some(room) = self.rooms.get_mut(&code) else { return Vec::new() };
        if let Some(seat) = room.seats[color.index()].as_mut()
            && seat.conn == Some(conn)
        {
            seat.conn = None;
        }
        let mut out = Vec::new();
        if let Some(opp) = room.conn(color.opposite()) {
            out.push((opp, ServerMsg::Opponent { connected: false }));
        }
        if room.seats.iter().flatten().all(|s| s.conn.is_none()) {
            room.idle_since = Some(Instant::now());
        }
        out
    }

    /// Drops rooms that have had nobody connected for [`IDLE_TIMEOUT`].
    pub fn sweep(&mut self, now: Instant) {
        self.rooms.retain(|_, r| r.idle_since.is_none_or(|t| now.duration_since(t) < IDLE_TIMEOUT));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use session::net::ClientMsg;

    const V: &str = PROTOCOL_VERSION;

    fn welcome(out: &Outbox, conn: ConnId) -> (String, String, Color) {
        out.iter()
            .find_map(|(c, m)| match m {
                ServerMsg::Welcome { code, token, you } if *c == conn => Some((code.clone(), token.clone(), *you)),
                _ => None,
            })
            .expect("welcome")
    }

    fn last_view(out: &Outbox, conn: ConnId) -> RoomView {
        out.iter()
            .rev()
            .find_map(|(c, m)| match m {
                ServerMsg::Room(v) if *c == conn => Some(v.clone()),
                _ => None,
            })
            .expect("room view")
    }

    fn has_error(out: &Outbox, conn: ConnId) -> bool {
        out.iter().any(|(c, m)| *c == conn && matches!(m, ServerMsg::Error { .. }))
    }

    #[test]
    fn create_join_play_and_relay() {
        let mut l = Lobby::default();
        let out = l.create(1, V, "Robotic", ColorPref::White, NetSetup::Standard);
        let (code, _, you) = welcome(&out, 1);
        assert_eq!(you, Color::White);
        assert!(!last_view(&out, 1).started());

        let out = l.join(2, V, &code.to_lowercase(), "Necrotic", None);
        assert_eq!(welcome(&out, 2).2, Color::Black);
        let host_view = last_view(&out, 1);
        assert!(host_view.started());
        assert_eq!(host_view.armies, [Some("Robotic".to_string()), Some("Necrotic".to_string())]);

        // Black can't move first; White can.
        assert!(has_error(&l.play(2, 0, "e7e5"), 2));
        let out = l.play(1, 0, "e2e4");
        assert!(out.iter().any(|(c, m)| *c == 2 && *m == ServerMsg::Moved { ply: 0, uci: "e2e4".into() }));
        // Wrong ply or illegal move: error plus resync.
        assert!(has_error(&l.play(2, 0, "e7e5"), 2));
        let out = l.play(2, 1, "e7e9");
        assert!(has_error(&out, 2) && last_view(&out, 2).moves == ["e2e4"]);
        assert!(!has_error(&l.play(2, 1, "e7e5"), 2));
    }

    #[test]
    fn third_player_is_turned_away_and_codes_expire() {
        let mut l = Lobby::default();
        let (code, _, _) = welcome(&l.create(1, V, "Classic", ColorPref::Random, NetSetup::Standard), 1);
        l.join(2, V, &code, "Classic", None);
        assert!(has_error(&l.join(3, V, &code, "Classic", None), 3));
        assert!(has_error(&l.join(3, V, "NOPE1", "Classic", None), 3));
        assert!(has_error(&l.join(3, "0.0.0-old", &code, "Classic", None), 3), "version mismatch");
    }

    #[test]
    fn reconnect_with_token_keeps_the_seat() {
        let mut l = Lobby::default();
        let (code, token, white) = welcome(&l.create(1, V, "Angelic", ColorPref::White, NetSetup::Standard), 1);
        l.join(2, V, &code, "Demonic", None);
        l.play(1, 0, "e2e3");
        let out = l.disconnect(1);
        assert!(out.contains(&(2, ServerMsg::Opponent { connected: false })));
        let out = l.join(7, V, &code, "ignored", Some(&token));
        assert_eq!(welcome(&out, 7).2, white);
        assert_eq!(last_view(&out, 7).moves, ["e2e3"]);
        assert!(out.contains(&(2, ServerMsg::Opponent { connected: true })));
        // The new connection can keep playing.
        assert!(!has_error(&l.play(2, 1, "e7e5"), 2));
        assert!(!has_error(&l.play(7, 2, "d2d3"), 7));
    }

    #[test]
    fn resign_then_rematch_swaps_colours() {
        let mut l = Lobby::default();
        let (code, _, _) = welcome(&l.create(1, V, "Geologic", ColorPref::White, NetSetup::Chess960 { index: 100 }), 1);
        l.join(2, V, &code, "Classic", None);
        let out = l.resign(2);
        let v = last_view(&out, 1);
        assert_eq!(v.result.as_ref().unwrap().winner, Some(Color::White));
        let out = l.rematch(1);
        assert_eq!(last_view(&out, 2).rematch, [true, false]);
        let out = l.rematch(2);
        let v1 = last_view(&out, 1);
        assert_eq!(v1.you, Color::Black, "colours swap");
        assert_eq!(v1.armies, [Some("Classic".to_string()), Some("Geologic".to_string())], "armies follow players");
        assert!(v1.result.is_none() && v1.moves.is_empty() && v1.game_no == 2);
        // Player 2 is White now and moves first.
        assert!(!has_error(&l.play(2, 0, "e2e4"), 2));
    }

    #[test]
    fn checkmate_ends_the_game() {
        let mut l = Lobby::default();
        let (code, _, _) = welcome(&l.create(1, V, "Classic", ColorPref::White, NetSetup::Standard), 1);
        l.join(2, V, &code, "Classic", None);
        let mut out = Vec::new();
        for (i, (conn, m)) in [(1, "f2f3"), (2, "e7e5"), (1, "g2g4"), (2, "d8h4")].into_iter().enumerate() {
            out = l.play(conn, i as u32, m);
        }
        let v = last_view(&out, 1);
        assert_eq!(v.result, Some(NetResult { winner: Some(Color::Black), reason: "checkmate".into() }));
        assert!(has_error(&l.play(1, 4, "a2a3"), 1));
    }

    #[test]
    fn leaving_forfeits_and_empty_rooms_close() {
        let mut l = Lobby::default();
        let (code, _, _) = welcome(&l.create(1, V, "Classic", ColorPref::White, NetSetup::Standard), 1);
        l.leave(1);
        assert_eq!(l.room_count(), 0, "a room nobody joined closes when its host leaves");

        let (code2, _, _) = welcome(&l.create(1, V, "Classic", ColorPref::White, NetSetup::Standard), 1);
        assert_ne!(code, code2);
        l.join(2, V, &code2, "Necrotic", None);
        let out = l.leave(1);
        assert_eq!(last_view(&out, 2).result.unwrap().winner, Some(Color::Black));
        l.disconnect(2);
        l.sweep(Instant::now() + IDLE_TIMEOUT + Duration::from_secs(1));
        assert_eq!(l.room_count(), 0);
    }

    #[test]
    fn client_messages_parse() {
        let m = ClientMsg::from_json(r#"{"type":"move","ply":0,"uci":"e2e4"}"#).unwrap();
        assert_eq!(m, ClientMsg::Move { ply: 0, uci: "e2e4".into() });
    }
}
