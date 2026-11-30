//! Tutorial: a series of small boards, each showing one mechanic. The player can try
//! moves on every board; Reset puts it back, Back/Next move between steps.

use eframe::egui::{self, RichText, Vec2};
use engine::Sq;
use engine::variants::{self, Setup};
use session::{Game, PlayerKind};

use crate::board::{self, BoardOptions, BoardUi, SpriteCache};
use crate::{ACCENT, MUTED, card, primary_button_sized};

pub struct Step {
    /// Section the step belongs to (an army name, or "Basics").
    pub section: &'static str,
    pub title: &'static str,
    pub text: &'static str,
    /// White's and Black's armies.
    pub armies: [&'static str; 2],
    pub fen: &'static str,
    /// Piece selected when the step opens, so its moves show straight away.
    pub select: Option<&'static str>,
    /// Squares outlined to draw the eye.
    pub marks: &'static [&'static str],
    /// The move the text suggests (checked by the tests).
    #[cfg_attr(not(test), allow(dead_code))]
    pub try_move: Option<&'static str>,
}

pub const STEPS: &[Step] = &[
    Step {
        section: "Basics",
        title: "Pick an army",
        text: "Each side brings its own army. Every army starts on the usual squares, but its pieces have their own rules. You still win by checkmate.\n\nTap a piece to see where it can go, then tap a dot (or drag the piece). Try a move on any board; Reset puts it back.",
        armies: ["Classic", "Classic"],
        fen: "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
        select: Some("g1"),
        marks: &[],
        try_move: Some("g1f3"),
    },
    Step {
        section: "Classic",
        title: "Castling",
        text: "Classic is ordinary chess. It is the only army that can castle: drop the king on the rook (or two squares over) to castle.",
        armies: ["Classic", "Classic"],
        fen: "4k3/8/8/8/8/8/8/R3K2R w KQ - 0 1",
        select: Some("e1"),
        marks: &["a1", "h1"],
        try_move: None,
    },
    Step {
        section: "Classic",
        title: "En passant",
        text: "Classic pawns can also capture en passant. Black's pawn just stepped two squares, past your pawn: take it as if it had moved one.",
        armies: ["Classic", "Classic"],
        fen: "4k3/8/8/3pP3/8/8/8/4K3 w - d6 0 2",
        select: Some("e5"),
        marks: &["d6"],
        try_move: Some("e5d6"),
    },
    Step {
        section: "Angelic",
        title: "Flying over friends",
        text: "Angelic queens, rooks and bishops can fly over one of their own pieces, as long as the square right behind it is empty. They then keep going, and can capture.\n\nThe rook flies over its pawn and can take the rook on a5.",
        armies: ["Angelic", "Classic"],
        fen: "4k3/8/8/r7/8/8/P7/R3K3 w - - 0 1",
        select: Some("a1"),
        marks: &["a5"],
        try_move: Some("a1a5"),
    },
    Step {
        section: "Angelic",
        title: "Short wings",
        text: "In exchange, those pieces reach at most 4 squares, and enemy pieces block them as usual. Angelic pawns have no double first step.",
        armies: ["Angelic", "Classic"],
        fen: "4k3/8/p7/8/R7/8/8/4K3 w - - 0 1",
        select: Some("a4"),
        marks: &["e4", "a6"],
        try_move: Some("a4e4"),
    },
    Step {
        section: "Robotic",
        title: "The conveyor belt",
        text: "Robotic rooks wrap around the side edge: off the h-file and back on at the a-file (and the other way). They can capture right across the edge.\n\nThe rook goes round to take the knight on a4.",
        armies: ["Robotic", "Classic"],
        fen: "4k3/8/8/8/n4PR1/8/8/4K3 w - - 0 1",
        select: Some("g4"),
        marks: &["a4"],
        try_move: Some("g4a4"),
    },
    Step {
        section: "Robotic",
        title: "Self-destructing pawns",
        text: "Robotic pawns self-destruct when they capture: the pawn and its victim both leave the board. So a capture onto the last rank never promotes, but a plain push still does.\n\nTake the knight on d5 and watch both go.",
        armies: ["Robotic", "Classic"],
        fen: "4k3/8/8/3n4/4P3/8/8/4K3 w - - 0 1",
        select: Some("e4"),
        marks: &["d5"],
        try_move: Some("e4d5"),
    },
    Step {
        section: "Geologic",
        title: "Armour",
        text: "Black is Geologic here. Capturing a Geologic queen, rook, bishop or knight only cracks it into a pawn, and the attacker bounces back to the square before it.\n\nTake the rook on a5 and watch where your rook ends up.",
        armies: ["Classic", "Geologic"],
        fen: "4k3/8/8/r7/8/8/8/R3K3 w - - 0 1",
        select: Some("a1"),
        marks: &["a5"],
        try_move: Some("a1a5"),
    },
    Step {
        section: "Geologic",
        title: "Jumpers stay put",
        text: "A piece that jumps, like a knight, strikes from where it stands: the target cracks and the knight doesn't move.",
        armies: ["Classic", "Geologic"],
        fen: "4k3/8/8/3n4/8/2N5/8/4K3 w - - 0 1",
        select: Some("c3"),
        marks: &["d5"],
        try_move: Some("c3d5"),
    },
    Step {
        section: "Geologic",
        title: "Hit them from behind",
        text: "Kings crack armour too, but stay where they are. The cracked pawn captures forward, so a king can only crack a Geologic piece beside or behind it, never one it faces.

Your king can't touch the knight on e5, but it can crack the one on e3.",
        armies: ["Classic", "Geologic"],
        fen: "k7/8/8/4n3/4K3/4n3/8/8 w - - 0 1",
        select: Some("e4"),
        marks: &["e3"],
        try_move: Some("e4e3"),
    },
    Step {
        section: "Geologic",
        title: "Slow golems",
        text: "Geologic queens, rooks and bishops move up to 2 squares. Knights jump exactly 2 squares diagonally, over anything. Knights and bishops start in each other's places.",
        armies: ["Geologic", "Classic"],
        fen: "4k3/8/8/8/3Q4/8/8/2N1K3 w - - 0 1",
        select: Some("d4"),
        marks: &[],
        try_move: Some("d4f6"),
    },
    Step {
        section: "Geologic",
        title: "Geologic pawns",
        text: "Geologic pawns step one square (no double step) and capture straight ahead as well as diagonally.",
        armies: ["Geologic", "Classic"],
        fen: "4k3/8/8/2ppp3/3P4/8/8/4K3 w - - 0 1",
        select: Some("d4"),
        marks: &["c5", "d5", "e5"],
        try_move: Some("d4d5"),
    },
    Step {
        section: "Demonic",
        title: "The stolen turn",
        text: "Once per game, a Demonic player can steal a turn and move twice in a row. Not while in check, and the first move can't give check (the second may).\n\nTap \"Steal\" (next to your name in a game), move the queen to c5, then take the rook on c8.",
        armies: ["Demonic", "Classic"],
        fen: "2r1k3/8/8/8/8/8/2Q5/4K3 w - - 0 1",
        select: None,
        marks: &["c5", "c8"],
        try_move: None,
    },
    Step {
        section: "Demonic",
        title: "Demonic limits",
        text: "Demonic queens, rooks and bishops reach at most 3 squares, and Demonic pawns never promote.",
        armies: ["Demonic", "Classic"],
        fen: "4k3/8/8/8/3Q4/8/8/4K3 w - - 0 1",
        select: Some("d4"),
        marks: &[],
        try_move: Some("d4g7"),
    },
    Step {
        section: "Necrotic",
        title: "The dead rise",
        text: "White is Necrotic here and you play Black. When a Necrotic queen, rook, bishop or knight is captured, a Necrotic pawn rises on that file's second rank, if the square is empty.\n\nTake the knight and watch e2.",
        armies: ["Necrotic", "Classic"],
        fen: "4k3/8/8/3p4/4N3/8/8/K7 b - - 0 1",
        select: Some("d5"),
        marks: &["e2"],
        try_move: Some("d5e4"),
    },
    Step {
        section: "Necrotic",
        title: "Crushed by the dead",
        text: "If an enemy piece is standing where the pawn rises, it is destroyed. (A capture that would destroy your own king isn't allowed.) If a Necrotic piece is there, nothing rises.

Your bishop is on e2. Take the knight anyway and watch.",
        armies: ["Necrotic", "Classic"],
        fen: "4k3/8/8/3p4/4N3/8/4b3/K7 b - - 0 1",
        select: Some("d5"),
        marks: &["e2"],
        try_move: Some("d5e4"),
    },
    Step {
        section: "Necrotic",
        title: "Necrotic reach",
        text: "Necrotic queens, rooks and bishops reach at most 4 squares. Everything else moves as in ordinary chess, and Necrotic pawns promote as usual.",
        armies: ["Necrotic", "Classic"],
        fen: "4k3/8/8/8/8/8/8/R3K3 w - - 0 1",
        select: Some("a1"),
        marks: &["a5"],
        try_move: Some("a1a5"),
    },
];

/// Sections in order, for the jump buttons.
fn sections() -> Vec<&'static str> {
    let mut v: Vec<&'static str> = Vec::new();
    for s in STEPS {
        if !v.contains(&s.section) {
            v.push(s.section);
        }
    }
    v
}

pub struct Tutorial {
    step: usize,
    game: Game,
    board: BoardUi,
}

pub enum TutorialAction {
    None,
    Close,
}

fn build(step: &Step) -> (Game, BoardUi) {
    let rules = variants::matchup_by_name(step.armies[0], step.armies[1], Setup::Standard).expect("tutorial armies exist");
    let game = Game::from_fen(&rules, step.fen, [PlayerKind::Human; 2]).expect("tutorial FENs are valid");
    let mut board = BoardUi::default();
    board.selected = step.select.and_then(|s| rules.parse_square(s));
    (game, board)
}

impl Tutorial {
    pub fn new() -> Self {
        let (game, board) = build(&STEPS[0]);
        Tutorial { step: 0, game, board }
    }

    fn go(&mut self, step: usize) {
        self.step = step.min(STEPS.len() - 1);
        (self.game, self.board) = build(&STEPS[self.step]);
    }

    fn marks(&self) -> Vec<Sq> {
        let mut marks: Vec<Sq> = STEPS[self.step].marks.iter().filter_map(|s| self.game.rules().parse_square(s)).collect();
        // A turned-over king (double move armed) gets a gold frame, as in a game.
        if self.game.king_armed() {
            marks.extend(self.game.position().royal_squares(self.game.side_to_move()));
        }
        marks
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, sprites: &mut SpriteCache, use_sprites: bool, peek: bool) -> TutorialAction {
        let mut action = TutorialAction::None;
        let avail = ui.available_size();
        let landscape = avail.x >= 720.0 && avail.x > avail.y * 1.15;

        ui.horizontal(|ui| {
            if ui.add(egui::Button::new("\u{2190} Menu").min_size(Vec2::new(0.0, 34.0))).clicked() {
                action = TutorialAction::Close;
            }
            ui.label(RichText::new(format!("Tutorial  {}/{}", self.step + 1, STEPS.len())).color(MUTED));
        });
        // Jump straight to an army.
        let current = STEPS[self.step].section;
        let mut jump = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().button_padding = Vec2::new(5.0, 4.0);
            ui.spacing_mut().item_spacing.x = 4.0;
            for name in sections() {
                // Icons only, to keep the row short on phones (the step card names the army).
                if crate::army_button(ui, sprites, name, current == name, Vec2::new(0.0, 38.0), 31.0, false).clicked() {
                    jump = STEPS.iter().position(|s| s.section == name);
                }
            }
        });
        if let Some(i) = jump {
            self.go(i);
        }
        ui.add_space(4.0);

        let avail = ui.available_size();
        if landscape {
            let side_w = (avail.x * 0.4).clamp(280.0, 420.0);
            let board_w = avail.x - side_w - 16.0;
            let size = board_w.min(avail.y - 8.0).max(160.0);
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(Vec2::new(board_w, avail.y), egui::Layout::top_down(egui::Align::Center), |ui| {
                    self.board_ui(ui, size, sprites, use_sprites, peek);
                });
                ui.add_space(8.0);
                ui.allocate_ui_with_layout(Vec2::new(side_w, avail.y), egui::Layout::top_down(egui::Align::Min), |ui| {
                    egui::ScrollArea::vertical().id_salt("tutorial-side").auto_shrink(false).show(ui, |ui| self.text_ui(ui));
                });
            });
        } else {
            let size = avail.x.min(avail.y - 190.0).max(160.0);
            ui.vertical_centered(|ui| self.board_ui(ui, size, sprites, use_sprites, peek));
            ui.add_space(6.0);
            egui::ScrollArea::vertical().id_salt("tutorial-portrait").auto_shrink(false).show(ui, |ui| self.text_ui(ui));
        }
        action
    }

    fn board_ui(&mut self, ui: &mut egui::Ui, size: f32, sprites: &mut SpriteCache, use_sprites: bool, peek: bool) {
        let opts = BoardOptions { flipped: false, interactive: self.game.outcome().is_none(), use_sprites, marks: self.marks(), peek };
        if let Some(candidates) = board::show(ui, &self.game, &mut self.board, sprites, size, &opts) {
            // Promotions just take the first choice (a queen) here.
            self.board.clear();
            let _ = self.game.play(candidates[0]);
        }
    }

    fn text_ui(&mut self, ui: &mut egui::Ui) {
        // Navigation first, so it stays on screen on phones however long the text is.
        self.nav_ui(ui);
        ui.add_space(8.0);
        let step = &STEPS[self.step];
        card(ui, |ui| {
            ui.label(RichText::new(step.section).small().color(ACCENT));
            ui.label(RichText::new(step.title).strong().size(20.0));
            ui.add(egui::Label::new(step.text).wrap());
            // The Demonic double move needs its button here too.
            if self.game.can_turn_king() || self.game.king_armed() {
                ui.add_space(4.0);
                let armed = self.game.king_armed();
                ui.horizontal(|ui| {
                    if ui.add(egui::Button::selectable(armed, "Steal").min_size(Vec2::new(0.0, 32.0)).corner_radius(12)).clicked() {
                        self.game.turn_king(!armed);
                        self.board.clear();
                    }
                    if armed {
                        ui.label(RichText::new("Turn stolen: make two moves.").color(ACCENT));
                    }
                });
            } else if self.game.in_double_move() {
                ui.label(RichText::new("Second move of the double move.").color(ACCENT));
            }
        });
    }

    fn nav_ui(&mut self, ui: &mut egui::Ui) {
        let gap = 8.0;
        let w = ((ui.available_width() - 2.0 * gap) / 3.0).max(60.0);
        let size = Vec2::new(w, 44.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            if ui.add_enabled(self.step > 0, egui::Button::new("Back").min_size(size)).clicked() {
                self.go(self.step - 1);
            }
            if ui.add(egui::Button::new("Reset").min_size(size)).clicked() {
                self.go(self.step);
            }
            let last = self.step + 1 == STEPS.len();
            if primary_button_sized(ui, if last { "Start over" } else { "Next" }, size).clicked() {
                self.go(if last { 0 } else { self.step + 1 });
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::MoveFlag;

    fn board_fen(g: &Game) -> String {
        g.fen().split(' ').next().unwrap().to_string()
    }

    fn play(g: &mut Game, uci: &str) {
        let m = g.find_uci(uci).unwrap_or_else(|| panic!("{uci} not legal in {}", g.fen()));
        g.play(m).unwrap();
    }

    #[test]
    fn every_step_builds_and_its_suggested_move_is_legal() {
        for (i, step) in STEPS.iter().enumerate() {
            let (mut game, board) = build(step);
            if let Some(sel) = board.selected {
                assert!(!game.legal_moves_from(sel).is_empty(), "step {i} ({}): selected piece has no moves", step.title);
            }
            for m in step.marks {
                assert!(game.rules().parse_square(m).is_some(), "step {i}: bad mark {m}");
            }
            if let Some(uci) = step.try_move {
                play(&mut game, uci);
            }
        }
    }

    fn step(title: &str) -> Game {
        build(STEPS.iter().find(|s| s.title == title).unwrap()).0
    }

    #[test]
    fn the_steps_show_what_they_say() {
        let g = step("Castling");
        let e1 = g.rules().parse_square("e1").unwrap();
        assert_eq!(g.legal_moves_from(e1).iter().filter(|m| matches!(m.flag, MoveFlag::Castle { .. })).count(), 2);

        let mut g = step("En passant");
        play(&mut g, "e5d6");
        assert_eq!(board_fen(&g), "4k3/8/3P4/8/8/8/8/4K3");

        let mut g = step("The conveyor belt");
        play(&mut g, "g4a4");
        assert_eq!(board_fen(&g), "4k3/8/8/8/R4P2/8/8/4K3");

        let mut g = step("Self-destructing pawns");
        play(&mut g, "e4d5");
        assert_eq!(board_fen(&g), "4k3/8/8/8/8/8/8/4K3", "pawn and knight both gone");

        let mut g = step("Armour");
        play(&mut g, "a1a5");
        assert_eq!(board_fen(&g), "4k3/8/8/p7/R7/8/8/4K3", "rook bounces to a4, a5 cracks");

        let mut g = step("Jumpers stay put");
        play(&mut g, "c3d5");
        assert_eq!(board_fen(&g), "4k3/8/8/3p4/8/2N5/8/4K3");

        let mut g = step("Hit them from behind");
        assert!(g.find_uci("e4e5").is_none());
        play(&mut g, "e4e3");
        assert_eq!(board_fen(&g), "k7/8/8/4n3/4K3/4p3/8/8");

        let g = step("Short wings");
        let a4 = g.rules().parse_square("a4").unwrap();
        let reach: Vec<String> = g.legal_moves_from(a4).iter().map(|&m| g.position().move_uci(m)).collect();
        assert!(reach.contains(&"a4e4".into()) && !reach.contains(&"a4f4".into()) && !reach.contains(&"a4a7".into()));

        let mut g = step("Geologic pawns");
        for uci in ["d4c5", "d4d5", "d4e5"] {
            assert!(g.find_uci(uci).is_some(), "{uci}");
        }
        play(&mut g, "d4d5");

        let mut g = step("The stolen turn");
        assert!(g.can_turn_king());
        g.turn_king(true);
        let c2 = g.rules().parse_square("c2").unwrap();
        let c5 = g.rules().parse_square("c5").unwrap();
        let first = g.moves_between(c2, c5);
        assert_eq!(first.len(), 1);
        g.play(first[0]).unwrap();
        assert!(g.in_double_move());
        assert_eq!(g.side_to_move(), engine::Color::White, "still White's turn");
        play(&mut g, "c5c8");
        assert_eq!(board_fen(&g), "2Q1k3/8/8/8/8/8/8/4K3");

        let mut g = step("The dead rise");
        play(&mut g, "d5e4");
        assert_eq!(board_fen(&g), "4k3/8/8/8/4p3/8/4P3/K7", "a Necrotic pawn rises on e2");

        let mut g = step("Crushed by the dead");
        play(&mut g, "d5e4");
        assert_eq!(board_fen(&g), "4k3/8/8/8/4p3/8/4P3/K7", "the black bishop on e2 is crushed");

        let g = step("Necrotic reach");
        let a1 = g.rules().parse_square("a1").unwrap();
        let reach: Vec<String> = g.legal_moves_from(a1).iter().map(|&m| g.position().move_uci(m)).collect();
        assert!(reach.contains(&"a1a5".into()) && !reach.contains(&"a1a6".into()));
    }
}
