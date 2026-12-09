# Chess Pluss

[![CI](https://github.com/iamrickee/chess-pluss/actions/workflows/ci.yml/badge.svg)](https://github.com/iamrickee/chess-pluss/actions/workflows/ci.yml)

**Chess where every army plays by its own rules.** Pick one of six armies (angels that fly over
their own ranks, robots whose rooks wrap around the board, armoured golems, demons that steal a
turn, the undead that rise again) and play it against the computer, a friend on the same device,
or a friend online. It runs in the browser, so there is nothing to install.

### ▶ [Play the alpha at alpha.chess-pluss.com](https://alpha.chess-pluss.com)

Works on phones and desktops. New players can start with the built-in tutorial, which walks
through each army's rules on a live board.

<p align="center">
  <img src="docs/screenshots/game.png" alt="Angelic vs Necrotic: the selected Angelic bishop can fly over its own knight to capture on h5, or over its own pawn towards a6" width="640">
  &nbsp;
  <img src="docs/screenshots/menu.png" alt="Start menu with the six armies" width="250">
</p>

> **Status:** alpha (v0.2). All six armies are playable and balanced by CPU-vs-CPU tournaments.
> Feedback on balance, bugs and confusing rules is very welcome.

## The armies

| Army | Idea | Rules |
|---|---|---|
| 👑 **Classic** | Standard chess | Normal pieces and moves. The only army that can castle and capture en passant. |
| 😇 **Angelic** | Fliers that soar over their own ranks | Queen, rooks and bishops can fly over one of their own pieces (if the square behind it is empty) and keep going. Reach of 4 squares. Pawns have no double step. |
| 🤖 **Robotic** | Machines on a conveyor belt | Rooks wrap around the side edge (a ↔ h) and can capture across it. Pawns self-destruct when they capture, taking the target with them. |
| 🪨 **Geologic** | Slow, armoured golems | Capturing a Geologic piece only cracks it into a pawn, and the attacker bounces back. Short range (2 squares). Pawns also capture straight ahead. |
| 😈 **Demonic** | One stolen turn | Once per game, make two moves in a row. Queen, rooks and bishops reach 3 squares. Pawns never promote. |
| 💀 **Necrotic** | The dead rise again | A captured queen, rook, bishop or knight rises as a pawn on its file's second rank, destroying any enemy piece standing there. Reach of 4 squares. |

Any army can face any other, including itself, and every matchup also works in Chess960.

## Ways to play

- **Against the computer:** six difficulty levels, from Novice to Expert. The engine runs in a Web
  Worker, so the page stays responsive while it thinks.
- **Online with a friend:** create a room and send the invite link. Rooms have clocks (bullet to
  classical), draw offers, takebacks, rematches and chat. Seats survive dropped connections and
  page reloads.
- **Same device:** pass the phone or share the screen.

## How it's built

Chess Pluss is a Rust workspace. The core idea is that **pieces, armies and rules are data, not
code**, so one search engine plays all of them without knowing which game it is playing.

- **Data-driven move generation.** Every piece is built from movement primitives (leaps, rides with
  min/max distance, move-only or capture-only modes, rank conditions). Even standard pawns and
  castling are expressed as data. Verified against published
  [perft](https://www.chessprogramming.org/Perft) counts for standard chess and Chess960.
- **Army abilities as engine rules.** Flying, edge wrapping, armour that cracks and bounces,
  self-destructing pawns, stolen turns and respawning pieces are all handled in move generation
  and make/unmake, so the search, the legality checks and the online server all agree on them.
- **Generic search:** iterative deepening, alpha-beta, transposition table, quiescence search, check
  extensions, killer moves, and per-matchup opening books.
- **Balanced by simulation.** A tournament runner plays CPU-vs-CPU round robins between all armies
  and reports win rates per matchup; the rules were tuned from those numbers.
- **One codebase, every platform.** The engine has no dependencies and no UI code. A session layer
  exposes a small `view / play / update` API that the egui frontend drives natively and in
  WebAssembly, and that the online server uses to validate every move.
- **Authoritative online play.** An axum WebSocket server checks each move with the same engine,
  keeps the clocks and holds rooms in memory. A client whose rules version differs from the
  server's is told to reload, so a balance patch never mixes rule sets in one game.

```
assets/pieces/   SVG piece templates, one folder per army.
crates/
├── engine/      Rules, board, move generation, search, evaluation, perft. No dependencies.
├── session/     Frontend-agnostic game controller: players, CPU, undo, online protocol.
├── sprites/     Piece art: SVG templates + per-army palettes, rasterised on demand.
├── gui-egui/    The game's frontend (egui / eframe), native and web.
├── cpu-worker/  Web Worker that runs CPU searches in the browser.
├── server/      Online rooms over WebSocket (axum); also serves the web build.
└── tournament/  CPU-vs-CPU round robin between armies, for balancing.
```

Frontends only talk to `session::Game`:

```rust
let rules = engine::variants::standard();
let mut game = Game::new(&rules, [PlayerKind::Human, PlayerKind::Cpu { level: 4 }]);

let view = game.view();                   // snapshot of the board to render
let moves = game.moves_between(from, to); // resolve a click or drag to legal moves
game.play(moves[0])?;                     // submit a human move
for event in game.update() { /* ... */ }  // call every frame; never blocks
```

Pieces are defined with a small builder API:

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

Piece art is one SVG template per piece with `{{fill}}`, `{{stroke}}` and `{{accent}}`
placeholders, so a single drawing serves both colours and every army shares the same proportions.

## Running it yourself

Requires a recent stable Rust toolchain (edition 2024).

```sh
cargo run -p gui-egui --release        # desktop app
cargo test --workspace                 # test suite
cargo test --release -p engine -- --ignored   # deep perft verification

# CPU-vs-CPU round robin between all armies (win-rate table)
cargo run -p tournament --release -- --games 20 --ms 50
```

In the browser:

```sh
rustup target add wasm32-unknown-unknown
cargo install --locked trunk
trunk serve --release                  # http://127.0.0.1:8080
```

Online rooms need the server, which also serves the web build:

```sh
trunk build --release                  # web build into dist/
cargo run -p server --release          # http://localhost:3000, rooms on /ws
```

For live reload, run the server and `trunk serve` side by side; `Trunk.toml` forwards `/ws` to the
server on port 3000.

## Deploying

The `Dockerfile` builds the web app and the server into one small image (with build caching, so
updates rebuild quickly):

```sh
docker build -t chess-pluss .
docker run -p 8080:8080 chess-pluss    # http://localhost:8080
```

Run **one instance**: rooms live in memory, so a restart ends games in progress and two instances
would split players. For a Linux server behind Apache or nginx with HTTPS, and for running several
copies (alpha, beta, ...) side by side, see [deploy/README.md](deploy/README.md).

## Roadmap

- [x] Generic, data-driven move generation (perft-verified)
- [x] Standard chess and Chess960
- [x] Alpha-beta search with six CPU levels
- [x] Six asymmetric armies, balanced by CPU tournaments
- [x] Mobile-friendly web app with a tutorial
- [x] Online rooms: invite links, reconnects, rematches, clocks, draw offers, takebacks, chat
- [ ] Matchmaking, accounts and friends lists
- [ ] Auto-estimated piece values and self-play tuning per matchup
- [ ] Armies defined in config files (no recompile)
- [ ] Native mobile and Unity frontends via an FFI layer

## License

Copyright © 2026 Ricky Goldman. All rights reserved.

The source is public so it can be read and reviewed, but no license is granted to copy, modify,
distribute or use it in other projects. If you're interested in using any of it, please get in
touch through GitHub.
