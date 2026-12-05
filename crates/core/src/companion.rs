//! Compagna di gioco: commenti contestuali basati su regole e sulla valutazione di Stockfish (nessun LLM).
//! Qui si decide *cosa* dire (classe della mossa, cambi di situazione, apertura); il testo, nel tono scelto,
//! sta nei file di localizzazione.

use crate::analysis::{classify, win_pct, Class};
use crate::error::Result;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

/// Valutazione dal punto di vista dell'utente. `mate`: matto in N mosse (>0 a favore dell'utente).
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Eval { pub cp: Option<i32>, pub mate: Option<i32> }

impl Eval {
    fn as_cp(&self) -> i32 {
        match (self.mate, self.cp) {
            (Some(m), _) if m > 0 => 100_000 - m,
            (Some(m), _) => -100_000 - m,
            (None, Some(c)) => c,
            _ => 0,
        }
    }
    fn win(&self) -> f64 { win_pct(self.as_cp()) }
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Comment {
    /// best | good | inaccuracy | mistake | blunder
    pub class: &'static str,
    /// 0..=2: quale variante di testo usare (varia per non ripetersi).
    pub variant: u8,
    /// Cambio di situazione: winning | losing | equal | mating | mated (assente se invariata).
    pub status: Option<&'static str>,
    /// Matto annunciato (n mosse), a favore (+) o contro (−).
    pub mate: Option<i32>,
    /// Calo di probabilità di vittoria per l'utente, in punti percentuali.
    pub loss_pp: f64,
}

fn bucket(e: &Eval) -> &'static str {
    match e.mate { Some(m) if m > 0 => return "mating", Some(_) => return "mated", None => {} }
    let w = e.win();
    if w >= 75.0 { "winning" } else if w <= 25.0 { "losing" } else { "equal" }
}

fn class_name(c: Class) -> &'static str {
    match c { Class::Best => "best", Class::Good => "good", Class::Inaccuracy => "inaccuracy", Class::Mistake => "mistake", Class::Blunder => "blunder" }
}

/// Commenta la mossa dell'utente. `prev` = valutazione prima della mossa (se nota), `now` = dopo.
pub fn comment(prev: Option<Eval>, now: Eval, seed: u64) -> Comment {
    let loss = prev.map(|p| (p.win() - now.win()).max(0.0)).unwrap_or(0.0);
    let class = class_name(classify(loss));
    let b = bucket(&now);
    let status = match prev { Some(p) if bucket(&p) == b => None, Some(_) => Some(b), None => if b == "equal" { None } else { Some(b) } };
    let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (seed >> 17);
    x ^= x << 13; x ^= x >> 7; x ^= x << 17;
    Comment { class, variant: (x % 3) as u8, status, mate: now.mate.filter(|m| m.abs() <= 8), loss_pp: (loss * 10.0).round() / 10.0 }
}

/// Nome dell'apertura se la sequenza di mosse coincide esattamente con una linea del database.
pub fn opening_name(conn: &Connection, moves: &[String]) -> Result<Option<(String, String)>> {
    if moves.is_empty() || moves.len() > 40 { return Ok(None); }
    let uci = moves.join(" ");
    let r = conn.query_row("SELECT eco, name FROM openings WHERE uci = ?1 ORDER BY id LIMIT 1", [&uci], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)));
    match r { Ok(v) => Ok(Some(v)), Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None), Err(e) => Err(e.into()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    const fn cp(c: i32) -> Eval { Eval { cp: Some(c), mate: None } }

    #[test]
    fn classes_follow_win_probability_drop() {
        assert_eq!(comment(Some(cp(30)), cp(25), 1).class, "best");
        assert_eq!(comment(Some(cp(0)), cp(-300), 1).class, "mistake");
    }

    #[test]
    fn blunder_into_mate_is_a_blunder_and_status_changes() {
        let c = comment(Some(cp(100)), Eval { cp: None, mate: Some(-3) }, 7);
        assert_eq!(c.class, "blunder");
        assert_eq!(c.status, Some("mated"));
        assert_eq!(c.mate, Some(-3));
    }

    #[test]
    fn status_only_reported_on_change() {
        assert_eq!(comment(Some(cp(0)), cp(20), 1).status, None);
        assert_eq!(comment(Some(cp(0)), cp(600), 1).status, Some("winning"));
        assert_eq!(comment(Some(cp(600)), cp(650), 1).status, None);
        assert_eq!(comment(Some(cp(600)), cp(-50), 1).status, Some("equal"));
        assert_eq!(comment(None, cp(0), 1).status, None);
        assert_eq!(comment(None, cp(-700), 1).status, Some("losing"));
    }

    #[test]
    fn improving_never_counts_as_loss_and_variants_vary() {
        let c = comment(Some(cp(-200)), cp(100), 3);
        assert_eq!((c.class, c.loss_pp), ("best", 0.0));
        let v: std::collections::HashSet<u8> = (0..40).map(|s| comment(Some(cp(0)), cp(0), s).variant).collect();
        assert_eq!(v.len(), 3);
        assert!(v.iter().all(|x| *x < 3));
    }

    #[test]
    fn opening_lookup_needs_an_exact_line() {
        let c = crate::db::open_in_memory().unwrap();
        c.execute("INSERT INTO openings(id,eco,name,pgn,uci) VALUES (1,'C20','King''s Pawn Game','1. e4 e5','e2e4 e7e5')", []).unwrap();
        let m = |s: &str| s.split(' ').map(String::from).collect::<Vec<_>>();
        assert_eq!(opening_name(&c, &m("e2e4 e7e5")).unwrap(), Some(("C20".into(), "King's Pawn Game".into())));
        assert_eq!(opening_name(&c, &m("e2e4")).unwrap(), None);
        assert_eq!(opening_name(&c, &[]).unwrap(), None);
    }
}
