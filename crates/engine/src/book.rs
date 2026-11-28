//! Opening books, one per matchup.
//!
//! A book is written as plain-text move lines (see `books/classic.txt`) and compiled
//! into a map from position hash to weighted candidate moves. Each book declares the
//! [`Matchup`] it was written for, and [`book_for`] only returns a book whose matchup
//! matches the game exactly. Positions outside the book (Chess960 starts, custom
//! armies, unusual moves) simply miss, and the engine searches as normal.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use crate::position::Position;
use crate::rng::Rng;
use crate::rules::Ruleset;
use crate::types::Move;
use crate::variants;

/// Identifies which games a book is valid for: board size plus each army's name
/// and piece symbols (so a renamed or reshuffled army never reuses a book).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Matchup {
    pub width: u8,
    pub height: u8,
    pub armies: [(String, Vec<char>); 2],
}

impl Matchup {
    pub fn of(rules: &Ruleset) -> Self {
        let army = |i: usize| {
            let a = &rules.spec.armies[i];
            (a.name.clone(), a.pieces.iter().map(|p| p.symbol).collect())
        };
        Matchup { width: rules.width(), height: rules.height(), armies: [army(0), army(1)] }
    }
}

#[derive(Debug)]
pub struct Book {
    pub name: String,
    pub matchup: Matchup,
    entries: HashMap<u64, Vec<(Move, u32)>>,
}

impl Book {
    /// Builds a book from move lines played from `start_fen`. Lines are whitespace-separated
    /// UCI moves; `#` starts a comment. Any illegal move is an error naming its line.
    pub fn from_lines(name: &str, rules: &Arc<Ruleset>, start_fen: &str, text: &str) -> Result<Book, String> {
        let mut entries: HashMap<u64, Vec<(Move, u32)>> = HashMap::new();
        let start = Position::from_fen(Arc::clone(rules), start_fen)?;
        for (i, raw) in text.lines().enumerate() {
            let line = raw.split('#').next().unwrap_or("");
            let mut pos = start.clone();
            for uci in line.split_whitespace() {
                let m = pos
                    .parse_uci(uci)
                    .ok_or_else(|| format!("{name} book, line {}: illegal move '{uci}'", i + 1))?;
                let moves = entries.entry(pos.hash()).or_default();
                match moves.iter_mut().find(|(bm, _)| *bm == m) {
                    Some((_, w)) => *w += 1,
                    None => moves.push((m, 1)),
                }
                pos.make_move(m);
            }
        }
        Ok(Book { name: name.to_string(), matchup: Matchup::of(rules), entries })
    }

    /// Number of distinct positions covered.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Book moves for this position with their weights (empty if out of book).
    pub fn moves(&self, pos: &Position) -> &[(Move, u32)] {
        self.entries.get(&pos.hash()).map_or(&[], |v| v.as_slice())
    }

    /// Picks a legal book move, weighted by popularity. `None` when out of book.
    pub fn pick(&self, pos: &mut Position, rng: &mut Rng) -> Option<Move> {
        if Matchup::of(pos.rules()) != self.matchup {
            return None;
        }
        let legal = pos.legal_moves();
        let candidates: Vec<(Move, u32)> =
            self.moves(pos).iter().copied().filter(|(m, _)| legal.contains(m)).collect();
        let total: u32 = candidates.iter().map(|(_, w)| w).sum();
        if total == 0 {
            return None;
        }
        let mut roll = rng.range(0, total as i32 - 1) as u32;
        for (m, w) in candidates {
            if roll < w {
                return Some(m);
            }
            roll -= w;
        }
        None
    }
}

/// The book for this game's matchup, if one exists. Add new matchups here.
pub fn book_for(rules: &Ruleset) -> Option<&'static Book> {
    static CLASSIC: OnceLock<Book> = OnceLock::new();
    let classic = CLASSIC.get_or_init(|| {
        let rules = variants::standard();
        Book::from_lines("Classic", &rules, variants::STANDARD_FEN, include_str!("../books/classic.txt"))
            .expect("classic book is valid (checked by tests)")
    });
    (Matchup::of(rules) == classic.matchup).then_some(classic)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::RulesetSpec;

    fn uci_moves(book: &Book, pos: &Position) -> Vec<String> {
        let mut v: Vec<String> = book.moves(pos).iter().map(|(m, _)| pos.move_uci(*m)).collect();
        v.sort();
        v
    }

    #[test]
    fn classic_book_loads_and_every_line_is_legal() {
        let book = book_for(&variants::standard()).expect("classic book exists");
        assert!(book.len() > 300, "only {} positions", book.len());
    }

    #[test]
    fn sensible_first_moves_and_replies() {
        let rules = variants::standard();
        let book = book_for(&rules).unwrap();
        let mut pos = rules.start_position();
        assert_eq!(uci_moves(book, &pos), ["c2c4", "d2d4", "e2e4", "g1f3"]);

        let e4 = pos.parse_uci("e2e4").unwrap();
        pos.make_move(e4);
        assert_eq!(uci_moves(book, &pos), ["c7c5", "c7c6", "d7d5", "d7d6", "e7e5", "e7e6"]);
    }

    #[test]
    fn pick_follows_weights_and_stays_legal() {
        let rules = variants::standard();
        let book = book_for(&rules).unwrap();
        let mut pos = rules.start_position();
        let mut rng = Rng::new(1);
        let mut e4 = 0;
        for _ in 0..1000 {
            let m = book.pick(&mut pos, &mut rng).unwrap();
            if pos.move_uci(m) == "e2e4" {
                e4 += 1;
            }
        }
        // e4 starts about half the lines, so it should be the most common choice.
        assert!((350..700).contains(&e4), "e4 picked {e4}/1000 times");
    }

    #[test]
    fn never_used_outside_its_matchup() {
        // Chess960 shares the armies, but its start positions are not in the book.
        for i in [0u16, 100, 959] {
            let rules = variants::chess960(i);
            let book = book_for(&rules).expect("same matchup");
            let mut pos = rules.start_position();
            assert_eq!(book.pick(&mut pos, &mut Rng::new(3)), None, "960 #{i}");
        }
        // A different army gets no book at all, even with identical pieces.
        let mut other = variants::classic_army();
        other.name = "Imposters".into();
        let spec = RulesetSpec {
            armies: [variants::classic_army(), other],
            ..variants::standard().spec.clone()
        };
        let rules = Ruleset::new(spec).unwrap();
        assert!(book_for(&rules).is_none());
    }

    #[test]
    fn illegal_lines_are_rejected_with_line_number() {
        let rules = variants::standard();
        let err = Book::from_lines("t", &rules, variants::STANDARD_FEN, "e2e4 e7e5\ne2e5").unwrap_err();
        assert!(err.contains("line 2"), "{err}");
    }
}
