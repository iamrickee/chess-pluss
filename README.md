# chess-pluss

A variant-agnostic chess engine in Rust. Pieces, armies and rules are **data**, not code, so the same
search engine can play standard chess, Chess960, or games with invented pieces where two completely
different armies face each other.

> **Status:** alpha (v0.1). Six armies, balanced by CPU tournaments. Play the computer, a friend on
> the same device, or a friend online, in the browser or on desktop.

## Why

Most chess engines are tuned to one game. chess-pluss is built around a different goal: asymmetric
"classes." Each side brings its own army, with pieces that move their own way and, eventually, their
own win conditions. The search (alpha-beta, transposition table, quiescence) never needs to know
which game it is playing.

## Features

- **Data-driven pieces.** Every piece is built from movement primitives: leaps, rides with optional
  min/max distance, move-only or capture-only modes, and rank conditions. The standard chess army
  contains no special-case code; even pawns and castling are expressed as data.
- **Asymmetric armies.** White and Black each have their own piece set, resolved from FEN by letter
  case. Boards can be any size up to 16×16.
- **Chess960 castling, generalised** to any board width (standard castling is just one case).
- **Verified move generation.** Matches published [perft](https://www.chessprogramming.org/Perft)
  counts exactly across the standard and Chess960 test suites.
- **Generic search:** iterative deepening, alpha-beta, transposition table, quiescence search, check
  extensions, killer moves, and CPU difficulty levels 1–6.
- **Per-matchup opening books.** A plain-text book of mainstream openings for Classic vs Classic
  (`crates/engine/books/classic.txt`). Books are tied to an exact matchup, so they never fire in
  Chess960 or games with custom armies.
- **Frontend-agnostic.** The engine has zero dependencies. A small session layer exposes a
  `view / play / update` API that any frontend can drive: 2D, 3D, mobile, web or a network server.

## Quick start

Requires a recent stable Rust toolchain (edition 2024).

```sh
# Play on the 2D test board
cargo run -p gui-egui --release

# Run the test suite
cargo test --workspace

# Deep perft verification (~21M nodes, a couple of seconds in release)
cargo test --release -p engine -- --ignored

# CPU-vs-CPU round robin between all armies (win-rate table for balancing)
cargo run -p tournament --release -- --games 20 --ms 50
```

### In the browser

The same app runs on the web via WebAssembly, with the CPU in a Web Worker so the page stays
responsive.

```sh
rustup target add wasm32-unknown-unknown
cargo install --locked trunk

# from the repo root
trunk serve --release      # then open http://127.0.0.1:8080
trunk build --release      # static site in dist/, host anywhere
```

Tap a piece and then its destination, or drag it. The start menu picks your army, your opponent
(computer at six levels, a friend on the same device, or a friend online) and Chess960. The layout
adapts to phones (stacked) and wide screens (side panel). Developer tools (FEN, pausing the CPU,
search stats) are under the move list.

### Online rooms

Online play needs the room server, which also serves the web build:

```sh
trunk build --release                 # web build into dist/
cargo run -p server --release         # http://localhost:3000, rooms on /ws
```

For development with live reload, run the server and `trunk serve` side by side: `Trunk.toml`
forwards the page's `/ws` connection to the server on port 3000.

One player creates a room and sends the invite link (`…/?room=CODE`); the other opens it, picks an
army and joins. The server checks every move with the engine, so clients can't cheat or drift
apart. Seats survive dropped connections and page reloads (a token in local storage reclaims the
seat). Rematches swap colours. The host picks a clock from a bullet / blitz / rapid / classical grid (1+0 up to 30+20); the server keeps time
and flags a player who runs out (a draw if the opponent has only a king). Players can offer and accept draws, ask for takebacks,
and chat (short messages, rate limited, kept in the room for reconnects; either player can mute). A client
whose rules version differs from the server's is told to reload, so a balance
patch never mixes rule sets in one game.

## Architecture

```
assets/pieces/  SVG piece templates, one folder per army.
crates/
├── engine/    Rules, board, move generation, search, evaluation, perft. No dependencies.
├── session/   Frontend-agnostic game controller: players, CPU threads, undo, events.
├── sprites/     Piece art: SVG templates + per-army palettes, rasterised on demand or exported to PNG.
├── gui-egui/    Minimal 2D test frontend (egui / eframe), native and web.
├── tournament/  CPU-vs-CPU round robin between armies, for balancing.
├── cpu-worker/  Web Worker that runs CPU searches in the browser.
└── server/      Online rooms over WebSocket (axum); also serves the web build.
```

The online protocol (`session::net`) is plain JSON shared by the browser client and the server:
`create` / `join` / `move` / `resign` / `rematch` up, `welcome` / `room` / `moved` / `opponent` down.
Rooms live in memory, so a server restart ends games in progress.

CPU searches go through a pluggable `CpuBackend`: a native thread on desktop, a Web Worker in the
browser. Jobs are plain serialisable data (`SearchRequest`: ruleset spec + start FEN + moves), so
the same mechanism can later run searches on a server.

Frontends only talk to `session::Game`:

```rust
let rules = engine::variants::standard();
let mut game = Game::new(&rules, [PlayerKind::Human, PlayerKind::Cpu { level: 4 }]);

let view = game.view();                  // snapshot of the board to render
let moves = game.moves_between(from, to); // resolve a click or drag to legal moves
game.play(moves[0])?;                    // submit a human move
for event in game.update() { /* ... */ } // call every frame; never blocks
```

Because the core crates are plain Rust with no UI or platform code, they can be wrapped for other
targets: a C ABI `cdylib` for Unity or desktop, a static library for iOS, a shared library for
Android, or WebAssembly.

## Defining pieces

Pieces are built with a small builder API. Here is the standard knight, plus an invented piece:

```rust
use engine::rules::*;
use MoveMode::*;

// Jumps in an L-shape.
let knight = PieceDef::new("Knight", 'N', 320).leaper(symmetric(1, 2), Both);

// Invented: slides up to 3 squares orthogonally, and captures only by jumping diagonally.
let lancer = PieceDef::new("Lancer", 'L', 400)
    .limited_rider(orthogonal(), 3, MoveOnly)
    .leaper(diagonal(), CaptureOnly);
```

An `Army` groups pieces with its win conditions. A `RulesetSpec` puts two armies on a board with a
starting FEN and rule options (royal-check legality, draw rules).

## Piece art

Each piece is one SVG template in `assets/pieces/<army>/<SYMBOL>.svg`. Templates use `{{fill}}`,
`{{stroke}}` and `{{accent}}` placeholders, and each army supplies a palette for both sides. One
drawing therefore serves both colours, and every army shares the same base, stroke weight and
proportions while keeping its own accent.

```sh
# Export PNG sprites and a contact sheet (e.g. for Unity or mobile frontends)
cargo run -p sprites --bin export-sprites --release -- target/sprites 256
```

Pieces without art fall back to a lettered token, so new pieces are playable before they're drawn.

## Deploying

The `Dockerfile` builds the web app and the server into one small image that listens on `$PORT`
(default 8080 in the image):

```sh
docker build -t chess-pluss .
docker run -p 8080:8080 chess-pluss      # http://localhost:8080
```

On **DigitalOcean App Platform**: create an app from the GitHub repo; it detects the Dockerfile.
Set the HTTP port to 8080 and the health check path to `/healthz`. WebSockets work out of the box.
Keep it to **one instance**: rooms are held in memory, so two instances would split players between
them. The smallest plan is plenty for a lot of concurrent games (moves are tiny and the CPU runs in
each player's browser).

On a **Droplet** (any Linux box with Docker): `deploy/` has a Compose file that runs the server
behind Caddy, which fetches and renews the HTTPS certificate itself. Point your domain's DNS at the
machine, open ports 80 and 443, then:

```sh
git clone https://github.com/iamrickee/chess-pluss.git && cd chess-pluss/deploy
echo "DOMAIN=play.example.com" > .env
docker compose up -d --build        # first build takes a while
```

To update: `git pull && docker compose up -d --build` (a restart ends games in progress).

## Roadmap

- [x] Generic, data-driven move generation (perft-verified)
- [x] Standard chess and Chess960
- [x] Alpha-beta search with CPU difficulty levels
- [x] Frontend-agnostic session layer and 2D test GUI
- [x] First custom army: **Angelic** (sliders hop one of their own pieces if they can land behind it; range 4 squares; pawns have no double step)
- [x] **Robotic** (rooks wrap around the side edges and can capture across them; everything else moves normally; pawns self-destruct when they capture)
- [x] **Geologic** (short-range armoured golems: hits demote pieces to pawns and bounce the attacker back; pawns capture straight ahead as well as diagonally)
- [x] **Necrotic** (captured pieces rise again as pawns on their file's second rank, destroying any enemy piece there (Geologic armour only cracks); sliders reach 4 squares)
- [x] **Demonic** (once per game, turn the king upside down and move twice; sliders reach 3 squares; pawns never promote)
- [x] CPU-vs-CPU tournament runner
- [x] Balance the armies from tournament results (first pass, v0.1)
- [x] Mobile-friendly web UI (start menu, tap or drag, responsive layout)
- [x] Online rooms with invite links, reconnects and rematches
- [x] Clocks, draw offers, takebacks and chat in online rooms
- [ ] Matchmaking, accounts and friends lists
- [ ] Alternative win conditions (reach a zone, capture all, ...)
- [ ] Auto-estimated piece values and self-play tuning per matchup
- [ ] Armies defined in config files (no recompile)
- [ ] FFI layer for Unity / mobile


## License

Copyright © 2026 Ricky Goldman. All rights reserved.

The source is public so it can be read and reviewed, but no license is granted to copy, modify,
distribute or use it in other projects. If you're interested in using any of it, please get in
touch through GitHub.
