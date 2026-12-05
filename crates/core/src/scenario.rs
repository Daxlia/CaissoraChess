//! Scenari: posizioni personalizzate con colore, tempo, avversario e obiettivo; condivisibili come codice testuale.
//! Le campagne sono sequenze di scenari con spiegazioni.

use crate::chess::{Board, GameStatus, Side};
use crate::error::{Error, Result};
use crate::personality::Style;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

fn bad<T>(m: impl Into<String>) -> Result<T> { Err(Error::Data(m.into())) }

/// Obiettivo dello scenario.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Goal {
    /// Dare matto (entro `within` mosse dell'utente, se indicato).
    Win { within: Option<u32> },
    /// Non perdere per `moves` mosse dell'utente (patta o vittoria contano come riuscita).
    Survive { moves: u32 },
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Scenario {
    pub name: String,
    pub fen: String,
    /// "white" | "black": il colore dell'utente.
    pub color: String,
    /// Elo limite dell'avversario; `None` = piena forza.
    pub elo: Option<u32>,
    /// Stile dell'avversario (vedi `personality::Style`).
    pub style: String,
    /// Tempo totale dell'utente in secondi; `None` = senza orologio.
    pub seconds: Option<u32>,
    pub goal: Goal,
    #[serde(default)]
    pub note: String,
}

impl Scenario {
    pub fn validate(&self) -> Result<()> {
        if self.name.trim().is_empty() || self.name.chars().count() > 80 { return bad("the name must be 1–80 characters"); }
        if self.note.chars().count() > 500 { return bad("the note is too long (500 characters max)"); }
        if self.color != "white" && self.color != "black" { return bad("color must be white or black"); }
        if Style::parse(&self.style).is_none() { return bad("unknown opponent style"); }
        if let Some(e) = self.elo { if !(500..=3600).contains(&e) { return bad("Elo must be between 500 and 3600"); } }
        if let Some(s) = self.seconds { if !(10..=36_000).contains(&s) { return bad("time must be between 10 s and 10 h"); } }
        match self.goal {
            Goal::Win { within: Some(n) } if !(1..=200).contains(&n) => return bad("the move limit must be between 1 and 200"),
            Goal::Survive { moves } if !(1..=200).contains(&moves) => return bad("the number of moves must be between 1 and 200"),
            _ => {}
        }
        if self.fen.len() > 100 { return bad("the position is too long"); }
        let b = Board::from_fen(&self.fen)?;
        if !matches!(b.status(), GameStatus::Ongoing) { return bad("the game is already over in this position"); }
        if b.legal_uci().is_empty() { return bad("there are no legal moves in this position"); }
        Ok(())
    }

    pub fn user_side(&self) -> Side { if self.color == "white" { Side::White } else { Side::Black } }
}

// ------------------------------------------------------------------ obiettivi

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End { Ongoing, UserWon, UserLost, Drawn }

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Verdict {
    Continue,
    Success,
    /// `reason`: "lost" | "drawn" | "too_slow" | "timeout"
    Failure { reason: &'static str },
}

/// Valuta l'obiettivo. `user_moves` = mosse già giocate dall'utente; `timed_out` = tempo scaduto.
pub fn evaluate(goal: Goal, end: End, user_moves: u32, timed_out: bool) -> Verdict {
    if timed_out { return Verdict::Failure { reason: "timeout" }; }
    match (goal, end) {
        (_, End::UserLost) => Verdict::Failure { reason: "lost" },
        (Goal::Win { within }, End::UserWon) => match within { Some(n) if user_moves > n => Verdict::Failure { reason: "too_slow" }, _ => Verdict::Success },
        (Goal::Win { .. }, End::Drawn) => Verdict::Failure { reason: "drawn" },
        (Goal::Win { within: Some(n) }, End::Ongoing) if user_moves >= n => Verdict::Failure { reason: "too_slow" },
        (Goal::Survive { .. }, End::UserWon | End::Drawn) => Verdict::Success,
        (Goal::Survive { moves }, End::Ongoing) if user_moves >= moves => Verdict::Success,
        _ => Verdict::Continue,
    }
}

// ------------------------------------------------------------------ codice condivisibile

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
pub const CODE_PREFIX: &str = "CS1:";

fn b64_encode(d: &[u8]) -> String {
    let mut out = String::new();
    for c in d.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..=c.len() { out.push(B64[(n >> (18 - 6 * i) & 63) as usize] as char); }
    }
    out
}

fn b64_decode(s: &str) -> Result<Vec<u8>> {
    let mut out = vec![];
    let vals: Vec<u32> = s.bytes().map(|b| B64.iter().position(|x| *x == b).map(|p| p as u32).ok_or_else(|| Error::Data("invalid scenario code".into()))).collect::<Result<_>>()?;
    for c in vals.chunks(4) {
        if c.len() == 1 { return bad("invalid scenario code"); }
        let n = c.iter().enumerate().fold(0u32, |a, (i, v)| a | v << (18 - 6 * i));
        for i in 0..c.len() - 1 { out.push((n >> (16 - 8 * i)) as u8); }
    }
    Ok(out)
}

pub fn encode(s: &Scenario) -> Result<String> {
    s.validate()?;
    Ok(format!("{CODE_PREFIX}{}", b64_encode(&serde_json::to_vec(s).map_err(|e| Error::Data(e.to_string()))?)))
}

/// Decodifica e valida un codice incollato dall'utente (di qualunque provenienza: non ci si fida).
pub fn decode(code: &str) -> Result<Scenario> {
    let c = code.trim();
    let Some(body) = c.strip_prefix(CODE_PREFIX) else { return bad("this is not a CaissoraChess scenario code") };
    if body.len() > 4_000 { return bad("the scenario code is too long"); }
    let s: Scenario = serde_json::from_slice(&b64_decode(body)?).map_err(|_| Error::Data("the scenario code is damaged".into()))?;
    s.validate()?;
    Ok(s)
}

// ------------------------------------------------------------------ archivio personale

#[derive(Clone, Debug, Serialize)]
pub struct Saved { pub id: String, pub created_at: String, #[serde(flatten)] pub scenario: Scenario }

fn new_id(conn: &Connection) -> Result<String> {
    Ok(conn.query_row("SELECT lower(hex(randomblob(6)))", [], |r| r.get(0))?)
}

pub fn save(conn: &Connection, s: &Scenario) -> Result<String> {
    s.validate()?;
    let n: i64 = conn.query_row("SELECT count(*) FROM scenarios", [], |r| r.get(0))?;
    if n >= 500 { return bad("too many saved scenarios (500 max)"); }
    let id = new_id(conn)?;
    conn.execute("INSERT INTO scenarios(id, name, data) VALUES (?1, ?2, ?3)", params![id, s.name, serde_json::to_string(s).map_err(|e| Error::Data(e.to_string()))?])?;
    Ok(id)
}

pub fn list(conn: &Connection) -> Result<Vec<Saved>> {
    let mut st = conn.prepare("SELECT id, created_at, data FROM scenarios ORDER BY created_at DESC, id")?;
    let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?;
    let mut out = vec![];
    for r in rows {
        let (id, created_at, data) = r?;
        if let Ok(scenario) = serde_json::from_str::<Scenario>(&data) { out.push(Saved { id, created_at, scenario }); }
    }
    Ok(out)
}

pub fn remove(conn: &Connection, id: &str) -> Result<()> {
    conn.execute("DELETE FROM scenarios WHERE id = ?1", [id])?;
    Ok(())
}

// ------------------------------------------------------------------ avanzamento nelle campagne

pub fn record_attempt(conn: &Connection, chapter: &str, success: bool) -> Result<()> {
    if chapter.is_empty() || chapter.len() > 40 || !chapter.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '/')) { return bad("invalid chapter id"); }
    conn.execute(
        "INSERT INTO scenario_progress(chapter_id, attempts, completed_at) VALUES (?1, 1, CASE WHEN ?2 THEN datetime('now') END)
         ON CONFLICT(chapter_id) DO UPDATE SET attempts = attempts + 1, completed_at = coalesce(completed_at, CASE WHEN ?2 THEN datetime('now') END)",
        params![chapter, success],
    )?;
    Ok(())
}

#[derive(Clone, Debug, Serialize)]
pub struct Progress { pub chapter_id: String, pub attempts: i64, pub completed: bool }

pub fn progress(conn: &Connection) -> Result<Vec<Progress>> {
    let mut st = conn.prepare("SELECT chapter_id, attempts, completed_at IS NOT NULL FROM scenario_progress ORDER BY chapter_id")?;
    let rows = st.query_map([], |r| Ok(Progress { chapter_id: r.get(0)?, attempts: r.get(1)?, completed: r.get(2)? }))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    fn sc() -> Scenario {
        Scenario { name: "Back rank".into(), fen: "6k1/5ppp/8/8/8/8/5PPP/3R2K1 w - - 0 1".into(), color: "white".into(), elo: Some(1200), style: "neutral".into(), seconds: Some(120), goal: Goal::Win { within: Some(3) }, note: "Find the mate.".into() }
    }

    #[test]
    fn valid_scenario_roundtrips_through_a_share_code() {
        let code = encode(&sc()).unwrap();
        assert!(code.starts_with("CS1:") && code.is_ascii());
        assert_eq!(decode(&format!("  {code}\n")).unwrap(), sc());
        for len in 0..6 { let mut s = sc(); s.note = "x".repeat(len); assert_eq!(decode(&encode(&s).unwrap()).unwrap(), s, "padding case {len}"); }
    }

    #[test]
    fn validation_rejects_bad_input() {
        let mut s = sc();
        s.fen = "not a fen".into(); assert!(s.validate().is_err());
        s.fen = "8/8/8/8/8/8/8/8 w - - 0 1".into(); assert!(s.validate().is_err(), "no kings");
        s.fen = "k7/8/8/8/8/8/8/K7 w - - 0 1".into(); assert!(s.validate().is_err(), "insufficient material: already over");
        s.fen = "7k/5Q2/6K1/8/8/8/8/8 b - - 0 1".into(); assert!(s.validate().is_err(), "stalemate");
        let mut s = sc(); s.color = "green".into(); assert!(s.validate().is_err());
        let mut s = sc(); s.elo = Some(50); assert!(s.validate().is_err());
        let mut s = sc(); s.style = "evil".into(); assert!(s.validate().is_err());
        let mut s = sc(); s.goal = Goal::Survive { moves: 0 }; assert!(s.validate().is_err());
        let mut s = sc(); s.name = "  ".into(); assert!(s.validate().is_err());
        let mut s = sc(); s.seconds = Some(1); assert!(s.validate().is_err());
    }

    #[test]
    fn hostile_codes_are_rejected_cleanly() {
        for c in ["", "CS1:", "CS1:@@@@", "XX1:abcd", "CS1:A", &format!("CS1:{}", "A".repeat(5000)), "CS1:eyJuYW1lIjoxfQ"] {
            assert!(decode(c).is_err(), "{c:.20}");
        }
        // JSON valido ma con FEN illegale
        let mut s = sc(); s.fen = "8/8/8/8/8/8/8/8 w - - 0 1".into();
        let raw = format!("{CODE_PREFIX}{}", b64_encode(&serde_json::to_vec(&s).unwrap()));
        assert!(decode(&raw).is_err());
    }

    #[test]
    fn goals() {
        let win3 = Goal::Win { within: Some(3) };
        assert_eq!(evaluate(win3, End::UserWon, 3, false), Verdict::Success);
        assert_eq!(evaluate(win3, End::UserWon, 4, false), Verdict::Failure { reason: "too_slow" });
        assert_eq!(evaluate(win3, End::Ongoing, 3, false), Verdict::Failure { reason: "too_slow" });
        assert_eq!(evaluate(win3, End::Ongoing, 2, false), Verdict::Continue);
        assert_eq!(evaluate(win3, End::Drawn, 1, false), Verdict::Failure { reason: "drawn" });
        assert_eq!(evaluate(Goal::Win { within: None }, End::Ongoing, 99, false), Verdict::Continue);
        let hold = Goal::Survive { moves: 10 };
        assert_eq!(evaluate(hold, End::Ongoing, 9, false), Verdict::Continue);
        assert_eq!(evaluate(hold, End::Ongoing, 10, false), Verdict::Success);
        assert_eq!(evaluate(hold, End::Drawn, 2, false), Verdict::Success);
        assert_eq!(evaluate(hold, End::UserLost, 5, false), Verdict::Failure { reason: "lost" });
        assert_eq!(evaluate(hold, End::Ongoing, 5, true), Verdict::Failure { reason: "timeout" });
    }

    #[test]
    fn save_list_remove_and_progress() {
        let c = db::open_in_memory().unwrap();
        let id = save(&c, &sc()).unwrap();
        let l = list(&c).unwrap();
        assert_eq!((l.len(), l[0].id.as_str(), l[0].scenario.name.as_str()), (1, id.as_str(), "Back rank"));
        let mut bad_s = sc(); bad_s.fen = "x".into();
        assert!(save(&c, &bad_s).is_err());
        remove(&c, &id).unwrap();
        assert!(list(&c).unwrap().is_empty());

        record_attempt(&c, "mates-1", false).unwrap();
        record_attempt(&c, "mates-1", true).unwrap();
        record_attempt(&c, "mates-1", false).unwrap();
        let p = progress(&c).unwrap();
        assert_eq!((p[0].attempts, p[0].completed), (3, true), "completion is never lost by a later failed attempt");
        assert!(record_attempt(&c, "../x", true).is_err());
        record_attempt(&c, "tactics/backrank", true).unwrap(); // id di capitolo "campagna/capitolo"
    }
}
