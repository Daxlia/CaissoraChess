//! Analisi di una partita: valutazioni del motore per ogni posizione → qualità di ogni mossa,
//! momenti decisivi, precisione. Le funzioni sono pure (il motore viene pilotato dal livello superiore).

use crate::chess::Board;
use crate::error::Result;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Chiave di cache: stessa partita, stesso tempo per posizione, stesso motore.
pub fn cache_key(start_fen: &str, moves: &[String], movetime_ms: u64, engine: &str) -> String {
    let mut h = Sha256::new();
    for p in [start_fen, &moves.join(" "), &movetime_ms.to_string(), engine] { h.update(p.as_bytes()); h.update([0]); }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

pub fn cache_get(conn: &Connection, key: &str, positions: usize) -> Option<Vec<PlyEval>> {
    let d: String = conn.query_row("SELECT data FROM analysis_cache WHERE key = ?1", [key], |r| r.get(0)).ok()?;
    serde_json::from_str::<Vec<PlyEval>>(&d).ok().filter(|v| v.len() == positions)
}

pub fn cache_put(conn: &Connection, key: &str, evals: &[PlyEval]) -> Result<()> {
    conn.execute("INSERT OR REPLACE INTO analysis_cache(key, data) VALUES (?1, ?2)", rusqlite::params![key, serde_json::to_string(evals).map_err(|e| crate::error::Error::Data(e.to_string()))?])?;
    Ok(())
}

/// Valutazione di una posizione dal punto di vista del BIANCO.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct PlyEval {
    /// centipawn (bianco), con i matti convertiti in ±(100000 - n)
    pub cp: i32,
    pub mate: Option<i32>,
    /// miglior mossa trovata dal motore in questa posizione (UCI)
    pub best: Option<String>,
}

impl PlyEval {
    /// Da un punteggio UCI (dal punto di vista di chi muove).
    pub fn from_side_to_move(cp: Option<i32>, mate: Option<i32>, white_to_move: bool, best: Option<String>) -> PlyEval {
        let sign = if white_to_move { 1 } else { -1 };
        let (cp_w, mate_w) = match (mate, cp) {
            (Some(m), _) => (sign * (100_000 - m.abs()) * m.signum(), Some(sign * m)),
            (None, Some(c)) => (sign * c, None),
            (None, None) => (0, None),
        };
        PlyEval { cp: cp_w, mate: mate_w, best }
    }
}

/// Probabilità di vittoria (0..100) per il bianco, stessa curva di Lichess.
pub fn win_pct(cp: i32) -> f64 {
    let c = cp.clamp(-1000, 1000) as f64;
    50.0 + 50.0 * (2.0 / (1.0 + (-0.003_682_08 * c).exp()) - 1.0)
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Class { Best, Good, Inaccuracy, Mistake, Blunder }

pub fn classify(loss: f64) -> Class {
    if loss >= 30.0 { Class::Blunder } else if loss >= 20.0 { Class::Mistake } else if loss >= 10.0 { Class::Inaccuracy } else if loss >= 2.0 { Class::Good } else { Class::Best }
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct MoveReport {
    pub ply: usize,
    pub san: String,
    pub uci: String,
    pub white: bool,
    /// Perdita di probabilità di vittoria (punti percentuali) per chi ha mosso.
    pub loss: f64,
    pub class: Class,
    /// Mossa migliore secondo il motore (SAN), se diversa da quella giocata.
    pub best_san: Option<String>,
    pub best_uci: Option<String>,
    /// Valutazione (cp, bianco) dopo la mossa.
    pub cp_after: i32,
    pub mate_after: Option<i32>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Report {
    pub moves: Vec<MoveReport>,
    pub accuracy_white: f64,
    pub accuracy_black: f64,
    /// Indici (ply, 0-based) dei momenti decisivi, in ordine di partita.
    pub decisive: Vec<usize>,
    /// Valutazione della posizione iniziale e dopo ogni mossa (cp bianco, limitata a ±1000 per il grafico).
    pub curve: Vec<i32>,
    pub counts_white: [u32; 5],
    pub counts_black: [u32; 5],
}

fn accuracy(losses: &[f64]) -> f64 {
    if losses.is_empty() { return 100.0; }
    losses.iter().map(|l| (103.1668 * (-0.04354 * l).exp() - 3.1669).clamp(0.0, 100.0)).sum::<f64>() / losses.len() as f64
}

/// `evals[i]` = valutazione della posizione PRIMA della mossa i; `evals[n]` = dopo l'ultima (n+1 elementi).
pub fn report(start_fen: Option<&str>, moves: &[String], evals: &[PlyEval]) -> Result<Report> {
    assert_eq!(evals.len(), moves.len() + 1, "one evaluation per position");
    let mut b = match start_fen { Some(f) => Board::from_fen(f)?, None => Board::default() };
    let mut out = Vec::with_capacity(moves.len());
    let (mut lw, mut lb) = (vec![], vec![]);
    let (mut cw, mut cb) = ([0u32; 5], [0u32; 5]);
    for (i, m) in moves.iter().enumerate() {
        let white = b.turn() == crate::chess::Side::White;
        let best_uci = evals[i].best.clone();
        let best_san = match &best_uci { Some(bm) if bm != m => { let mut t = Board::from_fen(&b.fen())?; t.play_uci(bm).ok() } _ => None };
        let san = b.play_uci(m)?;
        let (before, after) = (win_pct(evals[i].cp), win_pct(evals[i + 1].cp));
        let loss = (if white { before - after } else { after - before }).max(0.0);
        // se il motore avrebbe giocato proprio questa mossa non c'è perdita da attribuire
        let loss = if best_uci.as_deref() == Some(m.as_str()) { 0.0 } else { loss };
        // una mossa che consegna all'avversario un matto forzato (che prima non c'era) è sempre un grave errore
        let against = |e: &PlyEval| e.mate.map(|m| (m > 0) != white).unwrap_or(false);
        let allows_mate = against(&evals[i + 1]) && !against(&evals[i]);
        let loss = if allows_mate { loss.max(30.0) } else { loss };
        let class = classify(loss);
        let idx = match class { Class::Best => 0, Class::Good => 1, Class::Inaccuracy => 2, Class::Mistake => 3, Class::Blunder => 4 };
        if white { lw.push(loss); cw[idx] += 1 } else { lb.push(loss); cb[idx] += 1 }
        out.push(MoveReport { ply: i, san, uci: m.clone(), white, loss, class, best_san: best_san.filter(|_| loss >= 2.0), best_uci: best_uci.filter(|bm| bm != m && loss >= 2.0), cp_after: evals[i + 1].cp, mate_after: evals[i + 1].mate });
    }
    let mut order: Vec<usize> = (0..out.len()).collect();
    order.sort_by(|&a, &c| out[c].loss.partial_cmp(&out[a].loss).unwrap());
    let mut decisive: Vec<usize> = order.into_iter().filter(|&i| out[i].loss >= 10.0).take(5).collect();
    decisive.sort_unstable();
    Ok(Report { moves: out, accuracy_white: accuracy(&lw), accuracy_black: accuracy(&lb), decisive,
        curve: evals.iter().map(|e| e.cp.clamp(-1000, 1000)).collect(), counts_white: cw, counts_black: cb })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ev(cp: i32, best: Option<&str>) -> PlyEval { PlyEval { cp, mate: None, best: best.map(String::from) } }

    #[test]
    fn cache_roundtrip_and_key_sensitivity() {
        let d = tempfile::tempdir().unwrap();
        let c = crate::db::open(&d.path().join("t.db")).unwrap();
        let m = vec!["e2e4".to_string()];
        let k = cache_key("fen", &m, 100, "sf");
        assert_ne!(k, cache_key("fen", &m, 200, "sf"));
        assert_ne!(k, cache_key("fen", &m, 100, "other"));
        let evals = vec![ev(10, Some("e2e4")), ev(-5, None)];
        assert!(cache_get(&c, &k, 2).is_none());
        cache_put(&c, &k, &evals).unwrap();
        assert_eq!(cache_get(&c, &k, 2).unwrap(), evals);
        assert!(cache_get(&c, &k, 3).is_none(), "length mismatch is a miss");
    }

    #[test]
    fn win_pct_is_symmetric_monotonic_and_bounded() {
        assert!((win_pct(0) - 50.0).abs() < 1e-9);
        assert!((win_pct(300) + win_pct(-300) - 100.0).abs() < 1e-9);
        assert!(win_pct(100) > win_pct(50) && win_pct(90_000) < 100.0 && win_pct(-90_000) > 0.0);
        assert!((win_pct(100) - 59.1).abs() < 0.5, "{}", win_pct(100)); // ~ valore Lichess
    }

    #[test]
    fn scores_are_converted_to_white_point_of_view() {
        assert_eq!(PlyEval::from_side_to_move(Some(50), None, false, None).cp, -50);
        let m = PlyEval::from_side_to_move(None, Some(3), true, None);
        assert_eq!((m.cp, m.mate), (99_997, Some(3)));
        let m = PlyEval::from_side_to_move(None, Some(-2), true, None);
        assert_eq!((m.cp, m.mate), (-99_998, Some(-2)));
        let m = PlyEval::from_side_to_move(None, Some(3), false, None); // il nero dà matto in 3
        assert_eq!((m.cp, m.mate), (-99_997, Some(-3)));
    }

    #[test]
    fn classifies_blunders_and_finds_decisive_moments() {
        // 1.e4 e5 2.Qh5 (inaccuratezza lieve) Nc6 3.Qxf7?? (grave errore: il bianco passa da +20 a -400)
        let moves: Vec<String> = ["e2e4", "e7e5", "d1h5", "b8c6", "h5f7"].map(String::from).to_vec();
        let evals = vec![ev(20, Some("e2e4")), ev(20, Some("e7e5")), ev(25, Some("g1f3")), ev(-30, Some("g8f6")), ev(20, Some("f1c4")), ev(-400, None)];
        let r = report(None, &moves, &evals).unwrap();
        assert_eq!(r.moves[0].class, Class::Best);
        assert_eq!(r.moves[4].class, Class::Blunder);
        assert_eq!(r.moves[4].best_san.as_deref(), Some("Bc4"));
        assert_eq!(r.decisive, vec![4]);
        assert!(r.accuracy_white < r.accuracy_black);
        assert_eq!(r.counts_white[4], 1);
        assert_eq!(r.curve.len(), 6);
    }

    #[test]
    fn allowing_a_forced_mate_is_always_a_blunder() {
        let moves: Vec<String> = ["e2e4", "f7f6"].map(String::from).to_vec();
        // il nero stava già molto peggio (+900): perde poca probabilità, ma ora c'è matto forzato in 2
        let evals = vec![ev(20, Some("e2e4")), ev(900, Some("e7e5")), PlyEval { cp: 99_998, mate: Some(2), best: None }];
        let r = report(None, &moves, &evals).unwrap();
        assert_eq!(r.moves[1].class, Class::Blunder);
    }

    #[test]
    fn black_losses_use_the_black_side() {
        let moves: Vec<String> = ["e2e4", "f7f6"].map(String::from).to_vec();
        let evals = vec![ev(20, Some("e2e4")), ev(20, Some("e7e5")), ev(500, None)]; // dopo f6 il bianco è molto meglio
        let r = report(None, &moves, &evals).unwrap();
        assert_eq!(r.moves[1].class, Class::Blunder);
        assert!(!r.moves[1].white);
        assert!(r.accuracy_white > 99.99);
    }

    #[test]
    fn engines_own_choice_never_counts_as_an_error() {
        let moves = vec!["e2e4".to_string()];
        let r = report(None, &moves, &[ev(20, Some("e2e4")), ev(-60, None)]).unwrap();
        assert_eq!(r.moves[0].loss, 0.0);
    }
}
