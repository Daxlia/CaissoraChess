//! Lingue aggiuntive: file `locales/<CODICE>.json` (es. `IT.json`) scaricati da GitHub, validati e salvati in locale.
//! L'inglese è incorporato nell'app e funge da modello e da fallback: le chiavi mancanti restano in inglese.

use crate::download;
use crate::error::{Error, Result};
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

pub const EN: &str = include_str!("../../../locales/en.json");
pub const RAW_BASE: &str = "https://raw.githubusercontent.com/Daxlia/CaissoraChess/main/locales";
pub const LIST_URL: &str = "https://api.github.com/repos/Daxlia/CaissoraChess/contents/locales";
const MAX_BYTES: u64 = 1024 * 1024;

fn bad<T>(m: impl Into<String>) -> Result<T> { Err(Error::Data(m.into())) }

/// Codice lingua valido per un file: due lettere maiuscole, opzionalmente `-` e due lettere (IT, PT-BR non ammesso: PT-BR → "PT-BR" sì).
pub fn valid_code(c: &str) -> bool {
    let b = c.as_bytes();
    let two = |s: &[u8]| s.len() == 2 && s.iter().all(u8::is_ascii_uppercase);
    c != "EN" && (two(b) || (b.len() == 5 && two(&b[..2]) && b[2] == b'-' && two(&b[3..])))
}

/// Estrae i codici dal nome dei file (`IT.json` → `IT`), scartando modello, inglese e nomi non validi.
pub fn codes_from_names<'a>(names: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut v: Vec<String> = names.into_iter().filter_map(|n| n.strip_suffix(".json")).filter(|c| valid_code(c)).map(String::from).collect();
    v.sort();
    v.dedup();
    v
}

fn leaves(v: &Value, prefix: &str, out: &mut Vec<(String, String)>, depth: usize) -> Result<()> {
    if depth > 8 { return bad("translation is nested too deeply"); }
    match v {
        Value::String(s) => out.push((prefix.to_string(), s.clone())),
        Value::Object(m) => for (k, x) in m { leaves(x, &if prefix.is_empty() { k.clone() } else { format!("{prefix}.{k}") }, out, depth + 1)?; },
        _ => return bad(format!("`{prefix}` must be text or a group of texts")),
    }
    Ok(())
}

fn placeholders(s: &str) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    let mut rest = s;
    while let Some(i) = rest.find('{') {
        let Some(j) = rest[i..].find('}') else { break };
        let name = &rest[i + 1..i + j];
        if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') { set.insert(name.to_string()); }
        rest = &rest[i + j + 1..];
    }
    set
}

#[derive(Debug, Serialize, Clone, PartialEq)]
pub struct Coverage { pub total: usize, pub translated: usize }

/// Valida una traduzione rispetto al modello: solo testi, nessun segnaposto inventato, dimensioni sensate.
/// Le chiavi sconosciute vengono scartate; restituisce il dizionario ripulito e la copertura.
pub fn validate(bytes: &[u8], template: &str) -> Result<(Value, Coverage)> {
    if bytes.len() as u64 > MAX_BYTES { return bad("translation file is too large"); }
    let v: Value = serde_json::from_slice(bytes).map_err(|e| Error::Data(format!("translation is not valid JSON: {e}")))?;
    if !v.is_object() { return bad("translation must be a JSON object"); }
    let tpl: Value = serde_json::from_str(template).map_err(|e| Error::Data(e.to_string()))?;
    let (mut tl, mut vl) = (vec![], vec![]);
    leaves(&tpl, "", &mut tl, 0)?;
    leaves(&v, "", &mut vl, 0)?;
    let mut clean = serde_json::Map::new();
    let mut translated = 0;
    for (key, text) in &vl {
        let Some((_, en)) = tl.iter().find(|(k, _)| k == key) else { continue };
        if text.len() > 8_000 { return bad(format!("`{key}` is too long")); }
        let extra: Vec<_> = placeholders(text).difference(&placeholders(en)).cloned().collect();
        if !extra.is_empty() { return bad(format!("`{key}` uses unknown placeholder {{{}}}", extra[0])); }
        if text.trim().is_empty() { continue; }
        insert(&mut clean, key, text);
        translated += 1;
    }
    Ok((Value::Object(clean), Coverage { total: tl.len(), translated }))
}

fn insert(root: &mut serde_json::Map<String, Value>, key: &str, text: &str) {
    let mut parts = key.split('.').peekable();
    let mut cur = root;
    while let Some(p) = parts.next() {
        if parts.peek().is_none() { cur.insert(p.to_string(), Value::String(text.to_string())); return; }
        cur = cur.entry(p.to_string()).or_insert_with(|| Value::Object(Default::default())).as_object_mut().unwrap();
    }
}

pub fn dir(data_dir: &Path) -> PathBuf { data_dir.join("locales") }

#[derive(Debug, Serialize, Clone)]
pub struct Installed { pub code: String, pub name: String, pub coverage: Coverage }

/// Salva una traduzione già validata.
pub fn save(data_dir: &Path, code: &str, dict: &Value, cov: &Coverage) -> Result<()> {
    if !valid_code(code) { return bad("invalid language code"); }
    std::fs::create_dir_all(dir(data_dir))?;
    let mut d = dict.clone();
    d.as_object_mut().unwrap().insert("_coverage".into(), serde_json::json!([cov.translated, cov.total]));
    std::fs::write(dir(data_dir).join(format!("{code}.json")), serde_json::to_vec(&d).map_err(|e| Error::Data(e.to_string()))?)?;
    Ok(())
}

/// Nome della lingua nella sua stessa lingua (`meta.name`), altrimenti il codice.
fn name_of(d: &Value, code: &str) -> String { d["meta"]["name"].as_str().filter(|s| !s.is_empty()).unwrap_or(code).to_string() }

pub fn installed(data_dir: &Path) -> Vec<Installed> {
    let mut v = vec![];
    if let Ok(rd) = std::fs::read_dir(dir(data_dir)) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            let Some(code) = n.strip_suffix(".json").filter(|c| valid_code(c)) else { continue };
            let Ok(d) = std::fs::read(e.path()).map_err(|_| ()).and_then(|b| serde_json::from_slice::<Value>(&b).map_err(|_| ())) else { continue };
            let c = d["_coverage"].as_array().map(|a| (a[0].as_u64().unwrap_or(0) as usize, a[1].as_u64().unwrap_or(0) as usize)).unwrap_or((0, 0));
            v.push(Installed { code: code.to_string(), name: name_of(&d, code), coverage: Coverage { translated: c.0, total: c.1 } });
        }
    }
    v.sort_by(|a, b| a.code.cmp(&b.code));
    v
}

pub fn load(data_dir: &Path, code: &str) -> Result<Value> {
    if !valid_code(code) { return bad("invalid language code"); }
    let b = std::fs::read(dir(data_dir).join(format!("{code}.json")))?;
    serde_json::from_slice(&b).map_err(|e| Error::Data(e.to_string()))
}

pub fn remove(data_dir: &Path, code: &str) -> Result<()> {
    if !valid_code(code) { return bad("invalid language code"); }
    let p = dir(data_dir).join(format!("{code}.json"));
    if p.exists() { std::fs::remove_file(p)?; }
    Ok(())
}

/// Elenca i file `locales/*.json` del repository (nessun manifest: l'elenco è quello della cartella).
pub async fn remote_codes() -> Result<Vec<String>> {
    let client = reqwest::Client::builder().user_agent("CaissoraChess").connect_timeout(std::time::Duration::from_secs(10)).timeout(std::time::Duration::from_secs(20)).build().map_err(|e| Error::Download(e.to_string()))?;
    let r = client.get(LIST_URL).send().await.map_err(|e| Error::Download(e.to_string()))?;
    if !r.status().is_success() { return Err(Error::Download(format!("language list: HTTP {}", r.status()))); }
    let body = r.bytes().await.map_err(|e| Error::Download(e.to_string()))?;
    let v: Value = serde_json::from_slice(&body).map_err(|e| Error::Download(e.to_string()))?;
    let names: Vec<String> = v.as_array().map(|a| a.iter().filter_map(|x| x["name"].as_str().map(String::from)).collect()).unwrap_or_default();
    Ok(codes_from_names(names.iter().map(String::as_str)))
}

/// Scarica, valida e installa `<CODICE>.json`.
pub async fn install_remote(data_dir: &Path, code: &str) -> Result<Installed> {
    if !valid_code(code) { return bad("invalid language code"); }
    let tmp = dir(data_dir).join(format!(".{code}.download"));
    download::download_to(&format!("{RAW_BASE}/{code}.json"), &tmp, None, MAX_BYTES, |_, _| {}).await?;
    let bytes = std::fs::read(&tmp)?;
    let _ = std::fs::remove_file(&tmp);
    let (dict, cov) = validate(&bytes, EN)?;
    save(data_dir, code, &dict, &cov)?;
    Ok(Installed { code: code.into(), name: name_of(&dict, code), coverage: cov })
}

#[cfg(test)]
mod tests {
    use super::*;

    const TPL: &str = r#"{"meta":{"name":"English"},"a":{"hello":"Hello {name}","bye":"Bye"},"b":"Total {n} of {total}"}"#;

    #[test]
    fn codes() {
        assert!(valid_code("IT") && valid_code("PT-BR"));
        for c in ["EN", "it", "ITA", "I", "../X", "IT.json", "PT-br", ""] { assert!(!valid_code(c), "{c}"); }
        assert_eq!(codes_from_names(["IT.json", "template.json", "en.json", "EN.json", "DE.json", "README.md", "IT.json", "x/../FR.json"]), vec!["DE", "IT"]);
    }

    #[test]
    fn valid_translation_reports_coverage_and_drops_unknown_keys() {
        let t = br#"{"meta":{"name":"Italiano"},"a":{"hello":"Ciao {name}"},"b":"Totale {total} su {n}","zzz":"ignored","a2":{"x":"y"}}"#;
        let (d, c) = validate(t, TPL).unwrap();
        assert_eq!(c, Coverage { total: 4, translated: 3 });
        assert_eq!(d["a"]["hello"], "Ciao {name}");
        assert!(d.get("zzz").is_none() && d.get("a2").is_none());
        assert_eq!(d["meta"]["name"], "Italiano");
    }

    #[test]
    fn rejects_unknown_placeholders_wrong_types_and_junk() {
        assert!(validate(br#"{"a":{"hello":"Ciao {nome}"}}"#, TPL).unwrap_err().to_string().contains("unknown placeholder"));
        assert!(validate(br#"{"b":5}"#, TPL).is_err());
        assert!(validate(br#"[1,2]"#, TPL).is_err());
        assert!(validate(b"not json", TPL).is_err());
        assert!(validate(&vec![b' '; 2 * 1024 * 1024], TPL).is_err());
        let long = format!(r#"{{"b":"{}"}}"#, "x".repeat(9000));
        assert!(validate(long.as_bytes(), TPL).is_err());
    }

    #[test]
    fn empty_translations_fall_back_instead_of_blanking_the_ui() {
        let (d, c) = validate(br#"{"a":{"bye":"  "}}"#, TPL).unwrap();
        assert_eq!(c.translated, 0);
        assert!(d["a"].is_null());
    }

    #[test]
    fn save_list_load_remove() {
        let dir = tempfile::tempdir().unwrap();
        let (d, c) = validate(br#"{"meta":{"name":"Italiano"},"b":"Totale {n}"}"#, TPL).unwrap();
        save(dir.path(), "IT", &d, &c).unwrap();
        let l = installed(dir.path());
        assert_eq!((l[0].code.as_str(), l[0].name.as_str(), l[0].coverage.translated), ("IT", "Italiano", 2));
        assert_eq!(load(dir.path(), "IT").unwrap()["b"], "Totale {n}");
        assert!(save(dir.path(), "../x", &d, &c).is_err() && load(dir.path(), "xx").is_err());
        remove(dir.path(), "IT").unwrap();
        assert!(installed(dir.path()).is_empty());
    }

    #[test]
    fn the_shipped_english_file_is_its_own_valid_template() {
        let (_, c) = validate(EN.as_bytes(), EN).unwrap();
        assert_eq!(c.translated, c.total);
        assert!(c.total > 400);
    }
}
