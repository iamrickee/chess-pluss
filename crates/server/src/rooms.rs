//! Room bookkeeping, independent of any networking so it can be unit tested.
//!
//! Every method takes the id of the connection that sent a message (and the current
//! time, for clocks) and returns the messages to send back out, addressed by connection id.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use engine::{Color, Position};
use session::net::{
    ChatLine, ClockView, ColorPref, NetResult, NetSetup, PROTOCOL_VERSION, RoomView, ServerMsg, TimeControl, clean_chat,
};

pub type ConnId = u64;
pub type Outbox = Vec<(ConnId, ServerMsg)>;

/// Rooms nobody is connected to are dropped after this long.
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(2 * 60 * 60);
/// Upper bound on open rooms, so a flood of creates can't exhaust memory.
pub const MAX_ROOMS: usize = 5_000;
/// Chat lines kept per room (sent again on reconnect).
const CHAT_HISTORY: usize = 50;
/// At most this many chat messages per player in [`CHAT_WINDOW`].
const CHAT_BURST: usize = 5;
const CHAT_WINDOW: Duration = Duration::from_secs(10);
/// Longest time control a room may ask for.
const MAX_BASE_SECS: u32 = 3 * 60 * 60;
const MAX_INCREMENT_SECS: u32 = 60;

/// Room codes avoid look-alike characters (0/O, 1/I/L).
const CODE_ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
const CODE_LEN: usize = 5;

struct Seat {
    token: String,
    army: String,
    conn: Option<ConnId>,
    rematch: bool,
    /// When this player's recent chat messages were sent (for rate limiting).
    chat_times: Vec<Instant>,
}

impl Seat {
    fn new(token: String, army: &str, conn: ConnId) -> Self {
        Seat { token, army: army.to_string(), conn: Some(conn), rematch: false, chat_times: Vec::new() }
    }
}

/// Both players' clocks. Only the side to move's clock runs, and only once both sides
/// have made their first move.
struct Clock {
    tc: TimeControl,
    left: [Duration; 2],
    /// When the running clock (the side to move's) last started.
    since: Option<Instant>,
}

impl Clock {
    fn new(tc: TimeControl) -> Self {
        Clock { tc, left: [Duration::from_secs(tc.base_secs as u64); 2], since: None }
    }

    /// Time `color` has left at `now` (their clock runs if they are `to_move`).
    fn left_at(&self, color: Color, to_move: Color, now: Instant) -> Duration {
        let left = self.left[color.index()];
        match self.since {
            Some(t) if color == to_move => left.saturating_sub(now.duration_since(t)),
            _ => left,
        }
    }

    /// Stops the running clock, charging the time used so far.
    fn stop(&mut self, to_move: Color, now: Instant) {
        self.left[to_move.index()] = self.left_at(to_move, to_move, now);
        self.since = None;
    }

    fn view(&self, to_move: Color, now: Instant) -> ClockView {
        ClockView {
            remaining_ms: Color::ALL.map(|c| self.left_at(c, to_move, now).as_millis() as u64),
            running: self.since.map(|_| to_move),
        }
    }
}

struct Room {
    code: String,
    setup: NetSetup,
    time_control: Option<TimeControl>,
    /// Indexed by colour in the current game (they swap on a rematch).
    seats: [Option<Seat>; 2],
    /// Present once both seats are filled.
    pos: Option<Position>,
    moves: Vec<String>,
    /// Who made each move (a Demonic double move gives one side two in a row).
    movers: Vec<Color>,
    result: Option<NetResult>,
    game_no: u32,
    clock: Option<Clock>,
    draw_offer: Option<Color>,
    takeback_offer: Option<Color>,
    undo_no: u32,
    chat: Vec<ChatLine>,
    /// When the last connection left (None while someone is connected).
    idle_since: Option<Instant>,
}

impl Room {
    fn to_move(&self) -> Color {
        self.pos.as_ref().map_or(Color::White, Position::side_to_move)
    }

    fn clock_view(&self, now: Instant) -> Option<ClockView> {
        self.clock.as_ref().map(|c| c.view(self.to_move(), now))
    }

    fn view(&self, you: Color, now: Instant) -> RoomView {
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
            time_control: self.time_control,
            clock: self.clock_view(now),
            draw_offer: self.draw_offer,
            chat: self.chat.clone(),
            takeback_offer: self.takeback_offer,
            undo_no: self.undo_no,
        }
    }

    /// A `Room` snapshot for every connected player.
    fn broadcast_views(&self, now: Instant, out: &mut Outbox) {
        for color in Color::ALL {
            if let Some(conn) = self.conn(color) {
                out.push((conn, ServerMsg::Room(self.view(color, now))));
            }
        }
    }

    /// The same message to every connected player.
    fn broadcast(&self, msg: ServerMsg, out: &mut Outbox) {
        for color in Color::ALL {
            if let Some(conn) = self.conn(color) {
                out.push((conn, msg.clone()));
            }
        }
    }

    fn conn(&self, color: Color) -> Option<ConnId> {
        self.seats[color.index()].as_ref().and_then(|s| s.conn)
    }

    fn in_progress(&self) -> bool {
        self.pos.is_some() && self.result.is_none()
    }

    /// Sets up a fresh game for the current seats.
    fn start_game(&mut self) -> Result<(), String> {
        let [Some(w), Some(b)] = &self.seats else { return Err("waiting for an opponent".into()) };
        let rules = engine::variants::matchup_by_name(&w.army, &b.army, self.setup.to_setup())?;
        self.pos = Some(rules.start_position());
        self.moves.clear();
        self.movers.clear();
        self.result = None;
        self.draw_offer = None;
        self.takeback_offer = None;
        self.undo_no = 0;
        self.clock = self.time_control.map(Clock::new);
        self.game_no += 1;
        for s in self.seats.iter_mut().flatten() {
            s.rematch = false;
        }
        Ok(())
    }

    /// Ends the game, stopping the clocks.
    fn finish(&mut self, result: NetResult, now: Instant) {
        let to_move = self.to_move();
        if let Some(c) = self.clock.as_mut() {
            c.stop(to_move, now);
        }
        self.draw_offer = None;
        self.takeback_offer = None;
        self.result = Some(result);
    }

    /// How many plies `who`'s takeback undoes: the opponent's reply (if any) and then
    /// `who`'s own last turn (a double move counts as one turn). 0 if `who` hasn't moved.
    fn takeback_plies(&self, who: Color) -> usize {
        let mut i = self.movers.len();
        while i > 0 && self.movers[i - 1] != who {
            i -= 1;
        }
        let theirs = self.movers.len() - i;
        let mut mine = 0;
        while i > 0 && self.movers[i - 1] == who {
            i -= 1;
            mine += 1;
        }
        if mine == 0 { 0 } else { theirs + mine }
    }

    /// Undoes `who`'s last turn (and the reply to it), keeping the clocks' used time.
    fn take_back(&mut self, who: Color, now: Instant) {
        let n = self.takeback_plies(who);
        let to_move = self.to_move();
        let Some(pos) = self.pos.as_mut() else { return };
        for _ in 0..n {
            pos.unmake_move();
        }
        self.moves.truncate(self.moves.len() - n);
        self.movers.truncate(self.movers.len() - n);
        self.takeback_offer = None;
        self.draw_offer = None;
        self.undo_no += 1;
        if let Some(c) = self.clock.as_mut() {
            c.stop(to_move, now);
            if self.moves.len() >= 2 {
                c.since = Some(now);
            }
        }
    }

    /// Has the side to move run out of time? If so, ends the game.
    fn check_flag(&mut self, now: Instant) -> bool {
        if !self.in_progress() {
            return false;
        }
        let to_move = self.to_move();
        let Some(c) = self.clock.as_ref() else { return false };
        if c.since.is_none() || !c.left_at(to_move, to_move, now).is_zero() {
            return false;
        }
        // A lone king can't win on time.
        let pos = self.pos.as_ref().expect("in progress");
        let rules = pos.rules();
        let opponent_can_win = pos.pieces().any(|(_, p)| p.color != to_move && !rules.piece(p.kind).def.royal);
        self.finish(NetResult::timeout(to_move, opponent_can_win), now);
        true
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

    fn seat_of(&self, conn: ConnId) -> Option<(String, Color)> {
        self.seated.get(&conn).cloned()
    }

    /// The sender's room and colour, or an error to send back.
    fn room_of(&mut self, conn: ConnId) -> Result<(&mut Room, Color), Outbox> {
        let Some((code, color)) = self.seat_of(conn) else { return Err(error(conn, "You are not in a room.")) };
        match self.rooms.get_mut(&code) {
            Some(room) => Ok((room, color)),
            None => Err(error(conn, "That room has closed.")),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn create(
        &mut self,
        conn: ConnId,
        version: &str,
        army: &str,
        pref: ColorPref,
        setup: NetSetup,
        time_control: Option<TimeControl>,
        now: Instant,
    ) -> Outbox {
        if let Err(e) = check_version(version).and_then(|_| check_army(army)) {
            return error(conn, e);
        }
        if let NetSetup::Chess960 { index } = setup
            && index >= 960
        {
            return error(conn, "Chess960 positions are numbered 0 to 959.");
        }
        if let Some(tc) = time_control
            && (tc.base_secs == 0 || tc.base_secs > MAX_BASE_SECS || tc.increment_secs > MAX_INCREMENT_SECS)
        {
            return error(conn, "That time control isn't supported.");
        }
        if self.rooms.len() >= MAX_ROOMS {
            return error(conn, "The server is full right now. Please try again later.");
        }
        let mut out = self.leave(conn, now);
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
            time_control,
            seats: [None, None],
            pos: None,
            moves: Vec::new(),
            movers: Vec::new(),
            result: None,
            game_no: 0,
            clock: None,
            draw_offer: None,
            takeback_offer: None,
            undo_no: 0,
            chat: Vec::new(),
            idle_since: None,
        };
        room.seats[color.index()] = Some(Seat::new(token.clone(), army, conn));
        out.push((conn, ServerMsg::Welcome { code: code.clone(), token, you: color }));
        out.push((conn, ServerMsg::Room(room.view(color, now))));
        self.seated.insert(conn, (code.clone(), color));
        self.rooms.insert(code, room);
        out
    }

    pub fn join(&mut self, conn: ConnId, version: &str, code: &str, army: &str, token: Option<&str>, now: Instant) -> Outbox {
        if let Err(e) = check_version(version) {
            return error(conn, e);
        }
        let code = session::net::clean_code(code);
        if !self.rooms.contains_key(&code) {
            return error(conn, format!("There is no room {code}. It may have expired; ask for a new link."));
        }
        // Leaving a different room first (joining the same room again is a reconnect).
        let mut out = match self.seated.get(&conn) {
            Some((c, _)) if *c != code => self.leave(conn, now),
            _ => Vec::new(),
        };
        let room = self.rooms.get_mut(&code).expect("checked above");
        // A clock may have run out while nobody was looking.
        room.check_flag(now);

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
            out.push((conn, ServerMsg::Room(room.view(color, now))));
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
        room.seats[color.index()] = Some(Seat::new(token.clone(), army, conn));
        room.idle_since = None;
        if let Err(e) = room.start_game() {
            room.seats[color.index()] = None;
            out.extend(error(conn, e));
            return out;
        }
        self.seated.insert(conn, (code.clone(), color));
        out.push((conn, ServerMsg::Welcome { code, token, you: color }));
        room.broadcast_views(now, &mut out);
        out
    }

    pub fn play(&mut self, conn: ConnId, ply: u32, uci: &str, now: Instant) -> Outbox {
        let (room, color) = match self.room_of(conn) {
            Ok(r) => r,
            Err(e) => return e,
        };
        let resync = |room: &Room, msg: &str| {
            vec![(conn, ServerMsg::Error { message: msg.into() }), (conn, ServerMsg::Room(room.view(color, now)))]
        };
        if room.pos.is_none() {
            return resync(room, "The game hasn't started yet.");
        }
        if room.check_flag(now) {
            let mut out = Vec::new();
            room.broadcast_views(now, &mut out);
            return out;
        }
        if room.result.is_some() {
            return resync(room, "The game is over.");
        }
        let pos = room.pos.as_mut().expect("checked above");
        if ply as usize != room.moves.len() || pos.side_to_move() != color {
            return resync(room, "It's not your turn.");
        }
        let Some(m) = pos.parse_uci(uci) else { return resync(room, "That move isn't legal.") };
        pos.make_move(m);
        room.moves.push(uci.to_string());
        room.movers.push(color);
        // Any move answers open offers (a move instead of accepting declines them).
        room.draw_offer = None;
        room.takeback_offer = None;
        let to_move = pos.side_to_move();
        let outcome = pos.outcome();
        if let Some(c) = room.clock.as_mut() {
            c.stop(color, now);
            // The increment comes once per turn (not after the first half of a double move).
            if !m.double {
                c.left[color.index()] += Duration::from_secs(c.tc.increment_secs as u64);
            }
            // Clocks start once both sides have made a move.
            if outcome.is_none() && room.moves.len() >= 2 {
                c.since = Some(now);
            }
        }
        let mut out = Vec::new();
        room.broadcast(ServerMsg::Moved { ply, uci: uci.to_string(), clock: room.clock.as_ref().map(|c| c.view(to_move, now)) }, &mut out);
        if let Some(o) = outcome {
            room.finish(NetResult::from_outcome(o), now);
            room.broadcast_views(now, &mut out);
        }
        out
    }

    pub fn resign(&mut self, conn: ConnId, now: Instant) -> Outbox {
        let (room, color) = match self.room_of(conn) {
            Ok(r) => r,
            Err(e) => return e,
        };
        if !room.in_progress() {
            return Vec::new();
        }
        room.finish(NetResult::resignation(color), now);
        let mut out = Vec::new();
        room.broadcast_views(now, &mut out);
        out
    }

    /// Offers a draw, or accepts the opponent's open offer.
    pub fn offer_draw(&mut self, conn: ConnId, now: Instant) -> Outbox {
        let (room, color) = match self.room_of(conn) {
            Ok(r) => r,
            Err(e) => return e,
        };
        if room.check_flag(now) || !room.in_progress() {
            let mut out = Vec::new();
            room.broadcast_views(now, &mut out);
            return out;
        }
        match room.draw_offer {
            Some(c) if c == color.opposite() => room.finish(NetResult::draw_agreed(), now),
            _ => room.draw_offer = Some(color),
        }
        let mut out = Vec::new();
        room.broadcast_views(now, &mut out);
        out
    }

    pub fn decline_draw(&mut self, conn: ConnId, now: Instant) -> Outbox {
        let (room, color) = match self.room_of(conn) {
            Ok(r) => r,
            Err(e) => return e,
        };
        if room.draw_offer != Some(color.opposite()) {
            return Vec::new();
        }
        room.draw_offer = None;
        let mut out = Vec::new();
        room.broadcast_views(now, &mut out);
        out
    }

    /// Asks to take back your last move, or accepts the opponent's open request.
    pub fn takeback(&mut self, conn: ConnId, now: Instant) -> Outbox {
        let (room, color) = match self.room_of(conn) {
            Ok(r) => r,
            Err(e) => return e,
        };
        if room.check_flag(now) || !room.in_progress() {
            let mut out = Vec::new();
            room.broadcast_views(now, &mut out);
            return out;
        }
        match room.takeback_offer {
            Some(c) if c == color.opposite() => room.take_back(c, now),
            Some(_) => return Vec::new(),
            None => {
                if room.takeback_plies(color) == 0 {
                    return error(conn, "You haven't made a move yet.");
                }
                room.takeback_offer = Some(color);
            }
        }
        let mut out = Vec::new();
        room.broadcast_views(now, &mut out);
        out
    }

    pub fn decline_takeback(&mut self, conn: ConnId, now: Instant) -> Outbox {
        let (room, color) = match self.room_of(conn) {
            Ok(r) => r,
            Err(e) => return e,
        };
        if room.takeback_offer != Some(color.opposite()) {
            return Vec::new();
        }
        room.takeback_offer = None;
        let mut out = Vec::new();
        room.broadcast_views(now, &mut out);
        out
    }

    pub fn chat(&mut self, conn: ConnId, text: &str, now: Instant) -> Outbox {
        let (room, color) = match self.room_of(conn) {
            Ok(r) => r,
            Err(e) => return e,
        };
        let Some(text) = clean_chat(text) else { return Vec::new() };
        let Some(seat) = room.seats[color.index()].as_mut() else { return Vec::new() };
        seat.chat_times.retain(|t| now.duration_since(*t) < CHAT_WINDOW);
        if seat.chat_times.len() >= CHAT_BURST {
            return error(conn, "Slow down a little: too many messages.");
        }
        seat.chat_times.push(now);
        let line = ChatLine { from: color, text };
        room.chat.push(line.clone());
        if room.chat.len() > CHAT_HISTORY {
            room.chat.remove(0);
        }
        let mut out = Vec::new();
        room.broadcast(ServerMsg::Chat(line), &mut out);
        out
    }

    pub fn rematch(&mut self, conn: ConnId, now: Instant) -> Outbox {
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
        room.broadcast_views(now, &mut out);
        out
    }

    /// Leaves the room for good: an unfinished game counts as resigned and the seat is freed
    /// only if the game never started.
    pub fn leave(&mut self, conn: ConnId, now: Instant) -> Outbox {
        let Some((code, color)) = self.seated.remove(&conn) else { return Vec::new() };
        let Some(room) = self.rooms.get_mut(&code) else { return Vec::new() };
        if room.in_progress() {
            room.finish(NetResult::resignation(color), now);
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
        room.broadcast_views(now, &mut out);
        if room.seats.iter().flatten().all(|s| s.conn.is_none()) {
            room.idle_since = Some(now);
        }
        out
    }

    /// The connection dropped (it may come back with its token). The clocks keep running.
    pub fn disconnect(&mut self, conn: ConnId, now: Instant) -> Outbox {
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
            room.idle_since = Some(now);
        }
        out
    }

    /// Ends games whose clock has run out. Call a few times a second.
    pub fn tick(&mut self, now: Instant) -> Outbox {
        let mut out = Vec::new();
        for room in self.rooms.values_mut() {
            if room.check_flag(now) {
                room.broadcast_views(now, &mut out);
            }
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

    /// Room with player 1 (White, `a`) and player 2 (Black, `b`), started at `t0`.
    fn game(l: &mut Lobby, a: &str, b: &str, tc: Option<TimeControl>, t0: Instant) -> String {
        let (code, _, _) = welcome(&l.create(1, V, a, ColorPref::White, NetSetup::Standard, tc, t0), 1);
        l.join(2, V, &code, b, None, t0);
        code
    }

    #[test]
    fn create_join_play_and_relay() {
        let mut l = Lobby::default();
        let t = Instant::now();
        let out = l.create(1, V, "Robotic", ColorPref::White, NetSetup::Standard, None, t);
        let (code, _, you) = welcome(&out, 1);
        assert_eq!(you, Color::White);
        assert!(!last_view(&out, 1).started());

        let out = l.join(2, V, &code.to_lowercase(), "Necrotic", None, t);
        assert_eq!(welcome(&out, 2).2, Color::Black);
        let host_view = last_view(&out, 1);
        assert!(host_view.started());
        assert_eq!(host_view.armies, [Some("Robotic".to_string()), Some("Necrotic".to_string())]);

        // Black can't move first; White can.
        assert!(has_error(&l.play(2, 0, "e7e5", t), 2));
        let out = l.play(1, 0, "e2e4", t);
        assert!(out.iter().any(|(c, m)| *c == 2 && *m == ServerMsg::Moved { ply: 0, uci: "e2e4".into(), clock: None }));
        // Wrong ply or illegal move: error plus resync.
        assert!(has_error(&l.play(2, 0, "e7e5", t), 2));
        let out = l.play(2, 1, "e7e9", t);
        assert!(has_error(&out, 2) && last_view(&out, 2).moves == ["e2e4"]);
        assert!(!has_error(&l.play(2, 1, "e7e5", t), 2));
    }

    #[test]
    fn third_player_is_turned_away_and_codes_expire() {
        let mut l = Lobby::default();
        let t = Instant::now();
        let (code, _, _) = welcome(&l.create(1, V, "Classic", ColorPref::Random, NetSetup::Standard, None, t), 1);
        l.join(2, V, &code, "Classic", None, t);
        assert!(has_error(&l.join(3, V, &code, "Classic", None, t), 3));
        assert!(has_error(&l.join(3, V, "NOPE1", "Classic", None, t), 3));
        assert!(has_error(&l.join(3, "0.0.0-old", &code, "Classic", None, t), 3), "version mismatch");
    }

    #[test]
    fn reconnect_with_token_keeps_the_seat() {
        let mut l = Lobby::default();
        let t = Instant::now();
        let (code, token, white) = welcome(&l.create(1, V, "Angelic", ColorPref::White, NetSetup::Standard, None, t), 1);
        l.join(2, V, &code, "Demonic", None, t);
        l.play(1, 0, "e2e3", t);
        let out = l.disconnect(1, t);
        assert!(out.contains(&(2, ServerMsg::Opponent { connected: false })));
        let out = l.join(7, V, &code, "ignored", Some(&token), t);
        assert_eq!(welcome(&out, 7).2, white);
        assert_eq!(last_view(&out, 7).moves, ["e2e3"]);
        assert!(out.contains(&(2, ServerMsg::Opponent { connected: true })));
        // The new connection can keep playing.
        assert!(!has_error(&l.play(2, 1, "e7e5", t), 2));
        assert!(!has_error(&l.play(7, 2, "d2d3", t), 7));
    }

    #[test]
    fn resign_then_rematch_swaps_colours() {
        let mut l = Lobby::default();
        let t = Instant::now();
        let (code, _, _) = welcome(&l.create(1, V, "Geologic", ColorPref::White, NetSetup::Chess960 { index: 100 }, None, t), 1);
        l.join(2, V, &code, "Classic", None, t);
        let out = l.resign(2, t);
        let v = last_view(&out, 1);
        assert_eq!(v.result.as_ref().unwrap().winner, Some(Color::White));
        let out = l.rematch(1, t);
        assert_eq!(last_view(&out, 2).rematch, [true, false]);
        let out = l.rematch(2, t);
        let v1 = last_view(&out, 1);
        assert_eq!(v1.you, Color::Black, "colours swap");
        assert_eq!(v1.armies, [Some("Classic".to_string()), Some("Geologic".to_string())], "armies follow players");
        assert!(v1.result.is_none() && v1.moves.is_empty() && v1.game_no == 2);
        // Player 2 is White now and moves first.
        assert!(!has_error(&l.play(2, 0, "e2e4", t), 2));
    }

    #[test]
    fn checkmate_ends_the_game() {
        let mut l = Lobby::default();
        let t = Instant::now();
        game(&mut l, "Classic", "Classic", None, t);
        let mut out = Vec::new();
        for (i, (conn, m)) in [(1, "f2f3"), (2, "e7e5"), (1, "g2g4"), (2, "d8h4")].into_iter().enumerate() {
            out = l.play(conn, i as u32, m, t);
        }
        let v = last_view(&out, 1);
        assert_eq!(v.result, Some(NetResult { winner: Some(Color::Black), reason: "checkmate".into() }));
        assert!(has_error(&l.play(1, 4, "a2a3", t), 1));
    }

    #[test]
    fn leaving_forfeits_and_empty_rooms_close() {
        let mut l = Lobby::default();
        let t = Instant::now();
        let (code, _, _) = welcome(&l.create(1, V, "Classic", ColorPref::White, NetSetup::Standard, None, t), 1);
        l.leave(1, t);
        assert_eq!(l.room_count(), 0, "a room nobody joined closes when its host leaves");

        let (code2, _, _) = welcome(&l.create(1, V, "Classic", ColorPref::White, NetSetup::Standard, None, t), 1);
        assert_ne!(code, code2);
        l.join(2, V, &code2, "Necrotic", None, t);
        let out = l.leave(1, t);
        assert_eq!(last_view(&out, 2).result.unwrap().winner, Some(Color::Black));
        l.disconnect(2, t);
        l.sweep(t + IDLE_TIMEOUT + Duration::from_secs(1));
        assert_eq!(l.room_count(), 0);
    }

    #[test]
    fn clocks_start_after_both_first_moves_and_add_increments() {
        let mut l = Lobby::default();
        let t0 = Instant::now();
        let s = Duration::from_secs;
        game(&mut l, "Classic", "Classic", Some(TimeControl::new(1, 2)), t0);
        // First moves don't cost time.
        l.play(1, 0, "e2e4", t0 + s(20));
        let out = l.play(2, 1, "e7e5", t0 + s(40));
        let clock = |out: &Outbox| {
            out.iter()
                .find_map(|(c, m)| match m {
                    ServerMsg::Moved { clock, .. } if *c == 1 => clock.clone(),
                    _ => None,
                })
                .unwrap()
        };
        let c = clock(&out);
        assert_eq!(c.remaining_ms, [62_000, 62_000], "60 s each plus one increment");
        assert_eq!(c.running, Some(Color::White));
        // White now spends 10 s: 62 - 10 + 2 = 54.
        let c = clock(&l.play(1, 2, "g1f3", t0 + s(50)));
        assert_eq!(c.remaining_ms, [54_000, 62_000]);
        assert_eq!(c.running, Some(Color::Black));
    }

    #[test]
    fn running_out_of_time_loses() {
        let mut l = Lobby::default();
        let t0 = Instant::now();
        let s = Duration::from_secs;
        game(&mut l, "Classic", "Classic", Some(TimeControl::new(1, 0)), t0);
        l.play(1, 0, "e2e4", t0);
        l.play(2, 1, "e7e5", t0);
        assert!(l.tick(t0 + s(59)).is_empty(), "still time left");
        let out = l.tick(t0 + s(61));
        let r = last_view(&out, 2).result.unwrap();
        assert_eq!(r.winner, Some(Color::Black));
        assert_eq!(r.reason, "White ran out of time");
        // A late move doesn't count.
        assert!(has_error(&l.play(1, 2, "g1f3", t0 + s(62)), 1));
    }

    #[test]
    fn timeout_against_a_bare_king_is_a_draw() {
        let mut l = Lobby::default();
        let t0 = Instant::now();
        game(&mut l, "Classic", "Classic", Some(TimeControl::new(1, 0)), t0);
        let room = l.rooms.values_mut().next().unwrap();
        let rules = std::sync::Arc::clone(room.pos.as_ref().unwrap().rules());
        room.pos = Some(Position::from_fen(rules, "4k3/8/8/8/8/8/8/QQQQK3 w - - 0 1").unwrap());
        room.moves = vec!["a".into(), "b".into()];
        room.clock.as_mut().unwrap().since = Some(t0);
        let out = l.tick(t0 + Duration::from_secs(61));
        assert_eq!(last_view(&out, 1).result.unwrap().winner, None);
    }

    #[test]
    fn draw_offers_accept_decline_and_lapse() {
        let mut l = Lobby::default();
        let t = Instant::now();
        game(&mut l, "Classic", "Robotic", None, t);
        let out = l.offer_draw(1, t);
        assert_eq!(last_view(&out, 2).draw_offer, Some(Color::White));
        // Declined.
        assert_eq!(last_view(&l.decline_draw(2, t), 1).draw_offer, None);
        // Offered again, then lapses when the opponent moves instead... (White offers, White
        // can't decline their own offer; a move clears it.)
        l.offer_draw(1, t);
        assert!(l.decline_draw(1, t).is_empty(), "can't decline your own offer");
        l.play(1, 0, "e2e4", t);
        let out = l.offer_draw(2, t);
        assert_eq!(last_view(&out, 1).draw_offer, Some(Color::Black), "the old offer lapsed");
        // Accepted by offering back.
        let out = l.offer_draw(1, t);
        let r = last_view(&out, 2).result.unwrap();
        assert_eq!((r.winner, r.reason.as_str()), (None, "agreement"));
    }

    #[test]
    fn chat_is_relayed_kept_and_rate_limited() {
        let mut l = Lobby::default();
        let t = Instant::now();
        let code = game(&mut l, "Classic", "Classic", None, t);
        let out = l.chat(1, "  good luck!  ", t);
        assert!(out.contains(&(2, ServerMsg::Chat(ChatLine { from: Color::White, text: "good luck!".into() }))));
        assert!(l.chat(1, "   ", t).is_empty(), "blank messages are dropped");
        for _ in 0..4 {
            l.chat(1, "spam", t);
        }
        assert!(has_error(&l.chat(1, "spam", t), 1), "rate limited");
        assert!(!has_error(&l.chat(1, "later", t + CHAT_WINDOW), 1));
        // A reconnect gets the history.
        let token = {
            let room = l.rooms.get(&code).unwrap();
            room.seats[1].as_ref().unwrap().token.clone()
        };
        let v = last_view(&l.join(9, V, &code, "x", Some(&token), t), 9);
        assert_eq!(v.chat.first().unwrap().text, "good luck!");
    }

    #[test]
    fn takebacks_undo_your_turn_and_the_reply() {
        let mut l = Lobby::default();
        let t = Instant::now();
        game(&mut l, "Classic", "Classic", Some(TimeControl::new(5, 0)), t);
        assert!(has_error(&l.takeback(1, t), 1), "nothing to take back yet");
        l.play(1, 0, "e2e4", t);
        l.play(2, 1, "e7e5", t);
        l.play(1, 2, "g1f3", t);
        // Black asks after White replied: Black's e7e5 and White's Nf3 both go.
        let out = l.takeback(2, t);
        assert_eq!(last_view(&out, 1).takeback_offer, Some(Color::Black));
        // Declined, asked again, accepted.
        assert_eq!(last_view(&l.decline_takeback(1, t), 2).takeback_offer, None);
        l.takeback(2, t);
        let out = l.takeback(1, t);
        let v = last_view(&out, 2);
        assert_eq!(v.moves, ["e2e4"]);
        assert_eq!((v.undo_no, v.takeback_offer), (1, None));
        // Black is to move again and can play something else.
        assert!(!has_error(&l.play(2, 1, "c7c5", t), 2));
        // A request lapses when the opponent moves instead.
        l.takeback(2, t);
        let out = l.play(1, 2, "d2d4", t);
        assert!(!has_error(&out, 1));
        assert_eq!(l.rooms.values().next().unwrap().takeback_offer, None);
    }

    #[test]
    fn takeback_counts_a_double_move_as_one_turn() {
        let mut l = Lobby::default();
        let t = Instant::now();
        game(&mut l, "Demonic", "Classic", None, t);
        // White (Demonic) double-moved, then Black replied.
        let room = l.rooms.values_mut().next().unwrap();
        room.movers = vec![Color::White, Color::White, Color::Black];
        assert_eq!(room.takeback_plies(Color::White), 3, "Black's reply plus both halves");
        assert_eq!(room.takeback_plies(Color::Black), 1);
        room.movers = vec![Color::White, Color::White];
        assert_eq!(room.takeback_plies(Color::Black), 0, "Black hasn't moved");
    }

    #[test]
    fn client_messages_parse() {
        let m = ClientMsg::from_json(r#"{"type":"move","ply":0,"uci":"e2e4"}"#).unwrap();
        assert_eq!(m, ClientMsg::Move { ply: 0, uci: "e2e4".into() });
        let m = ClientMsg::from_json(r#"{"type":"offer_draw"}"#).unwrap();
        assert_eq!(m, ClientMsg::OfferDraw);
    }
}
