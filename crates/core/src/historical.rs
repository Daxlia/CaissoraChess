//! Archivio storico: parser PGN tollerante, importazione con provenienza/licenza e ricerca.
//! Le mosse di ogni partita vengono rigiocate con le regole: partite illegali o con posizione di partenza
//! non standard sono scartate e contate, mai salvate. I file scaricati non vengono modificati.

use crate::chess::Board;
use crate::error::{Error, Result};
use rusqlite::{params, params_from_iter, types::Value, Connection};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Read};

pub const CURATED_PGN: &str = include_str!("../data/curated.pgn");
pub const MAX_DECOMPRESSED: u64 = 2 * 1024 * 1024 * 1024;
const MAX_PLIES: usize = 700;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RawGame { pub tags: Vec<(String, String)>, pub movetext: String }

impl RawGame {
    pub fn tag(&self, k: &str) -> Option<&str> { self.tags.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str()) }
}

#[derive(Clone, Debug, Default, Serialize, PartialEq, Eq)]
pub struct ParseStats { pub games: u32, pub skipped: u32 }

fn parse_tag(line: &str) -> Option<(String, String)> {
    let l = line.trim();
    let inner = l.strip_prefix('[')?.strip_suffix(']')?;
    let (name, rest) = inner.split_once(char::is_whitespace)?;
    let v = rest.trim().strip_prefix('"')?.strip_suffix('"')?;
    if name.is_empty() || name.len() > 40 || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') { return None; }
    Some((name.to_string(), v.replace("\\\"", "\"").replace("\\\\", "\\").chars().take(300).collect()))
}

/// Legge un flusso PGN e chiama `on_game` per ogni partita. Mai più di una partita in memoria.
pub fn read_pgn<R: BufRead>(r: R, mut on_game: impl FnMut(RawGame) -> Result<()>) -> Result<()> {
    let mut cur = RawGame::default();
    let mut in_moves = false;
    let flush = |g: &mut RawGame, on: &mut dyn FnMut(RawGame) -> Result<()>| -> Result<()> {
        if !g.tags.is_empty() || !g.movetext.trim().is_empty() { on(std::mem::take(g))?; } Ok(())
    };
    for line in r.lines() {
        let line = line.map_err(|e| Error::Data(format!("pgn read: {e}")))?;
        let t = line.trim();
        if t.starts_with('[') && !in_moves_open(&cur.movetext) {
            if in_moves { flush(&mut cur, &mut on_game)?; in_moves = false; }
            if let Some(tag) = parse_tag(t) { if cur.tags.len() < 60 { cur.tags.push(tag); } }
            continue;
        }
        if t.is_empty() { if !cur.movetext.trim().is_empty() { in_moves = true; } continue; }
        if cur.movetext.len() < 200_000 { cur.movetext.push_str(t); cur.movetext.push(' '); }
        in_moves = true;
    }
    flush(&mut cur, &mut on_game)
}

/// Dentro un commento `{...}` una riga che inizia per `[` non è un tag.
fn in_moves_open(text: &str) -> bool {
    let (mut open, mut depth) = (false, 0i32);
    for c in text.chars() { match c { '{' if depth == 0 => open = true, '}' if depth == 0 => open = false, _ => {} } if c == '(' && !open { depth += 1 } if c == ')' && !open { depth -= 1 } }
    open
}

/// Estrae le mosse SAN: toglie commenti, varianti, NAG, numeri di mossa e risultato.
pub fn san_tokens(movetext: &str) -> Vec<String> {
    let mut out = String::new();
    let (mut brace, mut paren, mut line_c) = (false, 0i32, false);
    for c in movetext.chars() {
        if line_c { if c == '\n' { line_c = false; } continue; }
        if brace { if c == '}' { brace = false; } continue; }
        match c { '{' => brace = true, ';' => line_c = true, '(' => paren += 1, ')' => paren = (paren - 1).max(0), _ if paren > 0 => {}, _ => out.push(c) }
    }
    out.split_whitespace().filter_map(|tok| {
        if matches!(tok, "1-0" | "0-1" | "1/2-1/2" | "*" | "-" | "½-½") { return None; }
        // "12.e4" → "e4", "12..." → "": si toglie il numero solo se seguito da un punto
        let tok = match tok.find('.') { Some(i) if tok[..i].bytes().all(|b| b.is_ascii_digit()) => tok[i..].trim_start_matches('.'), _ => tok };
        if tok.is_empty() || tok.starts_with('$') { return None; }
        Some(tok.trim_end_matches(['!', '?']).to_string())
    }).collect()
}

#[derive(Clone, Debug)]
pub struct ParsedGame {
    pub event: String, pub site: String, pub date: String, pub round: String, pub white: String, pub black: String, pub result: String,
    pub white_elo: Option<i64>, pub black_elo: Option<i64>, pub eco: String, pub opening: String, pub note: String, pub url: String,
    pub moves_uci: Vec<String>, pub source_ref: String,
}

/// Converte una partita grezza; `Err` = da scartare.
pub fn to_game(raw: &RawGame) -> Result<ParsedGame> {
    if raw.tag("FEN").is_some() || raw.tag("SetUp") == Some("1") { return Err(Error::Data("non-standard start position".into())); }
    if matches!(raw.tag("Variant"), Some(v) if !v.eq_ignore_ascii_case("standard")) { return Err(Error::Data("variant".into())); }
    let sans = san_tokens(&raw.movetext);
    if sans.is_empty() || sans.len() > MAX_PLIES { return Err(Error::Data("no moves or too long".into())); }
    let mut b = Board::default();
    let mut uci = Vec::with_capacity(sans.len());
    for s in &sans {
        uci.push(b.play_san(s)?); // restituisce la mossa in UCI
    }
    let g = |k: &str| raw.tag(k).unwrap_or("").to_string();
    let result = match raw.tag("Result").unwrap_or("*") { r @ ("1-0" | "0-1" | "1/2-1/2") => r.to_string(), _ => "*".to_string() };
    let elo = |k: &str| raw.tag(k).and_then(|v| v.parse::<i64>().ok()).filter(|e| (0..=4000).contains(e));
    let url = raw.tag("GameURL").or(raw.tag("Site")).filter(|u| u.starts_with("https://")).unwrap_or("").to_string();
    let (white, black) = (g("White"), g("Black"));
    if white.is_empty() || black.is_empty() { return Err(Error::Data("missing players".into())); }
    let mut h = Sha256::new();
    for part in [&g("Event"), &g("Date"), &g("Round"), &white, &black, &uci.join(" ")] { h.update(part.as_bytes()); h.update([0]); }
    let source_ref = if url.is_empty() { format!("h:{}", hex(&h.finalize()[..10])) } else { url.clone() };
    Ok(ParsedGame { event: g("Event"), site: g("Site"), date: g("Date"), round: g("Round"), white, black, result,
        white_elo: elo("WhiteElo"), black_elo: elo("BlackElo"), eco: g("ECO"), opening: g("Opening"), note: g("Note"), url, moves_uci: uci, source_ref })
}

fn hex(b: &[u8]) -> String { b.iter().map(|x| format!("{x:02x}")).collect() }

#[derive(Clone, Debug)]
pub struct Source<'a> { pub id: &'a str, pub name: &'a str, pub licence: &'a str, pub licence_url: &'a str, pub url: &'a str, pub attribution: &'a str, pub bytes: u64, pub sha256: &'a str }

/// Importa tutte le partite valide del flusso PGN come `source`. Sostituisce l'importazione precedente della stessa fonte.
pub fn import_pgn<R: BufRead>(conn: &mut Connection, src: &Source, r: R) -> Result<ParseStats> {
    let tx = conn.transaction()?;
    tx.execute("DELETE FROM hist_sources WHERE id = ?1", [src.id])?;
    tx.execute("INSERT INTO hist_sources(id, name, licence, licence_url, url, attribution, bytes, sha256, games) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,0)",
        params![src.id, src.name, src.licence, src.licence_url, src.url, src.attribution, src.bytes as i64, src.sha256])?;
    let mut stats = ParseStats::default();
    {
        let mut ins = tx.prepare("INSERT OR IGNORE INTO hist_games(source, source_ref, event, site, date, round, white, black, result, white_elo, black_elo, eco, opening, note, url, moves_uci, plies)
            VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17)")?;
        read_pgn(r, |raw| {
            match to_game(&raw) {
                Ok(g) => {
                    let n = ins.execute(params![src.id, g.source_ref, g.event, g.site, g.date, g.round, g.white, g.black, g.result, g.white_elo, g.black_elo, g.eco, g.opening, g.note, g.url, g.moves_uci.join(" "), g.moves_uci.len() as i64])?;
                    if n == 1 { stats.games += 1 } else { stats.skipped += 1 }
                }
                Err(_) => stats.skipped += 1,
            }
            Ok(())
        })?;
    }
    if stats.games == 0 { return Err(Error::Data("no valid games in the file".into())); }
    tx.execute("UPDATE hist_sources SET games = ?2, skipped = ?3 WHERE id = ?1", params![src.id, stats.games, stats.skipped])?;
    tx.commit()?;
    Ok(stats)
}

pub fn import_zst_file(conn: &mut Connection, src: &Source, path: &std::path::Path) -> Result<ParseStats> {
    let f = std::fs::File::open(path)?;
    let dec = zstd::stream::read::Decoder::new(f).map_err(|e| Error::Data(format!("zstd: {e}")))?;
    import_pgn(conn, src, BufReader::new(dec.take(MAX_DECOMPRESSED)))
}

pub const CURATED_ID: &str = "curated";

/// Inserisce (una sola volta) le partite celebri incluse nell'app.
pub fn ensure_curated(conn: &mut Connection) -> Result<()> {
    let have: i64 = conn.query_row("SELECT count(*) FROM hist_sources WHERE id = ?1", [CURATED_ID], |r| r.get(0))?;
    if have > 0 { return Ok(()); }
    import_pgn(conn, &Source {
        id: CURATED_ID, name: "Famous games (included)", licence: "Public domain (game moves are facts, no annotations included)",
        licence_url: "https://creativecommons.org/publicdomain/mark/1.0/", url: "", attribution: "Moves transcribed from the standard published scores and validated move by move with the rules engine.", bytes: 0, sha256: "",
    }, BufReader::new(CURATED_PGN.as_bytes()))?;
    Ok(())
}

pub const BROADCAST_LICENCE: &str = "CC BY-SA 4.0";
pub const BROADCAST_LICENCE_URL: &str = "https://creativecommons.org/licenses/by-sa/4.0/";

pub fn broadcast_url(month: &str) -> Result<String> {
    valid_month(month)?;
    Ok(format!("https://database.lichess.org/broadcast/lichess_db_broadcast_{month}.pgn.zst"))
}

pub fn valid_month(m: &str) -> Result<()> {
    let b = m.as_bytes();
    let ok = b.len() == 7 && b[4] == b'-' && b[..4].iter().chain(&b[5..]).all(u8::is_ascii_digit);
    let (y, mo): (u32, u32) = (m.get(..4).and_then(|v| v.parse().ok()).unwrap_or(0), m.get(5..).and_then(|v| v.parse().ok()).unwrap_or(0));
    if ok && (2020..=2100).contains(&y) && (1..=12).contains(&mo) { Ok(()) } else { Err(Error::Data(format!("invalid month `{m}`"))) }
}

pub fn broadcast_source_id(month: &str) -> String { format!("broadcast-{month}") }

// ------------------------------------------------------------------ ricerca

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Query {
    /// Cerca nei nomi dei giocatori e nell'evento.
    pub text: Option<String>,
    pub year_min: Option<i32>,
    pub year_max: Option<i32>,
    pub result: Option<String>,
    pub min_elo: Option<i64>,
    pub source: Option<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Summary {
    pub id: i64, pub source: String, pub event: String, pub date: String, pub white: String, pub black: String, pub result: String,
    pub white_elo: Option<i64>, pub black_elo: Option<i64>, pub opening: String, pub note: String, pub plies: u32,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct GameDetail {
    #[serde(flatten)] pub summary: Summary, pub site: String, pub round: String, pub eco: String, pub url: String, pub moves_uci: String,
    pub licence: String, pub licence_url: String, pub attribution: String, pub source_name: String,
}

fn like_escape(s: &str) -> String { s.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_") }

fn where_clause(q: &Query) -> Result<(String, Vec<Value>)> {
    let mut sql = String::from(" WHERE 1=1"); let mut a: Vec<Value> = vec![];
    if let Some(t) = q.text.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        if t.len() > 80 { return Err(Error::Data("search text too long".into())); }
        sql.push_str(" AND (g.white LIKE ?1x ESCAPE '\\' OR g.black LIKE ?1x ESCAPE '\\' OR g.event LIKE ?1x ESCAPE '\\')".replace("?1x", "?").as_str());
        let pat = format!("%{}%", like_escape(t)); for _ in 0..3 { a.push(Value::Text(pat.clone())); }
    }
    if let Some(y) = q.year_min { sql.push_str(" AND substr(g.date,1,4) >= ?"); a.push(Value::Text(format!("{y:04}"))); }
    if let Some(y) = q.year_max { sql.push_str(" AND substr(g.date,1,4) <= ?"); a.push(Value::Text(format!("{y:04}"))); }
    if let Some(r) = &q.result { if !matches!(r.as_str(), "1-0" | "0-1" | "1/2-1/2") { return Err(Error::Data("invalid result".into())); } sql.push_str(" AND g.result = ?"); a.push(Value::Text(r.clone())); }
    if let Some(e) = q.min_elo { sql.push_str(" AND max(coalesce(g.white_elo,0), coalesce(g.black_elo,0)) >= ?"); a.push(Value::Integer(e)); }
    if let Some(s) = &q.source { sql.push_str(" AND g.source = ?"); a.push(Value::Text(s.clone())); }
    Ok((sql, a))
}

pub fn count(conn: &Connection, q: &Query) -> Result<u64> {
    let (w, a) = where_clause(q)?;
    Ok(conn.query_row(&format!("SELECT count(*) FROM hist_games g{w}"), params_from_iter(a), |r| r.get::<_, i64>(0))? as u64)
}

fn row_summary(r: &rusqlite::Row) -> rusqlite::Result<Summary> {
    Ok(Summary { id: r.get(0)?, source: r.get(1)?, event: r.get(2)?, date: r.get(3)?, white: r.get(4)?, black: r.get(5)?, result: r.get(6)?, white_elo: r.get(7)?, black_elo: r.get(8)?, opening: r.get(9)?, note: r.get(10)?, plies: r.get(11)? })
}
const COLS: &str = "g.id, g.source, g.event, g.date, g.white, g.black, g.result, g.white_elo, g.black_elo, g.opening, g.note, g.plies";

pub fn list(conn: &Connection, q: &Query, limit: usize, offset: usize) -> Result<Vec<Summary>> {
    let (w, mut a) = where_clause(q)?;
    a.push(Value::Integer(limit.min(200) as i64)); a.push(Value::Integer(offset as i64));
    let mut st = conn.prepare(&format!("SELECT {COLS} FROM hist_games g{w} ORDER BY max(coalesce(g.white_elo,0), coalesce(g.black_elo,0)) DESC, g.date DESC, g.id LIMIT ? OFFSET ?"))?;
    let v = st.query_map(params_from_iter(a), row_summary)?.collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(v)
}

pub fn get(conn: &Connection, id: i64) -> Result<Option<GameDetail>> {
    let r = conn.query_row(&format!("SELECT {COLS}, g.site, g.round, g.eco, g.url, g.moves_uci, s.licence, s.licence_url, s.attribution, s.name FROM hist_games g JOIN hist_sources s ON s.id = g.source WHERE g.id = ?1"), [id], |r| {
        Ok(GameDetail { summary: row_summary(r)?, site: r.get(12)?, round: r.get(13)?, eco: r.get(14)?, url: r.get(15)?, moves_uci: r.get(16)?, licence: r.get(17)?, licence_url: r.get(18)?, attribution: r.get(19)?, source_name: r.get(20)? })
    });
    match r { Ok(g) => Ok(Some(g)), Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None), Err(e) => Err(e.into()) }
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct SourceInfo { pub id: String, pub name: String, pub licence: String, pub licence_url: String, pub url: String, pub games: u32, pub skipped: u32 }

pub fn sources(conn: &Connection) -> Result<Vec<SourceInfo>> {
    let mut st = conn.prepare("SELECT id, name, licence, licence_url, url, games, skipped FROM hist_sources ORDER BY id")?;
    let v = st.query_map([], |r| Ok(SourceInfo { id: r.get(0)?, name: r.get(1)?, licence: r.get(2)?, licence_url: r.get(3)?, url: r.get(4)?, games: r.get(5)?, skipped: r.get(6)? }))?.collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(v)
}

pub fn remove_source(conn: &Connection, id: &str) -> Result<()> {
    if id == CURATED_ID { return Err(Error::Data("the included games cannot be removed".into())); }
    conn.execute("DELETE FROM hist_sources WHERE id = ?1", [id])?; Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    fn conn() -> (tempfile::TempDir, Connection) { let d = tempfile::tempdir().unwrap(); let c = db::open(&d.path().join("t.db")).unwrap(); (d, c) }

    #[test]
    fn every_curated_game_is_legal_and_ends_as_declared() {
        let mut n = 0;
        read_pgn(BufReader::new(CURATED_PGN.as_bytes()), |raw| {
            let g = to_game(&raw).unwrap_or_else(|e| panic!("{:?}: {e}", raw.tag("Note")));
            let mut b = Board::default();
            for m in &g.moves_uci { b.play_uci(m).unwrap(); }
            let declared = raw.tag("Result").unwrap();
            match (b.status(), declared) {
                (crate::chess::GameStatus::Checkmate { winner }, r) => assert_eq!((winner == crate::chess::Side::White, r), (r == "1-0", r), "{:?}", raw.tag("Note")),
                (_, r) => assert!(matches!(r, "1-0" | "0-1"), "{:?} ends without mate and must be a resignation", raw.tag("Note")),
            }
            n += 1; Ok(())
        }).unwrap();
        assert_eq!(n, 9);
    }

    #[test]
    fn san_tokens_strip_comments_variations_nags_and_numbers() {
        let t = "1.e4 {[%clk 0:03:00] a comment with ( paren} e5 $1 2. Nf3 (2. f4 exf4 {x}) Nc6 3... Bb5!? ; line comment\n a6 1-0";
        assert_eq!(san_tokens(t), ["e4", "e5", "Nf3", "Nc6", "Bb5", "a6"]);
        assert_eq!(san_tokens("1.d4 d5 2.c4 *"), ["d4", "d5", "c4"]);
        assert_eq!(san_tokens("1. e4 e5 1/2-1/2"), ["e4", "e5"]);
    }

    #[test]
    fn reads_multiple_games_even_with_bracket_lines_inside_comments() {
        let pgn = "[Event \"A\"]\n[White \"W1\"]\n[Black \"B1\"]\n[Result \"1-0\"]\n\n1. e4 {note\n[not a tag]\n} e5 1-0\n\n\n[Event \"B\"]\n[White \"W2\"]\n[Black \"B2\"]\n[Result \"0-1\"]\n\n1. d4 d5 0-1\n";
        let mut games = vec![]; read_pgn(BufReader::new(pgn.as_bytes()), |g| { games.push(g); Ok(()) }).unwrap();
        assert_eq!(games.len(), 2);
        assert_eq!(san_tokens(&games[0].movetext), ["e4", "e5"]);
        assert_eq!(games[1].tag("White"), Some("W2"));
    }

    #[test]
    fn import_skips_illegal_variants_and_duplicates_and_keeps_provenance() {
        let (_d, mut c) = conn();
        let pgn = "[Event \"Ok\"]\n[White \"A\"]\n[Black \"B\"]\n[Result \"1-0\"]\n[WhiteElo \"2700\"]\n[GameURL \"https://lichess.org/broadcast/x/round-1/aaaa/bbbb\"]\n\n1. e4 e5 2. Nf3 1-0\n\n\
            [Event \"Illegal\"]\n[White \"A\"]\n[Black \"B\"]\n\n1. e4 e4 *\n\n\
            [Event \"Fen\"]\n[White \"A\"]\n[Black \"B\"]\n[FEN \"8/8/8/8/8/8/8/K6k w - - 0 1\"]\n\n1. Kb2 *\n\n\
            [Event \"Dup\"]\n[White \"A\"]\n[Black \"B\"]\n[GameURL \"https://lichess.org/broadcast/x/round-1/aaaa/bbbb\"]\n\n1. d4 *\n";
        let src = Source { id: "broadcast-2024-01", name: "Lichess Broadcasts 2024-01", licence: BROADCAST_LICENCE, licence_url: BROADCAST_LICENCE_URL, url: "https://database.lichess.org/", attribution: "Lichess", bytes: 10, sha256: "ab" };
        let st = import_pgn(&mut c, &src, BufReader::new(pgn.as_bytes())).unwrap();
        assert_eq!(st, ParseStats { games: 1, skipped: 3 });
        let l = list(&c, &Query::default(), 10, 0).unwrap();
        assert_eq!(l.len(), 1);
        let g = get(&c, l[0].id).unwrap().unwrap();
        assert_eq!((g.licence.as_str(), g.moves_uci.as_str()), ("CC BY-SA 4.0", "e2e4 e7e5 g1f3"));
        assert!(g.url.starts_with("https://lichess.org/broadcast"));
        // re-import replaces, does not duplicate
        import_pgn(&mut c, &src, BufReader::new(pgn.as_bytes())).unwrap();
        assert_eq!(count(&c, &Query::default()).unwrap(), 1);
        remove_source(&c, "broadcast-2024-01").unwrap();
        assert_eq!(count(&c, &Query::default()).unwrap(), 0);
    }

    #[test]
    fn curated_search_filters_and_cannot_be_removed() {
        let (_d, mut c) = conn();
        ensure_curated(&mut c).unwrap(); ensure_curated(&mut c).unwrap();
        assert_eq!(count(&c, &Query::default()).unwrap(), 9);
        assert_eq!(count(&c, &Query { text: Some("kasparov".into()), ..Default::default() }).unwrap(), 2);
        assert_eq!(count(&c, &Query { year_min: Some(1990), ..Default::default() }).unwrap(), 2);
        assert_eq!(count(&c, &Query { result: Some("0-1".into()), ..Default::default() }).unwrap(), 1);
        assert_eq!(count(&c, &Query { text: Some("100%".into()), ..Default::default() }).unwrap(), 0, "LIKE wildcards are escaped");
        assert!(count(&c, &Query { result: Some("x".into()), ..Default::default() }).is_err());
        assert!(remove_source(&c, CURATED_ID).is_err());
    }

    #[test]
    fn zstd_import_and_month_validation() {
        let (d, mut c) = conn();
        let p = d.path().join("m.pgn.zst");
        std::fs::write(&p, zstd::encode_all(CURATED_PGN.as_bytes(), 3).unwrap()).unwrap();
        let src = Source { id: "broadcast-2025-02", name: "n", licence: BROADCAST_LICENCE, licence_url: BROADCAST_LICENCE_URL, url: "u", attribution: "a", bytes: 1, sha256: "x" };
        assert_eq!(import_zst_file(&mut c, &src, &p).unwrap().games, 9);
        let bad = d.path().join("bad.zst"); std::fs::write(&bad, b"nope").unwrap();
        assert!(import_zst_file(&mut c, &Source { id: "broadcast-2025-03", ..src.clone() }, &bad).is_err());
        assert_eq!(broadcast_url("2026-10").unwrap(), "https://database.lichess.org/broadcast/lichess_db_broadcast_2026-10.pgn.zst");
        for bad in ["2026-13", "2019-01", "26-10", "2026/10", "../etc/p"] { assert!(valid_month(bad).is_err(), "{bad}"); }
    }
}
