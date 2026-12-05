//! Tornei locali (gauntlet): l'utente affronta in sequenza bot di Elo crescente e stile diverso,
//! colori alternati. Tutto offline; i risultati sono salvati nel database e ripresi al riavvio.

use crate::error::{Error, Result};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

fn bad<T>(m: impl Into<String>) -> Result<T> { Err(Error::Data(m.into())) }

const NAMES: [&str; 15] = ["Aldo", "Bruna", "Carlo", "Dora", "Enzo", "Fulvia", "Gino", "Irma", "Livio", "Marta", "Nino", "Olga", "Piero", "Rita", "Sandro"];
const STYLES: [&str; 6] = ["neutral", "aggressive", "defensive", "positional", "tactical", "unpredictable"];

#[derive(Clone, Debug, Deserialize)]
pub struct Config {
    pub name: String,
    /// Numero di avversari = numero di partite (2..=15).
    pub opponents: u32,
    pub elo_start: u32,
    pub elo_step: u32,
    /// L'utente ha il Bianco nella prima partita (poi alterna).
    pub user_white_first: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Opponent { pub name: String, pub elo: u32, pub style: String }

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Outcome { Win, Draw, Loss }

impl Outcome {
    pub fn parse(s: &str) -> Option<Self> { match s { "win" => Some(Self::Win), "draw" => Some(Self::Draw), "loss" => Some(Self::Loss), _ => None } }
    fn points(self) -> f64 { match self { Self::Win => 1.0, Self::Draw => 0.5, Self::Loss => 0.0 } }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Data { opponents: Vec<Opponent>, user_white_first: bool, results: Vec<Option<Outcome>> }

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Standings {
    pub played: u32,
    pub total: u32,
    pub points: f64,
    pub wins: u32,
    pub draws: u32,
    pub losses: u32,
    pub complete: bool,
    /// Elo di prestazione sulle partite giocate (None se nessuna).
    pub performance: Option<i32>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Tournament {
    pub id: String,
    pub name: String,
    pub created_at: String,
    pub opponents: Vec<Opponent>,
    /// Colore dell'utente in ogni partita ("white" | "black").
    pub colors: Vec<String>,
    pub results: Vec<Option<Outcome>>,
    pub standings: Standings,
}

pub fn generate(cfg: &Config) -> Result<Vec<Opponent>> {
    if cfg.name.trim().is_empty() || cfg.name.chars().count() > 80 { return bad("the name must be 1–80 characters"); }
    if !(2..=15).contains(&cfg.opponents) { return bad("a tournament needs between 2 and 15 opponents"); }
    if !(500..=3600).contains(&cfg.elo_start) { return bad("starting Elo must be between 500 and 3600"); }
    if cfg.elo_step > 400 { return bad("the Elo step must be at most 400"); }
    Ok((0..cfg.opponents as usize).map(|i| Opponent {
        name: NAMES[i].into(),
        elo: (cfg.elo_start + cfg.elo_step * i as u32).min(3600),
        style: STYLES[i % STYLES.len()].into(),
    }).collect())
}

fn colors(n: usize, white_first: bool) -> Vec<String> {
    (0..n).map(|i| if (i % 2 == 0) == white_first { "white" } else { "black" }.to_string()).collect()
}

/// Elo di prestazione: media degli avversari + dp(percentuale), con ±800 agli estremi.
pub fn performance(elos: &[u32], points: f64) -> Option<i32> {
    if elos.is_empty() { return None; }
    let avg = elos.iter().map(|&e| e as f64).sum::<f64>() / elos.len() as f64;
    let p = points / elos.len() as f64;
    let dp = if p <= 0.0 { -800.0 } else if p >= 1.0 { 800.0 } else { (-400.0 * (1.0 / p - 1.0).log10()).clamp(-800.0, 800.0) };
    Some((avg + dp).round() as i32)
}

fn standings(d: &Data) -> Standings {
    let done: Vec<(usize, Outcome)> = d.results.iter().enumerate().filter_map(|(i, r)| r.map(|o| (i, o))).collect();
    let points: f64 = done.iter().map(|(_, o)| o.points()).sum();
    let elos: Vec<u32> = done.iter().map(|(i, _)| d.opponents[*i].elo).collect();
    let c = |o: Outcome| done.iter().filter(|(_, x)| *x == o).count() as u32;
    Standings { played: done.len() as u32, total: d.opponents.len() as u32, points, wins: c(Outcome::Win), draws: c(Outcome::Draw), losses: c(Outcome::Loss), complete: done.len() == d.opponents.len(), performance: performance(&elos, points) }
}

fn build(id: String, name: String, created_at: String, d: Data) -> Tournament {
    let st = standings(&d);
    Tournament { id, name, created_at, colors: colors(d.opponents.len(), d.user_white_first), opponents: d.opponents, results: d.results, standings: st }
}

pub fn create(conn: &Connection, cfg: &Config) -> Result<Tournament> {
    let opponents = generate(cfg)?;
    let n: i64 = conn.query_row("SELECT count(*) FROM tournaments", [], |r| r.get(0))?;
    if n >= 200 { return bad("too many tournaments (200 max): delete some first"); }
    let id: String = conn.query_row("SELECT lower(hex(randomblob(6)))", [], |r| r.get(0))?;
    let d = Data { results: vec![None; opponents.len()], opponents, user_white_first: cfg.user_white_first };
    let name = cfg.name.trim().to_string();
    conn.execute("INSERT INTO tournaments(id, name, data) VALUES (?1, ?2, ?3)", params![id, name, serde_json::to_string(&d).map_err(|e| Error::Data(e.to_string()))?])?;
    get(conn, &id)
}

pub fn get(conn: &Connection, id: &str) -> Result<Tournament> {
    let (name, created, data): (String, String, String) = conn
        .query_row("SELECT name, created_at, data FROM tournaments WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .map_err(|_| Error::Data("tournament not found".into()))?;
    let d: Data = serde_json::from_str(&data).map_err(|_| Error::Data("tournament data is corrupted".into()))?;
    if d.results.len() != d.opponents.len() { return bad("tournament data is corrupted"); }
    Ok(build(id.into(), name, created, d))
}

pub fn list(conn: &Connection) -> Result<Vec<Tournament>> {
    let mut st = conn.prepare("SELECT id FROM tournaments ORDER BY created_at DESC, id")?;
    let ids: Vec<String> = st.query_map([], |r| r.get(0))?.collect::<std::result::Result<_, _>>()?;
    Ok(ids.iter().filter_map(|i| get(conn, i).ok()).collect())
}

/// Registra l'esito della prossima partita: i turni si giocano in ordine e un risultato non si cambia.
pub fn record(conn: &Connection, id: &str, round: u32, outcome: Outcome) -> Result<Tournament> {
    let t = get(conn, id)?;
    let next = t.results.iter().position(|r| r.is_none());
    if next != Some(round as usize) { return bad("that round is not the next one to play"); }
    let mut d = Data { opponents: t.opponents.clone(), user_white_first: t.colors[0] == "white", results: t.results.clone() };
    d.results[round as usize] = Some(outcome);
    conn.execute("UPDATE tournaments SET data = ?2 WHERE id = ?1", params![id, serde_json::to_string(&d).map_err(|e| Error::Data(e.to_string()))?])?;
    get(conn, id)
}

pub fn remove(conn: &Connection, id: &str) -> Result<()> {
    conn.execute("DELETE FROM tournaments WHERE id = ?1", [id])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn cfg() -> Config { Config { name: "Test".into(), opponents: 5, elo_start: 1400, elo_step: 100, user_white_first: false } }
    fn conn() -> Connection { let mut c = Connection::open_in_memory().unwrap(); crate::db::migrate(&mut c).unwrap(); c }

    #[test]
    fn opponents_rise_in_strength_with_varied_styles() {
        let o = generate(&cfg()).unwrap();
        assert_eq!(o.iter().map(|x| x.elo).collect::<Vec<_>>(), vec![1400, 1500, 1600, 1700, 1800]);
        assert_eq!(o.iter().map(|x| x.style.as_str()).collect::<std::collections::HashSet<_>>().len(), 5);
        assert_eq!(colors(4, false), ["black", "white", "black", "white"]);
    }

    #[test]
    fn config_is_validated() {
        let mut c = cfg(); c.opponents = 1; assert!(generate(&c).is_err());
        let mut c = cfg(); c.opponents = 16; assert!(generate(&c).is_err());
        let mut c = cfg(); c.name = "  ".into(); assert!(generate(&c).is_err());
        let mut c = cfg(); c.elo_start = 100; assert!(generate(&c).is_err());
        let mut c = cfg(); c.elo_step = 1000; assert!(generate(&c).is_err());
        let mut c = cfg(); c.elo_start = 3500; c.elo_step = 400; assert!(generate(&c).unwrap().iter().all(|o| o.elo <= 3600));
    }

    #[test]
    fn rounds_are_recorded_in_order_and_persist() {
        let c = conn();
        let t = create(&c, &cfg()).unwrap();
        assert!(record(&c, &t.id, 1, Outcome::Win).is_err(), "cannot skip a round");
        record(&c, &t.id, 0, Outcome::Win).unwrap();
        assert!(record(&c, &t.id, 0, Outcome::Loss).is_err(), "cannot change a result");
        record(&c, &t.id, 1, Outcome::Draw).unwrap();
        let t = get(&c, &t.id).unwrap();
        assert_eq!((t.standings.played, t.standings.points, t.standings.wins, t.standings.draws), (2, 1.5, 1, 1));
        assert!(!t.standings.complete);
        for r in 2..5 { record(&c, &t.id, r, Outcome::Loss).unwrap(); }
        assert!(get(&c, &t.id).unwrap().standings.complete);
        assert!(record(&c, &t.id, 5, Outcome::Win).is_err());
        assert_eq!(list(&c).unwrap().len(), 1);
        remove(&c, &t.id).unwrap();
        assert!(list(&c).unwrap().is_empty());
    }

    #[test]
    fn performance_rating_behaves() {
        assert_eq!(performance(&[], 0.0), None);
        assert_eq!(performance(&[1500, 1500], 1.0), Some(1500)); // 50%
        assert_eq!(performance(&[1500, 1500], 2.0), Some(2300));
        assert_eq!(performance(&[1500, 1500], 0.0), Some(700));
        assert!(performance(&[1500], 0.75).unwrap() > 1500);
    }
}
