//! Memoria delle aperture: repertorio personale, ripetizione spaziata (variante di SM-2),
//! classifica delle varianti meno conosciute e domande di riconoscimento.
//!
//! Tutto è deterministico e testabile: il tempo (`now`, secondi Unix) e il seme casuale sono parametri.

use crate::chess::Board;
use crate::error::{Error, Result};
use crate::openings::Opening;
use rusqlite::{params, Connection};
use serde::Serialize;

pub const DAY: i64 = 86_400;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Linea completata a memoria, senza suggerimenti.
    Clean,
    /// Completata, ma con suggerimenti o dopo errori corretti.
    Hinted,
    /// Deviazione dalla linea: variante dimenticata.
    Failed,
}

impl Outcome {
    pub fn parse(s: &str) -> Result<Self> {
        match s {
            "clean" => Ok(Self::Clean),
            "hinted" => Ok(Self::Hinted),
            "failed" => Ok(Self::Failed),
            o => Err(Error::Data(format!("unknown outcome `{o}`"))),
        }
    }
    fn quality(self) -> u8 {
        match self { Self::Clean => 5, Self::Hinted => 3, Self::Failed => 1 }
    }
}

/// Un passo di SM-2: restituisce (ease, intervallo in giorni, ripetizioni consecutive).
pub fn schedule(ease: f64, interval: f64, reps: i64, outcome: Outcome) -> (f64, f64, i64) {
    let q = outcome.quality() as f64;
    let ease = (ease + 0.1 - (5.0 - q) * (0.08 + (5.0 - q) * 0.02)).max(1.3);
    if outcome == Outcome::Failed {
        // Variante dimenticata: ricomincia, ripasso entro il giorno dopo.
        return (ease, 1.0, 0);
    }
    let reps = reps + 1;
    let interval = match reps {
        1 => 1.0,
        2 => 3.0,
        _ => (interval * ease).max(interval + 1.0),
    };
    // Con suggerimenti l'intervallo cresce più lentamente.
    let interval = if outcome == Outcome::Hinted && reps > 2 { (interval * 0.7).max(2.0) } else { interval };
    (ease, interval, reps)
}

#[derive(Clone, Debug, Serialize)]
pub struct Card {
    pub opening: Opening,
    pub colour: String,
    pub ease: f64,
    pub interval_days: f64,
    pub due_at: i64,
    pub reps: i64,
    pub lapses: i64,
    pub attempts: i64,
    pub successes: i64,
    pub last_at: Option<i64>,
    /// Più alto = meno conosciuta.
    pub weakness: f64,
}

fn weakness(due_at: i64, now: i64, lapses: i64, attempts: i64, successes: i64, ease: f64) -> f64 {
    let fail_rate = if attempts == 0 { 0.5 } else { 1.0 - successes as f64 / attempts as f64 };
    let overdue_days = ((now - due_at) as f64 / DAY as f64).max(0.0);
    (lapses as f64 * 1.5 + fail_rate * 4.0 + overdue_days.min(30.0) * 0.2 + (2.5 - ease).max(0.0) * 1.5).max(0.0)
}

const CARD_SQL: &str = "SELECT o.id, o.eco, o.name, o.pgn, o.uci, c.colour, c.ease, c.interval_days, c.due_at, c.reps, c.lapses, c.attempts, c.successes, c.last_at
    FROM memory_cards c JOIN openings o ON o.id = c.opening_id";

fn card_row(now: i64) -> impl Fn(&rusqlite::Row) -> rusqlite::Result<Card> {
    move |r| {
        let (due_at, lapses, attempts, successes): (i64, i64, i64, i64) = (r.get(8)?, r.get(10)?, r.get(11)?, r.get(12)?);
        let ease: f64 = r.get(6)?;
        Ok(Card {
            opening: Opening { id: r.get(0)?, eco: r.get(1)?, name: r.get(2)?, pgn: r.get(3)?, uci: r.get(4)? },
            colour: r.get(5)?, ease: r.get(6)?, interval_days: r.get(7)?, due_at,
            reps: r.get(9)?, lapses, attempts, successes, last_at: r.get(13)?,
            weakness: weakness(due_at, now, lapses, attempts, successes, ease),
        })
    }
}

fn check_colour(colour: &str) -> Result<()> {
    if colour == "w" || colour == "b" { Ok(()) } else { Err(Error::Data(format!("invalid colour `{colour}`"))) }
}

/// Aggiunge una linea al repertorio (idempotente); da ripassare subito.
pub fn add(conn: &Connection, opening_id: i64, colour: &str, now: i64) -> Result<()> {
    check_colour(colour)?;
    let n = conn.execute(
        "INSERT OR IGNORE INTO memory_cards(opening_id, colour, due_at) VALUES (?1, ?2, ?3)",
        params![opening_id, colour, now],
    ).map_err(|e| Error::Data(format!("cannot add to repertoire: {e}")))?;
    let _ = n;
    Ok(())
}

pub fn remove(conn: &Connection, opening_id: i64, colour: &str) -> Result<()> {
    check_colour(colour)?;
    conn.execute("DELETE FROM memory_cards WHERE opening_id = ?1 AND colour = ?2", params![opening_id, colour])?;
    Ok(())
}

pub fn repertoire(conn: &Connection, now: i64) -> Result<Vec<Card>> {
    let mut st = conn.prepare(&format!("{CARD_SQL} ORDER BY c.colour, o.eco, o.name"))?;
    let rows = st.query_map([], card_row(now))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Carte da ripassare adesso, le più in ritardo per prime.
pub fn due(conn: &Connection, now: i64, limit: usize) -> Result<Vec<Card>> {
    let mut st = conn.prepare(&format!("{CARD_SQL} WHERE c.due_at <= ?1 ORDER BY c.due_at, o.id LIMIT ?2"))?;
    let rows = st.query_map(params![now, limit as i64], card_row(now))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Registra l'esito di un ripasso e pianifica il successivo. Restituisce la carta aggiornata.
pub fn grade(conn: &Connection, opening_id: i64, colour: &str, outcome: Outcome, now: i64) -> Result<Card> {
    check_colour(colour)?;
    let (ease, interval, reps): (f64, f64, i64) = conn.query_row(
        "SELECT ease, interval_days, reps FROM memory_cards WHERE opening_id = ?1 AND colour = ?2",
        params![opening_id, colour], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    ).map_err(|_| Error::Data("line is not in the repertoire".into()))?;
    let (ease, interval, reps) = schedule(ease, interval, reps, outcome);
    let ok = (outcome != Outcome::Failed) as i64;
    conn.execute(
        "UPDATE memory_cards SET ease = ?3, interval_days = ?4, reps = ?5, due_at = ?6, last_at = ?7,
            attempts = attempts + 1, successes = successes + ?8, lapses = lapses + ?9
         WHERE opening_id = ?1 AND colour = ?2",
        params![opening_id, colour, ease, interval, reps, now + (interval * DAY as f64) as i64, now, ok, 1 - ok],
    )?;
    let mut st = conn.prepare(&format!("{CARD_SQL} WHERE c.opening_id = ?1 AND c.colour = ?2"))?;
    Ok(st.query_row(params![opening_id, colour], card_row(now))?)
}

#[derive(Clone, Debug, Serialize)]
pub struct Summary {
    pub total: i64,
    pub due: i64,
    pub learned: i64,
    pub recognition_seen: i64,
    pub recognition_correct: i64,
}

pub fn summary(conn: &Connection, now: i64) -> Result<Summary> {
    let total: i64 = conn.query_row("SELECT count(*) FROM memory_cards", [], |r| r.get(0))?;
    let due: i64 = conn.query_row("SELECT count(*) FROM memory_cards WHERE due_at <= ?1", [now], |r| r.get(0))?;
    // "Imparata" = intervallo di almeno 21 giorni.
    let learned: i64 = conn.query_row("SELECT count(*) FROM memory_cards WHERE interval_days >= 21", [], |r| r.get(0))?;
    let (seen, correct): (i64, i64) = conn.query_row(
        "SELECT coalesce(sum(seen),0), coalesce(sum(correct),0) FROM memory_recognition", [], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(Summary { total, due, learned, recognition_seen: seen, recognition_correct: correct })
}

/// Le varianti del repertorio che conosci meno (con almeno un tentativo o in ritardo).
pub fn least_known(conn: &Connection, now: i64, limit: usize) -> Result<Vec<Card>> {
    let mut all: Vec<Card> = repertoire(conn, now)?.into_iter()
        .filter(|c| c.attempts > 0 || c.due_at <= now).collect();
    all.sort_by(|a, b| b.weakness.partial_cmp(&a.weakness).unwrap().then(a.opening.id.cmp(&b.opening.id)));
    all.truncate(limit);
    Ok(all)
}

// ---------------------------------------------------------------- riconoscimento

#[derive(Clone, Debug, Serialize)]
pub struct Choice { pub id: i64, pub eco: String, pub name: String }

#[derive(Clone, Debug, Serialize)]
pub struct Question {
    pub fen: String,
    pub moves_san: Vec<String>,
    pub answer: i64,
    pub choices: Vec<Choice>,
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17; self.0
    }
    fn below(&mut self, n: usize) -> usize { (self.next() % n as u64) as usize }
}

/// Nome "di famiglia" (prima dei due punti): evita distrattori che sono varianti della stessa apertura.
fn family(name: &str) -> &str { name.split(':').next().unwrap_or(name).trim() }

const PLIES: &str = "(length(uci) - length(replace(uci, ' ', '')) + 1)";

/// Domanda "che apertura è?": posizione dopo la linea, 4 risposte con distrattori credibili (stessa lettera ECO).
/// Con `from_repertoire` usa solo linee del repertorio (se ce ne sono).
pub fn question(conn: &Connection, seed: u64, from_repertoire: bool) -> Result<Question> {
    let mut rng = Rng(seed | 1);
    for _ in 0..3 { rng.next(); }
    let base = format!("SELECT id, eco, name, pgn, uci FROM openings WHERE {PLIES} BETWEEN 3 AND 14");
    let rep_filter = " AND id IN (SELECT opening_id FROM memory_cards)";
    let mut pool = if from_repertoire { load(conn, &format!("{base}{rep_filter}"), &[])? } else { vec![] };
    if pool.is_empty() { pool = load(conn, &base, &[])?; }
    if pool.is_empty() { return Err(Error::Data("no openings installed".into())); }
    let target = pool[rng.below(pool.len())].clone();

    let letter = target.eco.chars().next().unwrap_or('A').to_string();
    let mut others = load(conn, &format!("{base} AND eco LIKE ?1 || '%' AND id <> ?2"), &[&letter, &target.id])?;
    others.retain(|o| family(&o.name) != family(&target.name));
    let mut choices = vec![Choice { id: target.id, eco: target.eco.clone(), name: target.name.clone() }];
    // Poche aperture con la stessa lettera ECO: completa con le altre.
    let mut rest = load(conn, &format!("{base} AND eco NOT LIKE ?1 || '%'"), &[&letter])?;
    rest.retain(|o| family(&o.name) != family(&target.name));
    others.append(&mut rest);
    while choices.len() < 4 && !others.is_empty() {
        let o = others.swap_remove(rng.below(others.len()));
        if choices.iter().all(|c| family(&c.name) != family(&o.name)) {
            choices.push(Choice { id: o.id, eco: o.eco, name: o.name });
        }
    }
    if choices.len() < 2 { return Err(Error::Data("not enough openings for a question".into())); }
    for i in (1..choices.len()).rev() { let j = rng.below(i + 1); choices.swap(i, j); }

    let mut b = Board::default();
    let mut san = vec![];
    for m in target.uci.split_whitespace() { san.push(b.play_uci(m)?); }
    Ok(Question { fen: b.fen(), moves_san: san, answer: target.id, choices })
}

fn load(conn: &Connection, sql: &str, args: &[&dyn rusqlite::ToSql]) -> Result<Vec<Opening>> {
    let mut st = conn.prepare(sql)?;
    let rows = st.query_map(args, |r| Ok(Opening { id: r.get(0)?, eco: r.get(1)?, name: r.get(2)?, pgn: r.get(3)?, uci: r.get(4)? }))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn record_recognition(conn: &Connection, opening_id: i64, correct: bool) -> Result<()> {
    conn.execute(
        "INSERT INTO memory_recognition(opening_id, seen, correct) VALUES (?1, 1, ?2)
         ON CONFLICT(opening_id) DO UPDATE SET seen = seen + 1, correct = correct + ?2",
        params![opening_id, correct as i64],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    fn seeded() -> Connection {
        let c = db::open_in_memory().unwrap();
        let lines = [
            (1, "C20", "King's Pawn Game", "e2e4 e7e5"),
            (2, "C50", "Italian Game", "e2e4 e7e5 g1f3 b8c6 f1c4"),
            (3, "C60", "Ruy Lopez", "e2e4 e7e5 g1f3 b8c6 f1b5"),
            (4, "B20", "Sicilian Defense", "e2e4 c7c5"),
            (5, "B90", "Sicilian Defense: Najdorf", "e2e4 c7c5 g1f3 d7d6 d2d4 c5d4 f3d4 g8f6 b1c3 a7a6"),
            (6, "D06", "Queen's Gambit", "d2d4 d7d5 c2c4"),
            (7, "C42", "Petrov's Defense", "e2e4 e7e5 g1f3 g8f6"),
            (8, "C45", "Scotch Game", "e2e4 e7e5 g1f3 b8c6 d2d4"),
        ];
        for (id, eco, name, uci) in lines {
            c.execute("INSERT INTO openings(id,eco,name,pgn,uci) VALUES (?1,?2,?3,'x',?4)", params![id, eco, name, uci]).unwrap();
        }
        c
    }

    #[test]
    fn intervals_grow_and_failure_resets() {
        let (mut e, mut i, mut r) = (2.5, 0.0, 0);
        let mut seq = vec![];
        for _ in 0..5 { (e, i, r) = schedule(e, i, r, Outcome::Clean); seq.push(i); }
        assert_eq!(seq[0], 1.0);
        assert_eq!(seq[1], 3.0);
        assert!(seq[2] > 6.0 && seq.windows(2).all(|w| w[1] > w[0]), "{seq:?}");
        let (e2, i2, r2) = schedule(e, i, r, Outcome::Failed);
        assert_eq!((i2, r2), (1.0, 0));
        assert!(e2 < e);
    }

    #[test]
    fn hints_grow_slower_than_clean_and_ease_has_floor() {
        let a = schedule(2.5, 6.0, 2, Outcome::Clean);
        let b = schedule(2.5, 6.0, 2, Outcome::Hinted);
        assert!(b.1 < a.1);
        let mut e = 2.5;
        for _ in 0..30 { e = schedule(e, 1.0, 0, Outcome::Failed).0; }
        assert!((e - 1.3).abs() < 1e-9);
    }

    #[test]
    fn add_grade_due_cycle() {
        let c = seeded();
        let t0 = 1_000_000;
        add(&c, 2, "w", t0).unwrap();
        add(&c, 2, "w", t0).unwrap(); // idempotente
        add(&c, 3, "w", t0).unwrap();
        assert_eq!(repertoire(&c, t0).unwrap().len(), 2);
        assert_eq!(due(&c, t0, 10).unwrap().len(), 2);

        let card = grade(&c, 2, "w", Outcome::Clean, t0).unwrap();
        assert_eq!(card.due_at, t0 + DAY);
        assert_eq!((card.attempts, card.successes, card.lapses), (1, 1, 0));
        assert_eq!(due(&c, t0, 10).unwrap().len(), 1);
        assert_eq!(due(&c, t0 + DAY, 10).unwrap().len(), 2);

        let card = grade(&c, 3, "w", Outcome::Failed, t0).unwrap();
        assert_eq!((card.attempts, card.successes, card.lapses), (1, 0, 1));
        assert!(grade(&c, 4, "w", Outcome::Clean, t0).is_err(), "grading a line outside the repertoire");
        assert!(add(&c, 1, "x", t0).is_err());
        assert!(add(&c, 999, "w", t0).is_err(), "foreign key");
        let s = summary(&c, t0).unwrap();
        assert_eq!((s.total, s.due), (2, 0));
    }

    #[test]
    fn least_known_ranks_forgotten_lines_first() {
        let c = seeded();
        let t0 = 5_000_000;
        for id in [2, 3, 5] { add(&c, id, "w", t0).unwrap(); }
        grade(&c, 2, "w", Outcome::Clean, t0).unwrap();
        grade(&c, 3, "w", Outcome::Failed, t0).unwrap();
        grade(&c, 3, "w", Outcome::Failed, t0).unwrap();
        grade(&c, 5, "w", Outcome::Hinted, t0).unwrap();
        let l = least_known(&c, t0, 10).unwrap();
        assert_eq!(l.iter().map(|x| x.opening.id).collect::<Vec<_>>(), vec![3, 5, 2]);
        assert!(l[0].weakness > l[1].weakness && l[1].weakness > l[2].weakness);
    }

    #[test]
    fn same_opening_for_both_colours_is_two_cards_and_cascade_delete() {
        let c = seeded();
        add(&c, 2, "w", 0).unwrap();
        add(&c, 2, "b", 0).unwrap();
        assert_eq!(repertoire(&c, 0).unwrap().len(), 2);
        remove(&c, 2, "w").unwrap();
        assert_eq!(repertoire(&c, 0).unwrap().len(), 1);
        c.execute("DELETE FROM openings WHERE id = 2", []).unwrap();
        assert_eq!(repertoire(&c, 0).unwrap().len(), 0);
    }

    #[test]
    fn questions_are_valid_and_vary() {
        let c = seeded();
        let mut answers = std::collections::HashSet::new();
        for seed in 1..40u64 {
            let q = question(&c, seed.wrapping_mul(0x9E3779B97F4A7C15), false).unwrap();
            assert!(q.choices.len() >= 2 && q.choices.len() <= 4);
            assert_eq!(q.choices.iter().filter(|x| x.id == q.answer).count(), 1);
            let names: std::collections::HashSet<_> = q.choices.iter().map(|x| family(&x.name).to_string()).collect();
            assert_eq!(names.len(), q.choices.len(), "distractors must be different openings");
            assert!(Board::from_fen(&q.fen).is_ok());
            answers.insert(q.answer);
        }
        assert!(answers.len() >= 3, "{answers:?}");
    }

    #[test]
    fn question_prefers_repertoire_and_records_results() {
        let c = seeded();
        add(&c, 3, "w", 0).unwrap();
        for seed in 1..10u64 {
            assert_eq!(question(&c, seed * 7919, true).unwrap().answer, 3);
        }
        record_recognition(&c, 3, true).unwrap();
        record_recognition(&c, 3, false).unwrap();
        let s = summary(&c, 0).unwrap();
        assert_eq!((s.recognition_seen, s.recognition_correct), (2, 1));
    }

    #[test]
    fn question_on_real_openings_dataset() {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../caissora_data/openings/openings.parquet");
        if !p.exists() { return; }
        let mut c = db::open_in_memory().unwrap();
        let rows = crate::openings::read_parquet(&p).unwrap();
        crate::openings::import(&mut c, &rows).unwrap();
        for seed in 1..60u64 {
            let q = question(&c, seed.wrapping_mul(0x9E3779B97F4A7C15), false).unwrap();
            assert_eq!(q.choices.len(), 4, "real data always has enough distractors");
            assert!(q.moves_san.len() >= 3);
        }
    }
}
