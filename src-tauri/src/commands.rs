use crate::{engine_path, state::{ActivePuzzle, AppState}};
use caissora_core::{
    chess::{Board, GameStatus, Side},
    backup, companion, db, dna, download, locale, scenario, games, stress, tournament,
    engine::{parse::Score, spawn_process, Engine, GoParams, Position},
    analysis::{self, PlyEval}, historical::{self, Query as HistQuery},
    puzzle::{self, PuzzleSession, Step, PARTITIONS}, puzzle_index::PuzzleIndex, puzzle_store::{self, Query as PuzzleQuery}, theme, adaptive, personality::{self, Style},
    memory,
    openings::{self, Opening, Practice, PracticeMode, Verdict, OPENINGS_URL},
};
use serde::Serialize;
use std::sync::Arc;
use tauri::{AppHandle, Emitter, State};

type Res<T> = Result<T, String>;
fn s<E: std::fmt::Display>(e: E) -> String { e.to_string() }

// ------------------------------------------------------------------ regole

#[derive(Serialize)]
pub struct BoardAfter {
    fen: String,
    san: String,
    /// "ongoing" | "checkmate" | "stalemate" | "insufficient_material"
    status: &'static str,
    winner: Option<&'static str>,
    check: bool,
    check_square: Option<String>,
}

#[tauri::command]
pub fn board_legal_moves(fen: String) -> Res<Vec<String>> {
    Ok(Board::from_fen(&fen).map_err(s)?.legal_uci())
}

#[tauri::command]
pub fn board_play(fen: String, uci: String) -> Res<BoardAfter> {
    let mut b = Board::from_fen(&fen).map_err(s)?;
    let san = b.play_uci(&uci).map_err(s)?;
    let (status, winner) = match b.status() {
        GameStatus::Ongoing => ("ongoing", None),
        GameStatus::Checkmate { winner } => ("checkmate", Some(if winner == Side::White { "white" } else { "black" })),
        GameStatus::Stalemate => ("stalemate", None),
        GameStatus::InsufficientMaterial => ("insufficient_material", None),
    };
    Ok(BoardAfter { fen: b.fen(), san, status, winner, check: b.is_check(), check_square: b.checked_king_square() })
}

/// "threefold_repetition" | "fifty_move_rule" | null, per la partita giocata da `moves` (UCI).
#[tauri::command]
pub fn game_draw_status(moves: Vec<String>, fen: Option<String>) -> Res<Option<&'static str>> {
    use caissora_core::chess::{history_draw_from, DrawKind};
    Ok(history_draw_from(fen.as_deref(), &moves).map_err(s)?.map(|d| match d {
        DrawKind::ThreefoldRepetition => "threefold_repetition",
        DrawKind::FiftyMoveRule => "fifty_move_rule",
    }))
}

// ------------------------------------------------------------------ engine

#[derive(Serialize)]
pub struct EngineInfo { name: String, elo_min: Option<i64>, elo_max: Option<i64> }

async fn engine(state: &AppState) -> Res<Arc<Engine>> {
    state.engine.lock().await.clone().ok_or_else(|| "engine not started".to_string())
}

#[tauri::command]
pub async fn engine_start(state: State<'_, AppState>) -> Res<EngineInfo> {
    let mut slot = state.engine.lock().await;
    if slot.is_none() {
        let path = engine_path::resolve()?;
        let io = spawn_process(path.to_str().ok_or("invalid engine path")?, &[]).map_err(s)?;
        *slot = Some(Arc::new(Engine::connect(io).await.map_err(s)?));
    }
    let e = slot.as_ref().unwrap();
    let range = e.elo_range();
    Ok(EngineInfo { name: e.name.clone(), elo_min: range.map(|r| r.0), elo_max: range.map(|r| r.1) })
}

/// `elo = None` → piena forza.
#[tauri::command]
pub async fn engine_set_strength(state: State<'_, AppState>, elo: Option<i64>) -> Res<()> {
    let e = engine(&state).await?;
    match elo {
        Some(v) => e.set_strength_elo(v).await.map_err(s),
        None => e.set_full_strength().await.map_err(s),
    }
}

#[tauri::command]
pub async fn engine_new_game(state: State<'_, AppState>) -> Res<()> {
    engine(&state).await?.new_game().await.map_err(s)
}

#[derive(Serialize)]
pub struct BestMove { best: Option<String>, cp: Option<i32>, mate: Option<i32> }

/// `fen = None` → posizione iniziale. `moves` = mosse UCI giocate da lì.
/// `style` (neutral/aggressive/defensive/positional/tactical/unpredictable) sceglie tra le linee MultiPV del motore
/// secondo la personalità; `seed` rende la scelta riproducibile.
#[tauri::command]
pub async fn engine_go(state: State<'_, AppState>, fen: Option<String>, moves: Vec<String>, movetime_ms: u64, style: Option<String>, seed: Option<u64>) -> Res<BestMove> {
    let e = engine(&state).await?;
    let style = match style.as_deref() { None => Style::Neutral, Some(x) => Style::parse(x).ok_or("unknown style")? };
    let pos = fen.clone().map(Position::Fen).unwrap_or(Position::Startpos);
    let params = GoParams::movetime(movetime_ms.clamp(10, 60_000));
    if style != Style::Neutral {
        let mut b = match &fen { Some(f) => Board::from_fen(f).map_err(s)?, None => Board::default() };
        for m in &moves { b.play_uci(m).map_err(s)?; }
        e.set_multipv(style.multipv()).await.map_err(s)?;
        let r = e.go(&pos, &moves, &params).await;
        let _ = e.set_multipv(1).await;
        let r = r.map_err(s)?;
        let best = personality::pick(&b.fen(), &r.lines, style, seed.unwrap_or(0)).map_err(s)?.or(r.best.clone());
        let score = r.lines.iter().find(|l| l.pv.first() == best.as_ref()).or(r.lines.first()).and_then(|l| l.score);
        return Ok(BestMove { best, cp: match score { Some(Score::Cp(v)) => Some(v), _ => None }, mate: match score { Some(Score::Mate(v)) => Some(v), _ => None } });
    }
    let r = e.go(&pos, &moves, &params).await.map_err(s)?;
    let score = r.lines.first().and_then(|l| l.score);
    Ok(BestMove {
        best: r.best,
        cp: match score { Some(Score::Cp(v)) => Some(v), _ => None },
        mate: match score { Some(Score::Mate(v)) => Some(v), _ => None },
    })
}

/// Elo consigliato per la prossima partita in base alle ultime partite dell'utente contro il motore.
#[tauri::command]
pub fn adaptive_suggest(state: State<'_, AppState>, current: i64, min: i64, max: i64) -> Res<i64> {
    let recent = games::list(&state.db.lock().unwrap(), 12).map_err(s)?;
    Ok(adaptive::suggest_elo(&recent, current, min, max, 25))
}

#[tauri::command]
pub async fn engine_stop(state: State<'_, AppState>) -> Res<()> {
    engine(&state).await?.stop().map_err(s)
}

// ------------------------------------------------------------------ aperture

#[derive(Serialize, Clone)]
struct Progress { name: String, done: u64, total: Option<u64> }

/// Scarica (solo se manca) e importa il Parquet. Restituisce il numero di aperture.
#[tauri::command]
pub async fn openings_ensure(app: AppHandle, state: State<'_, AppState>) -> Res<i64> {
    let count = |st: &AppState| -> Res<i64> {
        st.db.lock().unwrap().query_row("SELECT count(*) FROM openings", [], |r| r.get(0)).map_err(s)
    };
    let have = count(&state)?;
    if have > 0 { return Ok(have); }

    let dest = state.data_dir.join("openings.parquet");
    let dl = download::download_to(OPENINGS_URL, &dest, None, 10 * 1024 * 1024, |done, total| {
        let _ = app.emit("download-progress", Progress { name: "openings".into(), done, total });
    }).await.map_err(s)?;

    let rows = openings::read_parquet(&dest).map_err(s)?;
    {
        let mut conn = state.db.lock().unwrap();
        openings::import(&mut conn, &rows).map_err(s)?;
        conn.execute(
            "INSERT INTO datasets(name, source_url, bytes, sha256) VALUES ('openings', ?1, ?2, ?3)
             ON CONFLICT(name) DO UPDATE SET source_url=excluded.source_url, bytes=excluded.bytes, sha256=excluded.sha256, fetched_at=datetime('now')",
            caissora_core::rusqlite::params![OPENINGS_URL, dl.bytes as i64, dl.sha256],
        ).map_err(s)?;
    }
    count(&state)
}

#[tauri::command]
pub fn openings_search(state: State<'_, AppState>, query: String, limit: Option<usize>) -> Res<Vec<Opening>> {
    let conn = state.db.lock().unwrap();
    openings::search(&conn, &query, limit.unwrap_or(50).min(200)).map_err(s)
}

#[derive(Serialize)]
pub struct PracticeStart { fen: String, opponent_moves: Vec<String>, hint: Option<(String, String)>, finished: bool }

#[tauri::command]
pub fn practice_start(state: State<'_, AppState>, opening_id: i64, user_white: bool, mode: String) -> Res<PracticeStart> {
    let uci: String = state.db.lock().unwrap()
        .query_row("SELECT uci FROM openings WHERE id = ?1", [opening_id], |r| r.get(0)).map_err(s)?;
    let mode = match mode.as_str() { "guided" => PracticeMode::Guided, "recall" => PracticeMode::Recall, m => return Err(format!("unknown mode `{m}`")) };
    let mut p = Practice::new(&uci, user_white, mode);
    let opp = p.advance_opponent().map_err(s)?;
    let out = PracticeStart {
        fen: p.fen(), opponent_moves: opp,
        hint: if mode == PracticeMode::Guided { p.hint() } else { None },
        finished: p.finished(),
    };
    *state.practice.lock().unwrap() = Some(p);
    Ok(out)
}

#[derive(Serialize)]
pub struct PracticeStep {
    /// "on_line" | "deviation" | "illegal"
    verdict: &'static str,
    expected: Option<String>,
    opponent_reply: Option<String>,
    finished: bool,
    fen: String,
    hint: Option<(String, String)>,
}

#[tauri::command]
pub fn practice_move(state: State<'_, AppState>, uci: String) -> Res<PracticeStep> {
    let mut g = state.practice.lock().unwrap();
    let p = g.as_mut().ok_or("no practice session")?;
    let guided = p.mode == PracticeMode::Guided;
    let v = p.submit(&uci).map_err(s)?;
    let hint = if guided { p.hint() } else { None };
    Ok(match v {
        Verdict::OnLine { opponent_reply, finished } => PracticeStep { verdict: "on_line", expected: None, opponent_reply, finished, fen: p.fen(), hint },
        Verdict::Deviation { expected } => PracticeStep { verdict: "deviation", expected: Some(expected), opponent_reply: None, finished: false, fen: p.fen(), hint },
        Verdict::Illegal => PracticeStep { verdict: "illegal", expected: None, opponent_reply: None, finished: false, fen: p.fen(), hint },
    })
}

#[tauri::command]
pub fn practice_hint(state: State<'_, AppState>) -> Res<Option<(String, String)>> {
    Ok(state.practice.lock().unwrap().as_ref().ok_or("no practice session")?.hint())
}

// ------------------------------------------------------------------ scenari e campagne

#[tauri::command]
pub fn scenario_validate(sc: scenario::Scenario) -> Res<()> { sc.validate().map_err(s) }

#[tauri::command]
pub fn scenario_save(state: State<'_, AppState>, sc: scenario::Scenario) -> Res<String> { scenario::save(&state.db.lock().unwrap(), &sc).map_err(s) }

#[tauri::command]
pub fn scenario_list(state: State<'_, AppState>) -> Res<Vec<scenario::Saved>> { scenario::list(&state.db.lock().unwrap()).map_err(s) }

#[tauri::command]
pub fn scenario_remove(state: State<'_, AppState>, id: String) -> Res<()> { scenario::remove(&state.db.lock().unwrap(), &id).map_err(s) }

#[tauri::command]
pub fn scenario_encode(sc: scenario::Scenario) -> Res<String> { scenario::encode(&sc).map_err(s) }

#[tauri::command]
pub fn scenario_decode(code: String) -> Res<scenario::Scenario> { scenario::decode(&code).map_err(s) }

#[tauri::command]
pub fn scenario_progress(state: State<'_, AppState>) -> Res<Vec<scenario::Progress>> { scenario::progress(&state.db.lock().unwrap()).map_err(s) }

#[tauri::command]
pub fn scenario_record(state: State<'_, AppState>, chapter: String, success: bool) -> Res<()> { scenario::record_attempt(&state.db.lock().unwrap(), &chapter, success).map_err(s) }

#[tauri::command]
pub fn scenario_evaluate(goal: scenario::Goal, end: String, user_moves: u32, timed_out: bool) -> Res<scenario::Verdict> {
    let e = match end.as_str() { "ongoing" => scenario::End::Ongoing, "won" => scenario::End::UserWon, "lost" => scenario::End::UserLost, "drawn" => scenario::End::Drawn, o => return Err(format!("unknown end `{o}`")) };
    Ok(scenario::evaluate(goal, e, user_moves, timed_out))
}

/// Esito della partita da una posizione qualsiasi: "ongoing" | "white" | "black" | "draw", per posizione e mosse (UCI).
#[tauri::command]
pub fn scenario_status(fen: String, moves: Vec<String>) -> Res<String> {
    use caissora_core::chess::{history_draw_from, GameStatus, Side};
    let mut b = Board::from_fen(&fen).map_err(s)?;
    for m in &moves { b.play_uci(m).map_err(s)?; }
    Ok(match b.status() {
        GameStatus::Checkmate { winner: Side::White } => "white",
        GameStatus::Checkmate { winner: Side::Black } => "black",
        GameStatus::Stalemate | GameStatus::InsufficientMaterial => "draw",
        GameStatus::Ongoing => if history_draw_from(Some(&fen), &moves).map_err(s)?.is_some() { "draw" } else { "ongoing" },
    }.to_string())
}

// ------------------------------------------------------------------ compagna di gioco

#[tauri::command]
pub fn companion_comment(prev: Option<companion::Eval>, now: companion::Eval, seed: u64) -> companion::Comment { companion::comment(prev, now, seed) }

#[tauri::command]
pub fn companion_opening(state: State<'_, AppState>, moves: Vec<String>) -> Res<Option<(String, String)>> {
    companion::opening_name(&state.db.lock().unwrap(), &moves).map_err(s)
}

// ------------------------------------------------------------------ lingue

#[tauri::command]
pub fn locales_installed(state: State<'_, AppState>) -> Vec<locale::Installed> { locale::installed(&state.data_dir) }

/// Lingue presenti nel repository (richiede rete). In caso di errore il frontend usa solo quelle installate.
#[tauri::command]
pub async fn locales_remote() -> Res<Vec<String>> { locale::remote_codes().await.map_err(s) }

#[tauri::command]
pub async fn locales_install(state: State<'_, AppState>, code: String) -> Res<locale::Installed> {
    locale::install_remote(&state.data_dir, &code).await.map_err(s)
}

#[tauri::command]
pub fn locales_load(state: State<'_, AppState>, code: String) -> Res<serde_json::Value> { locale::load(&state.data_dir, &code).map_err(s) }

#[tauri::command]
pub fn locales_remove(state: State<'_, AppState>, code: String) -> Res<()> { locale::remove(&state.data_dir, &code).map_err(s) }

// ------------------------------------------------------------------ backup .caissora

#[derive(Serialize)]
pub struct BackupFile { name: String, bytes: u64, path: String }

fn backups_dir(state: &AppState) -> std::path::PathBuf { state.data_dir.join("backups") }

fn write_backup(state: &AppState, prefix: &str) -> Res<BackupFile> {
    let conn = state.db.lock().unwrap();
    let (stamp, iso): (String, String) = conn.query_row("SELECT strftime('%Y%m%d-%H%M%S','now'), strftime('%Y-%m-%dT%H:%M:%SZ','now')", [], |r| Ok((r.get(0)?, r.get(1)?))).map_err(s)?;
    let bytes = backup::export(&conn, &state.data_dir, &iso).map_err(s)?;
    let dir = backups_dir(state);
    std::fs::create_dir_all(&dir).map_err(s)?;
    let name = format!("{prefix}-{stamp}.caissora");
    let path = dir.join(&name);
    std::fs::write(&path, &bytes).map_err(s)?;
    Ok(BackupFile { name, bytes: bytes.len() as u64, path: path.to_string_lossy().into_owned() })
}

#[tauri::command]
pub fn backup_create(state: State<'_, AppState>) -> Res<BackupFile> { write_backup(&state, "caissora") }

#[tauri::command]
pub fn backup_list(state: State<'_, AppState>) -> Res<Vec<BackupFile>> {
    let dir = backups_dir(&state);
    let mut v = vec![];
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.ends_with(".caissora") { v.push(BackupFile { bytes: e.metadata().map(|m| m.len()).unwrap_or(0), path: e.path().to_string_lossy().into_owned(), name }); }
        }
    }
    v.sort_by(|a, b| b.name.cmp(&a.name));
    Ok(v)
}

fn restore_bytes(state: &AppState, bytes: &[u8]) -> Res<backup::Report> {
    // Copia di sicurezza dello stato attuale, poi sostituzione atomica.
    let _ = write_backup(state, "before-restore");
    let mut conn = state.db.lock().unwrap();
    backup::import(&mut conn, &state.data_dir, bytes, SETTING_KEYS, BUILTIN_THEMES).map_err(s)
}

#[tauri::command]
pub fn backup_restore_saved(state: State<'_, AppState>, name: String) -> Res<backup::Report> {
    if !name.ends_with(".caissora") || name.contains(['/', '\\']) || name.contains("..") { return Err("invalid backup name".into()); }
    let bytes = std::fs::read(backups_dir(&state).join(&name)).map_err(s)?;
    restore_bytes(&state, &bytes)
}

#[tauri::command]
pub fn backup_restore_bytes(state: State<'_, AppState>, request: tauri::ipc::Request<'_>) -> Res<backup::Report> {
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else { return Err("expected the raw bytes of a .caissora file".into()) };
    restore_bytes(&state, bytes)
}

// ------------------------------------------------------------------ stress test del repertorio

#[derive(Serialize, Clone)]
struct StressProgress { done: usize, total: usize }

/// Mette alla prova il repertorio con Stockfish reale: cerca le risposte ragionevoli dell'avversario che non sono preparate.
#[tauri::command]
pub async fn stress_run(app: AppHandle, state: State<'_, AppState>, movetime_ms: u64, max_nodes: usize) -> Res<Vec<stress::Finding>> {
    let movetime = movetime_ms.clamp(50, 5_000);
    let e = engine(&state).await?;
    let lines: Vec<stress::Line> = {
        let conn = state.db.lock().unwrap();
        memory::repertoire(&conn, 0).map_err(s)?.into_iter()
            .map(|c| stress::Line { opening_id: c.opening.id, name: c.opening.name, eco: c.opening.eco, user_white: c.colour == "w", uci: c.opening.uci.split_whitespace().map(String::from).collect() })
            .collect()
    };
    if lines.is_empty() { return Err("repertoire is empty".into()); }
    let mut nodes = stress::opponent_nodes(&lines).map_err(s)?;
    nodes.truncate(max_nodes.clamp(1, 80));
    state.analysis_cancel.store(false, std::sync::atomic::Ordering::SeqCst);
    e.set_full_strength().await.map_err(s)?;
    e.set_multipv(5).await.map_err(s)?;
    let total = nodes.len();
    let mut all = vec![];
    let mut err = None;
    for (i, n) in nodes.iter().enumerate() {
        if state.analysis_cancel.load(std::sync::atomic::Ordering::SeqCst) { err = Some("cancelled".to_string()); break; }
        match e.go(&Position::Fen(n.fen.clone()), &[], &GoParams::movetime(movetime)).await {
            Ok(r) => match stress::findings(n, &r.lines, 100) { Ok(mut f) => all.append(&mut f), Err(x) => { err = Some(s(x)); break; } },
            Err(x) => { err = Some(s(x)); break; }
        }
        let _ = app.emit("stress-progress", StressProgress { done: i + 1, total });
    }
    let _ = e.set_multipv(1).await;
    if let Some(x) = err { return Err(x); }
    stress::rank(&mut all);
    Ok(all)
}

/// Allenamento mirato: percorso fino alla deviazione + risposta del motore, da giocare a memoria.
#[tauri::command]
pub fn practice_start_line(state: State<'_, AppState>, uci: Vec<String>, user_white: bool, mode: String) -> Res<PracticeStart> {
    if uci.is_empty() || uci.len() > 40 { return Err("invalid line".into()); }
    let mut b = Board::default();
    for m in &uci { b.play_uci(m).map_err(s)?; }
    let mode = match mode.as_str() { "guided" => PracticeMode::Guided, "recall" => PracticeMode::Recall, m => return Err(format!("unknown mode `{m}`")) };
    let mut p = Practice::new(&uci.join(" "), user_white, mode);
    let opp = p.advance_opponent().map_err(s)?;
    let out = PracticeStart { fen: p.fen(), opponent_moves: opp, hint: if mode == PracticeMode::Guided { p.hint() } else { None }, finished: p.finished() };
    *state.practice.lock().unwrap() = Some(p);
    Ok(out)
}

// ------------------------------------------------------------------ Chess DNA

#[tauri::command]
pub fn dna_profile(state: State<'_, AppState>) -> Res<dna::Profile> {
    dna::from_db(&state.db.lock().unwrap(), 500).map_err(s)
}

// ------------------------------------------------------------------ memoria delle aperture

fn now_secs() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

#[tauri::command]
pub fn memory_summary(state: State<'_, AppState>) -> Res<memory::Summary> {
    memory::summary(&state.db.lock().unwrap(), now_secs()).map_err(s)
}

#[tauri::command]
pub fn memory_add(state: State<'_, AppState>, opening_id: i64, colour: String) -> Res<()> {
    memory::add(&state.db.lock().unwrap(), opening_id, &colour, now_secs()).map_err(s)
}

#[tauri::command]
pub fn memory_remove(state: State<'_, AppState>, opening_id: i64, colour: String) -> Res<()> {
    memory::remove(&state.db.lock().unwrap(), opening_id, &colour).map_err(s)
}

#[tauri::command]
pub fn memory_repertoire(state: State<'_, AppState>) -> Res<Vec<memory::Card>> {
    memory::repertoire(&state.db.lock().unwrap(), now_secs()).map_err(s)
}

#[tauri::command]
pub fn memory_due(state: State<'_, AppState>, limit: Option<usize>) -> Res<Vec<memory::Card>> {
    memory::due(&state.db.lock().unwrap(), now_secs(), limit.unwrap_or(20).min(200)).map_err(s)
}

#[tauri::command]
pub fn memory_grade(state: State<'_, AppState>, opening_id: i64, colour: String, outcome: String) -> Res<memory::Card> {
    let o = memory::Outcome::parse(&outcome).map_err(s)?;
    memory::grade(&state.db.lock().unwrap(), opening_id, &colour, o, now_secs()).map_err(s)
}

#[tauri::command]
pub fn memory_least_known(state: State<'_, AppState>, limit: Option<usize>) -> Res<Vec<memory::Card>> {
    memory::least_known(&state.db.lock().unwrap(), now_secs(), limit.unwrap_or(10).min(100)).map_err(s)
}

#[tauri::command]
pub fn memory_question(state: State<'_, AppState>, from_repertoire: bool) -> Res<memory::Question> {
    let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1);
    memory::question(&state.db.lock().unwrap(), seed, from_repertoire).map_err(s)
}

#[tauri::command]
pub fn memory_answer(state: State<'_, AppState>, opening_id: i64, correct: bool) -> Res<()> {
    memory::record_recognition(&state.db.lock().unwrap(), opening_id, correct).map_err(s)
}

// ------------------------------------------------------------------ impostazioni

/// Solo queste chiavi sono scrivibili dal frontend.
const SETTING_KEYS: &[&str] = &["theme_mode", "accent", "language", "reduce_motion", "engine_elo", "time_control", "board_theme", "piece_set", "academy_progress", "quality", "default_time_control", "allow_undo", "view_mode", "personality", "adaptive_elo", "companion"];

#[tauri::command]
pub fn settings_get_all(state: State<'_, AppState>) -> Res<std::collections::HashMap<String, String>> {
    let conn = state.db.lock().unwrap();
    let mut st = conn.prepare("SELECT key, value FROM settings").map_err(s)?;
    let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).map_err(s)?;
    rows.collect::<Result<_, _>>().map_err(s)
}

#[tauri::command]
pub fn settings_set(state: State<'_, AppState>, key: String, value: String) -> Res<()> {
    if !SETTING_KEYS.contains(&key.as_str()) { return Err(format!("unknown setting `{key}`")); }
    if value.len() > 256 { return Err("value too long".into()); }
    db::set_setting(&state.db.lock().unwrap(), &key, &value).map_err(s)
}

// ------------------------------------------------------------------ libreria e archivio

#[tauri::command]
pub fn openings_saved(state: State<'_, AppState>) -> Res<Vec<Opening>> {
    openings::list_saved(&state.db.lock().unwrap()).map_err(s)
}

#[tauri::command]
pub fn openings_set_saved(state: State<'_, AppState>, opening_id: i64, saved: bool) -> Res<()> {
    openings::set_saved(&state.db.lock().unwrap(), opening_id, saved).map_err(s)
}

#[tauri::command]
pub fn games_save(state: State<'_, AppState>, opponent: String, engine_elo: Option<i64>, time_control: String, user_is_white: bool, result: String, moves_uci: String) -> Res<i64> {
    let g = games::NewGame { opponent: &opponent, engine_elo, time_control: &time_control, user_is_white, result: &result, moves_uci: &moves_uci };
    games::save(&state.db.lock().unwrap(), &g).map_err(s)
}

#[tauri::command]
pub fn games_list(state: State<'_, AppState>) -> Res<Vec<games::Game>> {
    games::list(&state.db.lock().unwrap(), 200).map_err(s)
}

// ------------------------------------------------------------------ temi (.cctheme)

/// Id dei temi incorporati: non sovrascrivibili da un file importato.
const BUILTIN_THEMES: &[&str] = &["classic", "obsidian", "neon", "glacier", "ivory-ebony", "emerald"];

/// Il file arriva come corpo binario grezzo; viene validato per intero prima di scrivere su disco.
#[tauri::command]
pub fn themes_import(state: State<'_, AppState>, request: tauri::ipc::Request<'_>) -> Res<theme::Installed> {
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else { return Err("expected the raw bytes of a .cctheme file".into()) };
    let conn = state.db.lock().unwrap();
    theme::install(&conn, &state.data_dir, bytes, BUILTIN_THEMES).map_err(s)
}

#[tauri::command]
pub fn themes_list(state: State<'_, AppState>) -> Res<Vec<theme::Installed>> {
    theme::list(&state.db.lock().unwrap()).map_err(s)
}

#[tauri::command]
pub fn themes_remove(state: State<'_, AppState>, id: String) -> Res<()> {
    theme::remove(&state.db.lock().unwrap(), &state.data_dir, &id).map_err(s)
}

#[tauri::command]
pub fn theme_asset(state: State<'_, AppState>, id: String, path: String) -> Res<tauri::ipc::Response> {
    theme::read_asset(&state.data_dir, &id, &path).map(tauri::ipc::Response::new).map_err(s)
}

// ------------------------------------------------------------------ puzzle

const INDEX_URL: &str = "https://raw.githubusercontent.com/Daxlia/CaissoraChess/main/caissora_data/index/puzzle-index.json.zst";

#[derive(Serialize)]
pub struct PartitionInfo { n: u32, installed: bool, rows: Option<u32>, /// righe dichiarate dall'indice (se scaricato)
    index_rows: Option<u32> }

#[derive(Serialize)]
pub struct PuzzleOverview { partitions: Vec<PartitionInfo>, total: u64, themes: Vec<(String, u64)>, index_loaded: bool, stats: puzzle_store::Stats }

fn puzzles_dir(st: &AppState) -> std::path::PathBuf { st.data_dir.join("puzzles") }

fn load_index(st: &AppState) -> Option<PuzzleIndex> {
    let b = std::fs::read(st.data_dir.join("puzzle-index.json.zst")).ok()?;
    PuzzleIndex::from_bytes(&b).ok()
}

#[tauri::command]
pub fn puzzles_overview(state: State<'_, AppState>) -> Res<PuzzleOverview> {
    let idx = load_index(&state);
    let conn = state.db.lock().unwrap();
    let inst: std::collections::HashMap<u32, u32> = puzzle_store::installed(&conn).map_err(s)?.into_iter().collect();
    let partitions = (0..PARTITIONS).map(|n| PartitionInfo {
        n, installed: inst.contains_key(&n), rows: inst.get(&n).copied(),
        index_rows: idx.as_ref().and_then(|i| i.partitions.iter().find(|p| p.n == n).map(|p| p.rows)),
    }).collect();
    Ok(PuzzleOverview {
        partitions, total: inst.values().map(|v| *v as u64).sum(), themes: puzzle_store::theme_counts(&conn).map_err(s)?,
        index_loaded: idx.is_some(), stats: puzzle_store::stats(&conn).map_err(s)?,
    })
}

/// Scarica (se serve) l'indice statistico facoltativo: mostra quanti puzzle ha ogni partizione prima di scaricarla.
#[tauri::command]
pub async fn puzzles_fetch_index(state: State<'_, AppState>) -> Res<bool> {
    let dest = state.data_dir.join("puzzle-index.json.zst");
    download::download_to(INDEX_URL, &dest, None, 4 * 1024 * 1024, |_, _| {}).await.map_err(s)?;
    if PuzzleIndex::from_bytes(&std::fs::read(&dest).map_err(s)?).is_err() { let _ = std::fs::remove_file(&dest); return Err("downloaded index is not valid".into()); }
    Ok(true)
}

/// Scarica la partizione `n` (file originale intatto in `puzzles/`) e la importa nel database.
#[tauri::command]
pub async fn puzzles_download(app: AppHandle, state: State<'_, AppState>, n: u32) -> Res<u32> {
    let url = puzzle::partition_url(n).map_err(s)?;
    let dest = puzzles_dir(&state).join(puzzle::partition_file_name(n).map_err(s)?);
    let name = format!("puzzle-{n}");
    let dl = download::download_to(&url, &dest, None, 64 * 1024 * 1024, |done, total| {
        let _ = app.emit("download-progress", Progress { name: name.clone(), done, total });
    }).await.map_err(s)?;
    let rows = {
        let mut conn = state.db.lock().unwrap();
        puzzle_store::import_partition(&mut conn, n, &dest, dl.bytes, &dl.sha256).map_err(s)
    };
    match rows { Ok(r) => Ok(r), Err(e) => { let _ = std::fs::remove_file(&dest); Err(e) } }
}

#[tauri::command]
pub fn puzzles_remove(state: State<'_, AppState>, n: u32) -> Res<()> {
    puzzle_store::remove_partition(&mut state.db.lock().unwrap(), n).map_err(s)?;
    let _ = std::fs::remove_file(puzzles_dir(&state).join(puzzle::partition_file_name(n).map_err(s)?));
    Ok(())
}

#[derive(Serialize)]
pub struct PuzzleList { total: u64, items: Vec<puzzle_store::Summary> }

#[tauri::command]
pub fn puzzles_find(state: State<'_, AppState>, query: PuzzleQuery, limit: Option<usize>, offset: Option<usize>) -> Res<PuzzleList> {
    let conn = state.db.lock().unwrap();
    Ok(PuzzleList { total: puzzle_store::count(&conn, &query).map_err(s)?, items: puzzle_store::list(&conn, &query, limit.unwrap_or(50), offset.unwrap_or(0)).map_err(s)? })
}

#[derive(Serialize)]
pub struct PuzzleStart { id: String, rating: u32, themes: Vec<String>, opening_tags: Vec<String>, fen_before: String, opponent_move: String, fen: String, user_is_white: bool, saved: bool, plays: u32 }

fn start_puzzle(state: &AppState, p: puzzle::Puzzle) -> Res<PuzzleStart> {
    let session = PuzzleSession::new(&p).map_err(s)?;
    let saved: bool = state.db.lock().unwrap().query_row("SELECT EXISTS(SELECT 1 FROM puzzle_saved WHERE id = ?1)", [&p.id], |r| r.get(0)).map_err(s)?;
    let out = PuzzleStart { id: p.id.clone(), rating: p.rating, themes: p.themes.clone(), opening_tags: p.opening_tags.clone(), fen_before: p.fen.clone(),
        opponent_move: session.opponent_first_move.clone(), fen: session.start_fen.clone(), user_is_white: session.user_is_white, saved, plays: p.nb_plays };
    *state.puzzle.lock().unwrap() = Some(ActivePuzzle { puzzle: p, session, started: std::time::Instant::now(), mistakes: 0, recorded: false });
    Ok(out)
}

/// `id` = puzzle preciso; altrimenti uno a caso tra quelli che rispettano il filtro.
#[tauri::command]
pub fn puzzles_start(state: State<'_, AppState>, id: Option<String>, query: Option<PuzzleQuery>, seed: u64) -> Res<Option<PuzzleStart>> {
    let p = {
        let conn = state.db.lock().unwrap();
        match id { Some(id) => puzzle_store::get(&conn, &id).map_err(s)?, None => puzzle_store::random(&conn, &query.unwrap_or_default(), seed).map_err(s)? }
    };
    p.map(|p| start_puzzle(&state, p)).transpose()
}

#[derive(Serialize)]
pub struct PuzzleMoveResult { /// correct | wrong | illegal
    status: &'static str, reply: Option<String>, solved: bool, fen: String }

fn record(state: &AppState, a: &mut ActivePuzzle, solved: bool) -> Res<()> {
    if a.recorded { return Ok(()); }
    a.recorded = true;
    puzzle_store::record_attempt(&state.db.lock().unwrap(), &a.puzzle, solved, a.mistakes, a.started.elapsed().as_millis() as u64).map_err(s)
}

#[tauri::command]
pub fn puzzles_move(state: State<'_, AppState>, uci: String) -> Res<PuzzleMoveResult> {
    let mut g = state.puzzle.lock().unwrap();
    let a = g.as_mut().ok_or("no puzzle in progress")?;
    let step = a.session.submit(&uci).map_err(s)?;
    let fen = a.session.fen();
    Ok(match step {
        Step::Illegal => PuzzleMoveResult { status: "illegal", reply: None, solved: false, fen },
        Step::Wrong => { a.mistakes += 1; PuzzleMoveResult { status: "wrong", reply: None, solved: false, fen } }
        Step::Correct { reply, solved } => {
            if solved { record(&state, a, true)?; }
            PuzzleMoveResult { status: "correct", reply, solved, fen }
        }
    })
}

/// Suggerimento: la mossa attesa. Conta come errore (il puzzle non risulta più "pulito").
#[tauri::command]
pub fn puzzles_hint(state: State<'_, AppState>) -> Res<Option<String>> {
    let mut g = state.puzzle.lock().unwrap();
    let a = g.as_mut().ok_or("no puzzle in progress")?;
    let m = a.session.expected().map(String::from);
    if m.is_some() { a.mistakes += 1; }
    Ok(m)
}

/// Rinuncia: registra il tentativo come fallito e restituisce la soluzione rimanente.
#[tauri::command]
pub fn puzzles_give_up(state: State<'_, AppState>) -> Res<Vec<String>> {
    let mut g = state.puzzle.lock().unwrap();
    let a = g.as_mut().ok_or("no puzzle in progress")?;
    record(&state, a, false)?;
    let rest = a.session.play_solution().map_err(s)?;
    Ok(rest)
}

#[tauri::command]
pub fn puzzles_save(state: State<'_, AppState>, id: String, saved: bool) -> Res<()> {
    puzzle_store::set_saved(&state.db.lock().unwrap(), &id, saved).map_err(s)
}

// ------------------------------------------------------------------ archivio storico

#[tauri::command]
pub fn hist_overview(state: State<'_, AppState>) -> Res<Vec<historical::SourceInfo>> {
    let mut conn = state.db.lock().unwrap();
    historical::ensure_curated(&mut conn).map_err(s)?;
    historical::sources(&conn).map_err(s)
}

#[derive(Serialize)]
pub struct HistList { total: u64, items: Vec<historical::Summary> }

#[tauri::command]
pub fn hist_find(state: State<'_, AppState>, query: HistQuery, limit: Option<usize>, offset: Option<usize>) -> Res<HistList> {
    let mut conn = state.db.lock().unwrap();
    historical::ensure_curated(&mut conn).map_err(s)?;
    Ok(HistList { total: historical::count(&conn, &query).map_err(s)?, items: historical::list(&conn, &query, limit.unwrap_or(50), offset.unwrap_or(0)).map_err(s)? })
}

#[tauri::command]
pub fn hist_get(state: State<'_, AppState>, id: i64) -> Res<Option<historical::GameDetail>> {
    historical::get(&state.db.lock().unwrap(), id).map_err(s)
}

/// Scarica il mese `YYYY-MM` delle trasmissioni Lichess (CC BY-SA 4.0), conserva il file originale e lo importa.
#[tauri::command]
pub async fn hist_download(app: AppHandle, state: State<'_, AppState>, month: String) -> Res<historical::ParseStats> {
    let url = historical::broadcast_url(&month).map_err(s)?;
    let dest = state.data_dir.join("historical").join(format!("lichess_db_broadcast_{month}.pgn.zst"));
    let name = format!("hist-{month}");
    let dl = download::download_to(&url, &dest, None, 400 * 1024 * 1024, |done, total| {
        let _ = app.emit("download-progress", Progress { name: name.clone(), done, total });
    }).await.map_err(s)?;
    let id = historical::broadcast_source_id(&month);
    let attribution = format!("Games from Lichess broadcasts, {month}. Licensed under CC BY-SA 4.0. Source: {url}");
    let src = historical::Source { id: &id, name: &format!("Lichess Broadcasts {month}"), licence: historical::BROADCAST_LICENCE, licence_url: historical::BROADCAST_LICENCE_URL, url: &url, attribution: &attribution, bytes: dl.bytes, sha256: &dl.sha256 };
    let r = historical::import_zst_file(&mut state.db.lock().unwrap(), &src, &dest).map_err(s);
    if r.is_err() { let _ = std::fs::remove_file(&dest); }
    r
}

#[tauri::command]
pub fn hist_remove(state: State<'_, AppState>, id: String) -> Res<()> {
    historical::remove_source(&state.db.lock().unwrap(), &id).map_err(s)?;
    if let Some(month) = id.strip_prefix("broadcast-") {
        if historical::valid_month(month).is_ok() { let _ = std::fs::remove_file(state.data_dir.join("historical").join(format!("lichess_db_broadcast_{month}.pgn.zst"))); }
    }
    Ok(())
}

// ------------------------------------------------------------------ analisi

#[derive(Serialize, Clone)]
struct AnalysisProgress { done: usize, total: usize }

/// Valuta una posizione (punto di vista del bianco).
async fn eval_position(e: &Engine, fen: &str, movetime: u64) -> Res<PlyEval> {
    let b = Board::from_fen(fen).map_err(s)?;
    let white = b.turn() == Side::White;
    match b.status() {
        GameStatus::Checkmate { winner } => return Ok(PlyEval { cp: if winner == Side::White { 100_000 } else { -100_000 }, mate: None, best: None }),
        GameStatus::Stalemate | GameStatus::InsufficientMaterial => return Ok(PlyEval { cp: 0, mate: None, best: None }),
        GameStatus::Ongoing => {}
    }
    let r = e.go(&Position::Fen(fen.to_string()), &[], &GoParams::movetime(movetime)).await.map_err(s)?;
    let sc = r.lines.first().and_then(|l| l.score);
    let (cp, mate) = match sc { Some(Score::Cp(v)) => (Some(v), None), Some(Score::Mate(v)) => (None, Some(v)), None => (None, None) };
    Ok(PlyEval::from_side_to_move(cp, mate, white, r.best))
}

/// Valutazione di una singola posizione (usata da "E se…" per confrontare le linee).
#[tauri::command]
pub async fn engine_eval(state: State<'_, AppState>, fen: String, movetime_ms: u64) -> Res<PlyEval> {
    let e = engine(&state).await?;
    e.set_full_strength().await.map_err(s)?;
    eval_position(&e, &fen, movetime_ms.clamp(20, 20_000)).await
}

/// Analizza tutta la partita (mosse UCI da `fen`, o dalla posizione iniziale). I risultati sono in cache.
#[tauri::command]
pub async fn analysis_run(app: AppHandle, state: State<'_, AppState>, fen: Option<String>, moves: Vec<String>, movetime_ms: u64) -> Res<analysis::Report> {
    let movetime = movetime_ms.clamp(20, 5_000);
    let e = engine(&state).await?;
    let start = match &fen { Some(f) => Board::from_fen(f).map_err(s)?, None => Board::default() };
    let key = analysis::cache_key(&start.fen(), &moves, movetime, &e.name);
    if let Some(evals) = analysis::cache_get(&state.db.lock().unwrap(), &key, moves.len() + 1) {
        return analysis::report(fen.as_deref(), &moves, &evals).map_err(s);
    }
    state.analysis_cancel.store(false, std::sync::atomic::Ordering::SeqCst);
    e.set_full_strength().await.map_err(s)?;
    let mut b = start;
    let mut evals = Vec::with_capacity(moves.len() + 1);
    let total = moves.len() + 1;
    for i in 0..total {
        if state.analysis_cancel.load(std::sync::atomic::Ordering::SeqCst) { return Err("analysis cancelled".into()); }
        evals.push(eval_position(&e, &b.fen(), movetime).await?);
        let _ = app.emit("analysis-progress", AnalysisProgress { done: i + 1, total });
        if let Some(m) = moves.get(i) { b.play_uci(m).map_err(s)?; }
    }
    analysis::cache_put(&state.db.lock().unwrap(), &key, &evals).map_err(s)?;
    analysis::report(fen.as_deref(), &moves, &evals).map_err(s)
}

#[tauri::command]
pub fn analysis_cancel(state: State<'_, AppState>) {
    state.analysis_cancel.store(true, std::sync::atomic::Ordering::SeqCst);
    if let Ok(g) = state.engine.try_lock() { if let Some(e) = g.as_ref() { let _ = e.stop(); } }
}

// ---- Tornei locali ----

#[tauri::command]
pub fn tournament_create(state: State<'_, AppState>, name: String, opponents: u32, elo_start: u32, elo_step: u32, user_white_first: bool) -> Res<tournament::Tournament> {
    tournament::create(&state.db.lock().unwrap(), &tournament::Config { name, opponents, elo_start, elo_step, user_white_first }).map_err(s)
}

#[tauri::command]
pub fn tournament_list(state: State<'_, AppState>) -> Res<Vec<tournament::Tournament>> { tournament::list(&state.db.lock().unwrap()).map_err(s) }

#[tauri::command]
pub fn tournament_record(state: State<'_, AppState>, id: String, round: u32, outcome: String) -> Res<tournament::Tournament> {
    let o = tournament::Outcome::parse(&outcome).ok_or_else(|| "unknown outcome".to_string())?;
    tournament::record(&state.db.lock().unwrap(), &id, round, o).map_err(s)
}

#[tauri::command]
pub fn tournament_remove(state: State<'_, AppState>, id: String) -> Res<()> { tournament::remove(&state.db.lock().unwrap(), &id).map_err(s) }
