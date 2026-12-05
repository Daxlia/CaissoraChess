//! Chess DNA: profilo di stile calcolato dalle partite dell'utente (nessun motore necessario).
//!
//! Sono euristiche dichiarate come tali: ogni dimensione riporta quanti campioni la sostengono
//! e resta `None` quando i dati non bastano, invece di inventare un numero.

use crate::chess::{Board, Side};
use crate::error::Result;
use crate::games::{self, Game};
use rusqlite::Connection;
use serde::Serialize;

#[derive(Clone, Debug, Default, Serialize)]
pub struct Scores {
    /// Catture e scacchi per mossa: gioco aggressivo.
    pub aggression: Option<f64>,
    /// Puzzle risolti (se ce ne sono abbastanza).
    pub tactics: Option<f64>,
    /// Punteggio nelle partite in cui sei stato sotto di materiale.
    pub defence: Option<f64>,
    /// Mosse tranquille e partite lunghe: gioco di manovra.
    pub strategy: Option<f64>,
    /// Punteggio nelle partite arrivate al finale.
    pub endgames: Option<f64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Samples { pub aggression: u32, pub tactics: u32, pub defence: u32, pub strategy: u32, pub endgames: u32 }

#[derive(Clone, Debug, Serialize)]
pub struct Window { pub first_game: i64, pub last_game: i64, pub date: String, pub games: u32, pub scores: Scores }

#[derive(Clone, Debug, Serialize)]
pub struct Habit { pub mv: String, pub count: u32, pub of: u32 }

#[derive(Clone, Debug, Serialize)]
pub struct Profile {
    pub games: u32,
    pub wins: u32, pub draws: u32, pub losses: u32,
    pub avg_plies: f64,
    pub scores: Scores,
    pub samples: Samples,
    pub evolution: Vec<Window>,
    /// Prima mossa più giocata col Bianco.
    pub first_move_white: Option<Habit>,
    /// Risposta più giocata col Nero a 1.e4.
    pub reply_to_e4: Option<Habit>,
    /// Partite perse in meno di 30 semimosse.
    pub early_losses: u32,
    /// "attacker" | "positional" | "resilient" | "endgame" | "balanced" | "unknown"
    pub label: &'static str,
}

#[derive(Default)]
struct GameStats {
    plies: u32,
    aggression: Option<f64>,
    strategy: Option<f64>,
    behind: bool,
    endgame: bool,
    score: f64, // dal punto di vista dell'utente: 1, 0.5, 0
    finished: bool,
}

fn user_score(g: &Game) -> Option<f64> {
    match (g.result.as_str(), g.user_is_white) {
        ("1-0", true) | ("0-1", false) => Some(1.0),
        ("0-1", true) | ("1-0", false) => Some(0.0),
        ("1/2-1/2", _) => Some(0.5),
        _ => None,
    }
}

fn clamp100(x: f64) -> f64 { x.clamp(0.0, 100.0) }

fn analyse(g: &Game) -> Result<GameStats> {
    let me = if g.user_is_white { Side::White } else { Side::Black };
    let opp = if g.user_is_white { Side::Black } else { Side::White };
    let mut b = Board::default();
    let (mut mine, mut caps, mut checks, mut quiet) = (0u32, 0u32, 0u32, 0u32);
    let mut st = GameStats::default();
    for (i, m) in g.moves_uci.split_whitespace().enumerate() {
        let user_moves = (i % 2 == 0) == g.user_is_white;
        if user_moves {
            let info = b.move_info(m)?;
            mine += 1;
            caps += info.capture as u32;
            checks += info.check as u32;
            if !info.capture && !info.check && !info.castle && !info.promotion { quiet += 1; }
        }
        b.play_uci(m)?;
        st.plies += 1;
        if b.material(me) + 2 <= b.material(opp) { st.behind = true; }
        if b.piece_count() <= 12 { st.endgame = true; }
    }
    if mine >= 5 {
        let n = mine as f64;
        st.aggression = Some(clamp100((caps as f64 + 1.5 * checks as f64) / n / 0.45 * 100.0));
        let quiet_ratio = quiet as f64 / n;
        st.strategy = Some(clamp100(0.6 * ((quiet_ratio - 0.4) / 0.5 * 100.0) + 0.4 * (st.plies as f64 / 80.0).min(1.0) * 100.0));
    }
    if let Some(s) = user_score(g) { st.score = s; st.finished = true; }
    Ok(st)
}

fn mean(v: impl Iterator<Item = f64>) -> (Option<f64>, u32) {
    let (mut sum, mut n) = (0.0, 0u32);
    for x in v { sum += x; n += 1; }
    (if n == 0 { None } else { Some(sum / n as f64) }, n)
}

const MIN_SAMPLES: u32 = 3;

fn scores_of(stats: &[GameStats]) -> (Scores, Samples) {
    let (aggr, na) = mean(stats.iter().filter_map(|s| s.aggression));
    let (strat, ns) = mean(stats.iter().filter_map(|s| s.strategy));
    let (def, nd) = mean(stats.iter().filter(|s| s.behind && s.finished).map(|s| s.score * 100.0));
    let (end, ne) = mean(stats.iter().filter(|s| s.endgame && s.finished).map(|s| s.score * 100.0));
    let ok = |v: Option<f64>, n: u32| if n >= MIN_SAMPLES { v } else { None };
    (
        Scores { aggression: ok(aggr, na), tactics: None, defence: ok(def, nd), strategy: ok(strat, ns), endgames: ok(end, ne) },
        Samples { aggression: na, tactics: 0, defence: nd, strategy: ns, endgames: ne },
    )
}

fn top_habit(games: &[&Game], pick: impl Fn(&[&str]) -> Option<String>) -> Option<Habit> {
    let mut counts: std::collections::BTreeMap<String, u32> = Default::default();
    let mut of = 0;
    for g in games {
        let mv: Vec<&str> = g.moves_uci.split_whitespace().collect();
        if let Some(m) = pick(&mv) { *counts.entry(m).or_default() += 1; of += 1; }
    }
    counts.into_iter().max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0))).map(|(mv, count)| Habit { mv, count, of })
}

fn label(s: &Scores) -> &'static str {
    let (Some(a), Some(p)) = (s.aggression, s.strategy) else { return "unknown" };
    if let Some(d) = s.defence { if d >= 60.0 && d > a.max(p) { return "resilient"; } }
    if let Some(e) = s.endgames { if e >= 65.0 && e > a.max(p) { return "endgame"; } }
    if a - p >= 15.0 { "attacker" } else if p - a >= 15.0 { "positional" } else { "balanced" }
}

/// Profilo da una lista di partite in ordine cronologico. `puzzles` = (tentativi, risolti).
pub fn profile(games: &[Game], puzzles: (u32, u32), window: usize) -> Result<Profile> {
    let stats: Vec<GameStats> = games.iter().map(analyse).collect::<Result<_>>()?;
    let (mut scores, mut samples) = scores_of(&stats);
    if puzzles.0 >= 5 {
        scores.tactics = Some(puzzles.1 as f64 / puzzles.0 as f64 * 100.0);
        samples.tactics = puzzles.0;
    }
    let window = window.max(2);
    let mut evolution = vec![];
    if games.len() >= window * 2 {
        for (gs, ss) in games.chunks(window).zip(stats.chunks(window)) {
            if gs.len() < window.div_ceil(2) { continue; }
            let (sc, _) = scores_of(ss);
            evolution.push(Window { first_game: gs[0].id, last_game: gs[gs.len() - 1].id, date: gs[gs.len() - 1].played_at.clone(), games: gs.len() as u32, scores: sc });
        }
    }
    let results = games.iter().filter_map(user_score);
    let (mut w, mut d, mut l) = (0, 0, 0);
    for r in results { if r == 1.0 { w += 1 } else if r == 0.5 { d += 1 } else { l += 1 } }
    let white: Vec<&Game> = games.iter().filter(|g| g.user_is_white).collect();
    let black: Vec<&Game> = games.iter().filter(|g| !g.user_is_white).collect();
    let black_vs_e4: Vec<&Game> = black.into_iter().filter(|g| g.moves_uci.starts_with("e2e4")).collect();
    let early = games.iter().zip(&stats).filter(|(_, s)| s.finished && s.score == 0.0 && s.plies < 30).count() as u32;
    Ok(Profile {
        games: games.len() as u32, wins: w, draws: d, losses: l,
        avg_plies: if games.is_empty() { 0.0 } else { stats.iter().map(|s| s.plies as f64).sum::<f64>() / games.len() as f64 },
        label: label(&scores), scores, samples, evolution,
        first_move_white: top_habit(&white, |m| m.first().map(|s| s.to_string())),
        reply_to_e4: top_habit(&black_vs_e4, |m| m.get(1).map(|s| s.to_string())),
        early_losses: early,
    })
}

/// Profilo dalle partite salvate (le più recenti `limit`) e dai tentativi di puzzle.
pub fn from_db(conn: &Connection, limit: usize) -> Result<Profile> {
    let mut g = games::list(conn, limit)?;
    g.reverse();
    let (att, solved): (u32, u32) = conn.query_row(
        "SELECT count(*), coalesce(sum(solved),0) FROM puzzle_attempts", [], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let window = if g.len() >= 60 { 10 } else { 5 };
    profile(&g, (att, solved), window)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(id: i64, white: bool, result: &str, moves: &str) -> Game {
        Game { id, played_at: format!("2026-01-{:02}", (id % 28) + 1), opponent: "sf".into(), engine_elo: None, time_control: "10+0".into(), user_is_white: white, result: result.into(), moves_uci: moves.into() }
    }

    // Bianco vince la Légal: molte catture/scacchi non richieste, partita brevissima.
    const LEGAL: &str = "e2e4 e7e5 g1f3 d7d6 f1c4 c8g4 b1c3 g7g6 f3e5 g4d1 c4f7 e8e7 c3d5";
    // Partita lenta di manovra.
    const QUIET: &str = "d2d3 d7d6 g1f3 g8f6 b1c3 b8c6 e2e3 e7e6 f1e2 f8e7 e1g1 e8g8 a2a3 a7a6 b2b3 b7b6 c1b2 c8b7 d1d2 d8d7";
    // Matto del barbiere: perso dal Nero in meno di 30 semimosse.
    const SCHOLAR: &str = "e2e4 e7e5 f1c4 b8c6 d1h5 g8f6 h5f7";

    #[test]
    fn empty_and_tiny_histories_are_honest() {
        let p = profile(&[], (0, 0), 5).unwrap();
        assert_eq!(p.games, 0);
        assert_eq!(p.label, "unknown");
        assert!(p.scores.aggression.is_none() && p.first_move_white.is_none());
        let p = profile(&[game(1, true, "1-0", LEGAL)], (0, 0), 5).unwrap();
        assert!(p.scores.aggression.is_none(), "one game is not enough to claim a style");
        assert_eq!(p.samples.aggression, 1);
    }

    #[test]
    fn tactical_player_scores_more_aggressive_than_manoeuvring_player() {
        let tactical: Vec<Game> = (1..=5).map(|i| game(i, true, "1-0", LEGAL)).collect();
        let quiet: Vec<Game> = (1..=5).map(|i| game(i, true, "1/2-1/2", QUIET)).collect();
        let a = profile(&tactical, (0, 0), 5).unwrap();
        let b = profile(&quiet, (0, 0), 5).unwrap();
        assert!(a.scores.aggression.unwrap() > b.scores.aggression.unwrap() + 20.0, "{:?} vs {:?}", a.scores, b.scores);
        assert!(b.scores.strategy.unwrap() > a.scores.strategy.unwrap() + 20.0, "{:?} vs {:?}", a.scores, b.scores);
        assert_eq!(a.label, "attacker");
        assert_eq!(b.label, "positional");
    }

    #[test]
    fn habits_results_and_early_losses() {
        let g = vec![
            game(1, true, "1-0", LEGAL), game(2, true, "1-0", LEGAL), game(3, true, "1/2-1/2", QUIET),
            game(4, false, "1-0", SCHOLAR), // Nero, perde in 7 semimosse
        ];
        let p = profile(&g, (0, 0), 5).unwrap();
        assert_eq!((p.wins, p.draws, p.losses), (2, 1, 1));
        let h = p.first_move_white.unwrap();
        assert_eq!((h.mv.as_str(), h.count, h.of), ("e2e4", 2, 3));
        let r = p.reply_to_e4.unwrap();
        assert_eq!((r.mv.as_str(), r.count, r.of), ("e7e5", 1, 1));
        assert_eq!(p.early_losses, 1);
    }

    #[test]
    fn defence_and_endgame_stay_empty_without_real_situations() {
        let g: Vec<Game> = (1..=4).map(|i| game(i, true, "1-0", SCHOLAR)).collect();
        let p = profile(&g, (0, 0), 5).unwrap();
        assert_eq!(p.samples.endgames, 0, "no endgame was reached");
        assert!(p.scores.endgames.is_none() && p.scores.defence.is_none());
    }

    #[test]
    fn behind_in_material_then_winning_counts_as_defence() {
        // Il Bianco perde la donna (Bxd1) ma vince la partita (risultato dichiarato 1-0).
        let g: Vec<Game> = (1..=3).map(|i| game(i, true, "1-0", LEGAL)).collect();
        let p = profile(&g, (0, 0), 5).unwrap();
        assert_eq!(p.samples.defence, 3);
        assert_eq!(p.scores.defence, Some(100.0));
    }

    #[test]
    fn evolution_windows_and_puzzle_tactics() {
        let mut g = vec![];
        for i in 1..=5 { g.push(game(i, true, "1/2-1/2", QUIET)); }
        for i in 6..=10 { g.push(game(i, true, "1-0", LEGAL)); }
        let p = profile(&g, (10, 7), 5).unwrap();
        assert_eq!(p.evolution.len(), 2);
        let (a, b) = (&p.evolution[0].scores, &p.evolution[1].scores);
        assert!(b.aggression.unwrap() > a.aggression.unwrap(), "style drifted towards tactics");
        assert_eq!(p.scores.tactics, Some(70.0));
        assert_eq!(p.samples.tactics, 10);
        // pochi tentativi di puzzle: nessuna affermazione
        assert!(profile(&g, (4, 4), 5).unwrap().scores.tactics.is_none());
    }

    #[test]
    fn from_db_reads_saved_games_chronologically() {
        let c = crate::db::open_in_memory().unwrap();
        for _ in 0..4 {
            games::save(&c, &games::NewGame { opponent: "sf", engine_elo: None, time_control: "10+0", user_is_white: true, result: "1-0", moves_uci: LEGAL }).unwrap();
        }
        let p = from_db(&c, 100).unwrap();
        assert_eq!(p.games, 4);
        assert_eq!(p.wins, 4);
    }
}
