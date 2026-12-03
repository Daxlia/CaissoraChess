//! Backup e ripristino `.caissora`: un archivio ZIP con i dati dell'utente (partite, impostazioni,
//! repertorio, progressi dei puzzle, temi installati). I dataset scaricabili non ne fanno parte.
//!
//! Il ripristino valida tutto prima di toccare il database e sostituisce le tabelle in una sola transazione.

use crate::error::{Error, Result};
use crate::theme;
use rusqlite::{types::Value, Connection};
use serde::Serialize;
use serde_json::{json, Map, Value as Json};
use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};
use std::path::Path;

pub const FORMAT: &str = "caissora-backup";
pub const VERSION: u64 = 1;
const MAX_ENTRY: u64 = 256 * 1024 * 1024;
const MAX_ENTRIES: usize = 2_000;

/// Tabelle dell'utente, in ordine di ripristino (nessuna dipende da un'altra del backup).
/// `Some(col)` = chiave esterna verso `openings(id)`: le righe senza l'apertura vengono saltate.
const TABLES: &[(&str, Option<&str>)] = &[
    ("settings", None),
    ("saved_openings", Some("opening_id")),
    ("games", None),
    ("puzzle_saved", None),
    ("puzzle_attempts", None),
    ("memory_cards", Some("opening_id")),
    ("memory_recognition", Some("opening_id")),
    ("scenarios", None),
    ("scenario_progress", None),
    ("tournaments", None),
];

/// Tabelle introdotte dopo la prima versione del formato: un backup più vecchio può non averle (restano intatte).
const OPTIONAL: &[&str] = &["scenarios", "scenario_progress", "tournaments"];

fn bad<T>(m: impl Into<String>) -> Result<T> { Err(Error::Data(m.into())) }
fn zerr(e: impl std::fmt::Display) -> Error { Error::Data(format!("backup archive: {e}")) }

fn columns(conn: &Connection, table: &str) -> Result<Vec<String>> {
    let mut st = conn.prepare(&format!("SELECT name FROM pragma_table_info('{table}') ORDER BY cid"))?;
    let v = st.query_map([], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<_>>()?;
    Ok(v)
}

fn dump_table(conn: &Connection, table: &str) -> Result<Vec<Json>> {
    let cols = columns(conn, table)?;
    let mut st = conn.prepare(&format!("SELECT {} FROM {table}", cols.iter().map(|c| format!("\"{c}\"")).collect::<Vec<_>>().join(", ")))?;
    let rows = st.query_map([], |r| {
        let mut m = Map::new();
        for (i, c) in cols.iter().enumerate() {
            let v: Value = r.get(i)?;
            m.insert(c.clone(), match v {
                Value::Null => Json::Null,
                Value::Integer(n) => json!(n),
                Value::Real(f) => json!(f),
                Value::Text(s) => json!(s),
                Value::Blob(_) => Json::Null,
            });
        }
        Ok(Json::Object(m))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Crea l'archivio in memoria. `created` = data ISO (passata dal chiamante per i test).
pub fn export(conn: &Connection, data_dir: &Path, created: &str) -> Result<Vec<u8>> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let mut counts = Map::new();
    let put = |zip: &mut zip::ZipWriter<Cursor<Vec<u8>>>, name: &str, data: &[u8]| -> Result<()> {
        zip.start_file(name, opts).map_err(zerr)?;
        zip.write_all(data)?;
        Ok(())
    };
    for (t, _) in TABLES {
        let rows = dump_table(conn, t)?;
        counts.insert((*t).to_string(), json!(rows.len()));
        put(&mut zip, &format!("data/{t}.json"), &serde_json::to_vec(&rows).map_err(zerr)?)?;
    }
    let mut themes = 0;
    for t in theme::list(conn)? {
        let dir = theme::themes_dir(data_dir).join(&t.id);
        if dir.is_dir() {
            put(&mut zip, &format!("themes/{}.cctheme", t.id), &theme::pack_dir(&dir)?)?;
            themes += 1;
        }
    }
    counts.insert("themes".into(), json!(themes));
    let manifest = json!({ "format": FORMAT, "version": VERSION, "app": "CaissoraChess", "created": created, "counts": counts });
    put(&mut zip, "manifest.json", &serde_json::to_vec_pretty(&manifest).map_err(zerr)?)?;
    Ok(zip.finish().map_err(zerr)?.into_inner())
}

#[derive(Debug, Default, Serialize)]
pub struct Report {
    pub created: String,
    pub restored: BTreeMap<String, usize>,
    /// Righe saltate perché l'apertura collegata non è installata su questo dispositivo.
    pub skipped: usize,
    pub themes: usize,
    pub themes_failed: Vec<String>,
}

fn read_entry<R: Read + std::io::Seek>(z: &mut zip::ZipArchive<R>, name: &str) -> Result<Vec<u8>> {
    let f = z.by_name(name).map_err(|_| Error::Data(format!("backup is missing `{name}`")))?;
    if f.size() > MAX_ENTRY { return bad(format!("`{name}` is too large")); }
    let mut buf = Vec::new();
    f.take(MAX_ENTRY).read_to_end(&mut buf)?;
    Ok(buf)
}

fn to_sql(v: &Json) -> Result<Value> {
    Ok(match v {
        Json::Null => Value::Null,
        Json::Bool(b) => Value::Integer(*b as i64),
        Json::Number(n) => n.as_i64().map(Value::Integer).or_else(|| n.as_f64().map(Value::Real)).ok_or_else(|| Error::Data("bad number".into()))?,
        Json::String(s) => Value::Text(s.clone()),
        _ => return bad("unsupported value in backup"),
    })
}

/// Ripristina un backup. `setting_keys` = impostazioni ammesse (le altre vengono ignorate).
/// Sostituisce il contenuto delle tabelle dell'utente; in caso di errore il database resta intatto.
pub fn import(conn: &mut Connection, data_dir: &Path, bytes: &[u8], setting_keys: &[&str], reserved_themes: &[&str]) -> Result<Report> {
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| Error::Data("this is not a .caissora backup".into()))?;
    if z.len() > MAX_ENTRIES { return bad("backup has too many entries"); }
    let manifest: Json = serde_json::from_slice(&read_entry(&mut z, "manifest.json")?).map_err(|_| Error::Data("backup manifest is not valid JSON".into()))?;
    if manifest["format"] != FORMAT { return bad("this is not a CaissoraChess backup"); }
    let version = manifest["version"].as_u64().unwrap_or(0);
    if version == 0 || version > VERSION { return bad(format!("backup version {version} is newer than this app supports ({VERSION})")); }

    // 1. Lettura e validazione completa prima di scrivere.
    let mut parsed: Vec<(&str, Vec<String>, Vec<Vec<Value>>, Option<usize>)> = vec![];
    for (t, fk) in TABLES {
        let name = format!("data/{t}.json");
        if OPTIONAL.contains(t) && z.by_name(&name).is_err() { continue; }
        let rows: Vec<Json> = serde_json::from_slice(&read_entry(&mut z, &name)?).map_err(|_| Error::Data(format!("`{t}` is not valid JSON")))?;
        let real = columns(conn, t)?;
        let mut cols: Vec<String> = vec![];
        let mut data = vec![];
        for r in &rows {
            let Json::Object(m) = r else { return bad(format!("`{t}` contains a row that is not an object")) };
            if cols.is_empty() {
                cols = m.keys().cloned().collect();
                if let Some(c) = cols.iter().find(|c| !real.contains(c)) { return bad(format!("`{t}` has unknown column `{c}`")); }
            } else if m.len() != cols.len() || cols.iter().any(|c| !m.contains_key(c)) {
                return bad(format!("`{t}` rows have different columns"));
            }
            data.push(cols.iter().map(|c| to_sql(&m[c])).collect::<Result<Vec<_>>>()?);
        }
        let fk_idx = fk.and_then(|f| cols.iter().position(|c| c == f));
        parsed.push((t, cols, data, fk_idx));
    }

    // 2. Sostituzione atomica.
    let mut report = Report { created: manifest["created"].as_str().unwrap_or("").to_string(), ..Default::default() };
    let tx = conn.transaction()?;
    for (t, cols, data, fk_idx) in &parsed {
        tx.execute(&format!("DELETE FROM {t}"), [])?;
        if cols.is_empty() { report.restored.insert((*t).into(), 0); continue; }
        let sql = format!("INSERT INTO {t} ({}) VALUES ({})", cols.iter().map(|c| format!("\"{c}\"")).collect::<Vec<_>>().join(","), vec!["?"; cols.len()].join(","));
        let key_idx = cols.iter().position(|c| c == "key");
        let mut ins = tx.prepare(&sql)?;
        let mut n = 0;
        for row in data {
            if *t == "settings" {
                if let Some(Value::Text(k)) = key_idx.map(|i| &row[i]) { if !setting_keys.contains(&k.as_str()) { continue; } }
            }
            if let Some(i) = fk_idx {
                let ok: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM openings WHERE id = ?1)", [&row[*i]], |r| r.get(0))?;
                if !ok { report.skipped += 1; continue; }
            }
            ins.execute(rusqlite::params_from_iter(row.iter()))?;
            n += 1;
        }
        report.restored.insert((*t).into(), n);
    }
    tx.commit()?;

    // 3. Temi: ogni pacchetto passa dalla stessa validazione di un'importazione manuale.
    let names: Vec<String> = (0..z.len()).filter_map(|i| z.by_index_raw(i).ok().and_then(|f| f.name().ok().map(|n| n.into_owned()))).filter(|n| n.starts_with("themes/") && n.ends_with(".cctheme")).collect();
    for n in names {
        let data = read_entry(&mut z, &n)?;
        match theme::install(conn, data_dir, &data, reserved_themes) { Ok(_) => report.themes += 1, Err(e) => report.themes_failed.push(format!("{n}: {e}")) }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{db, games, memory};
    use rusqlite::params;

    fn populated() -> Connection {
        let c = db::open_in_memory().unwrap();
        c.execute("INSERT INTO openings(id,eco,name,pgn,uci) VALUES (1,'C50','Italian Game','1. e4','e2e4 e7e5')", []).unwrap();
        for r in ["1-0", "0-1", "1/2-1/2"] {
            games::save(&c, &games::NewGame { opponent: "Stockfish", engine_elo: Some(1500), time_control: "10+0", user_is_white: true, result: r, moves_uci: "e2e4 e7e5" }).unwrap();
        }
        memory::add(&c, 1, "w", 1000).unwrap();
        memory::grade(&c, 1, "w", memory::Outcome::Failed, 1000).unwrap();
        memory::record_recognition(&c, 1, true).unwrap();
        db::set_setting(&c, "accent", "#ff0000").unwrap();
        db::set_setting(&c, "evil_key", "x").unwrap();
        c.execute("INSERT INTO puzzle_saved(id) VALUES ('abc')", []).unwrap();
        c
    }

    fn count(c: &Connection, t: &str) -> i64 { c.query_row(&format!("SELECT count(*) FROM {t}"), [], |r| r.get(0)).unwrap() }

    #[test]
    fn roundtrip_restores_everything_and_filters_settings() {
        let dir = tempfile::tempdir().unwrap();
        let src = populated();
        let bytes = export(&src, dir.path(), "2026-11-30T20:00:00Z").unwrap();

        let mut dst = db::open_in_memory().unwrap();
        dst.execute("INSERT INTO openings(id,eco,name,pgn,uci) VALUES (1,'C50','Italian Game','1. e4','e2e4 e7e5')", []).unwrap();
        games::save(&dst, &games::NewGame { opponent: "old", engine_elo: None, time_control: "1+0", user_is_white: false, result: "*", moves_uci: "" }).unwrap();
        let r = import(&mut dst, dir.path(), &bytes, &["accent"], &[]).unwrap();
        assert_eq!(r.created, "2026-11-30T20:00:00Z");
        assert_eq!(count(&dst, "games"), 3, "replaced, not merged");
        assert_eq!(count(&dst, "memory_cards"), 1);
        assert_eq!(count(&dst, "puzzle_saved"), 1);
        assert_eq!(r.restored["settings"], 1, "only whitelisted settings are restored");
        let card = memory::repertoire(&dst, 0).unwrap();
        assert_eq!((card[0].lapses, card[0].attempts), (1, 1), "spaced-repetition state survives");
        assert_eq!(memory::summary(&dst, 0).unwrap().recognition_seen, 1);
        let g = games::list(&dst, 10).unwrap();
        assert!(g.iter().all(|x| x.opponent == "Stockfish"));
    }

    #[test]
    fn rows_for_missing_openings_are_skipped_not_fatal() {
        let dir = tempfile::tempdir().unwrap();
        let bytes = export(&populated(), dir.path(), "t").unwrap();
        let mut dst = db::open_in_memory().unwrap(); // senza aperture installate
        let r = import(&mut dst, dir.path(), &bytes, &[], &[]).unwrap();
        assert_eq!(r.skipped, 2, "the review card and the recognition row both point to the missing opening");
        assert_eq!(count(&dst, "games"), 3, "everything else is restored");
    }

    #[test]
    fn rejects_foreign_corrupt_and_newer_archives_without_touching_the_db() {
        let dir = tempfile::tempdir().unwrap();
        let mut dst = populated();
        assert!(import(&mut dst, dir.path(), b"not a zip", &[], &[]).is_err());

        let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let o = zip::write::SimpleFileOptions::default();
        z.start_file("manifest.json", o).unwrap();
        z.write_all(br#"{"format":"something-else","version":1}"#).unwrap();
        let foreign = z.finish().unwrap().into_inner();
        assert!(import(&mut dst, dir.path(), &foreign, &[], &[]).unwrap_err().to_string().contains("not a CaissoraChess backup"));

        let good = export(&populated(), dir.path(), "t").unwrap();
        // versione più nuova
        let newer = rewrite(&good, |name, data| if name == "manifest.json" { br#"{"format":"caissora-backup","version":99}"#.to_vec() } else { data });
        assert!(import(&mut dst, dir.path(), &newer, &[], &[]).unwrap_err().to_string().contains("newer"));
        // colonna sconosciuta (tentativo di iniettare SQL via nome colonna)
        let evil = rewrite(&good, |name, data| if name == "data/games.json" { br#"[{"id\") VALUES (1); DROP TABLE games; --":1}]"#.to_vec() } else { data });
        assert!(import(&mut dst, dir.path(), &evil, &[], &[]).unwrap_err().to_string().contains("unknown column"));
        // riga che viola un vincolo CHECK: la transazione annulla tutto
        let badrow = rewrite(&good, |name, data| if name == "data/games.json" { br#"[{"opponent":"x","time_control":"1","user_is_white":1,"result":"9-9","moves_uci":""}]"#.to_vec() } else { data });
        assert!(import(&mut dst, dir.path(), &badrow, &[], &[]).is_err());
        assert_eq!(count(&dst, "games"), 3, "database untouched after failed restore");
        assert_eq!(count(&dst, "settings"), 2);
    }

    #[test]
    fn export_contains_manifest_counts() {
        let dir = tempfile::tempdir().unwrap();
        let bytes = export(&populated(), dir.path(), "t").unwrap();
        let mut z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let m: Json = serde_json::from_slice(&read_entry(&mut z, "manifest.json").unwrap()).unwrap();
        assert_eq!(m["counts"]["games"], 3);
        assert_eq!(m["version"], 1);
        let _ = params![];
    }

    fn rewrite(zip_bytes: &[u8], f: impl Fn(&str, Vec<u8>) -> Vec<u8>) -> Vec<u8> {
        let mut z = zip::ZipArchive::new(Cursor::new(zip_bytes)).unwrap();
        let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for i in 0..z.len() {
            let mut e = z.by_index(i).unwrap();
            let name = e.name().unwrap().into_owned();
            let mut data = vec![]; e.read_to_end(&mut data).unwrap();
            out.start_file(name.clone(), zip::write::SimpleFileOptions::default()).unwrap();
            out.write_all(&f(&name, data)).unwrap();
        }
        out.finish().unwrap().into_inner()
    }
}

#[cfg(test)]
mod compat_tests {
    use super::*;
    use crate::{db, scenario};
    use std::io::Write;

    #[test]
    fn scenarios_roundtrip_and_old_backups_without_them_still_restore() {
        let dir = tempfile::tempdir().unwrap();
        let src = db::open_in_memory().unwrap();
        let s = scenario::Scenario { name: "t".into(), fen: "6k1/5ppp/8/8/8/8/5PPP/3R2K1 w - - 0 1".into(), color: "white".into(), elo: None, style: "neutral".into(), seconds: None, goal: scenario::Goal::Win { within: None }, note: String::new() };
        scenario::save(&src, &s).unwrap();
        scenario::record_attempt(&src, "c1", true).unwrap();
        let bytes = export(&src, dir.path(), "t").unwrap();
        let mut dst = db::open_in_memory().unwrap();
        import(&mut dst, dir.path(), &bytes, &[], &[]).unwrap();
        assert_eq!(scenario::list(&dst).unwrap().len(), 1);
        assert!(scenario::progress(&dst).unwrap()[0].completed);

        // backup "vecchio": stesso archivio senza le tabelle nuove
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let mut out = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for i in 0..z.len() {
            let mut e = z.by_index(i).unwrap();
            let name = e.name().unwrap().into_owned();
            if name.contains("scenario") { continue; }
            let mut d = vec![]; std::io::Read::read_to_end(&mut e, &mut d).unwrap();
            out.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            out.write_all(&d).unwrap();
        }
        let old = out.finish().unwrap().into_inner();
        let mut dst2 = db::open_in_memory().unwrap();
        scenario::save(&dst2, &s).unwrap();
        import(&mut dst2, dir.path(), &old, &[], &[]).unwrap();
        assert_eq!(scenario::list(&dst2).unwrap().len(), 1, "tables missing from an old backup are left alone");
    }
}
