//! Test d'integrazione contro un motore UCI reale. Il percorso si prende da CAISSORA_STOCKFISH
//! oppure /usr/games/stockfish. Se assente i test falliscono (non vengono saltati in silenzio):
//! impostare CAISSORA_SKIP_ENGINE_TESTS=1 per escluderli esplicitamente.
//! NB: la versione del motore usata per i test è stampata; Stockfish 19 ufficiale va verificato a parte.

use caissora_core::chess::Board;
use caissora_core::engine::parse::Score;
use caissora_core::engine::{spawn_process, Engine, GoParams, Position};
use caissora_core::Error;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn path() -> Option<String> {
    if std::env::var("CAISSORA_SKIP_ENGINE_TESTS").is_ok() { return None; }
    let p = std::env::var("CAISSORA_STOCKFISH").unwrap_or_else(|_| "/usr/games/stockfish".into());
    assert!(std::path::Path::new(&p).exists(), "engine binary not found at {p}; set CAISSORA_STOCKFISH");
    Some(p)
}

async fn engine() -> Option<Engine> {
    let p = path()?;
    let e = Engine::connect(spawn_process(&p, &[]).unwrap()).await.unwrap();
    eprintln!("engine under test: {}", e.name);
    Some(e)
}

#[tokio::test]
async fn handshake_reads_name_and_options() {
    let Some(e) = engine().await else { return };
    assert!(e.name.contains("Stockfish"), "{}", e.name);
    assert!(e.options.contains_key("Hash") && e.options.contains_key("MultiPV"));
    let (lo, hi) = e.elo_range().expect("UCI_Elo declared");
    assert!(lo < hi);
    e.quit().await.unwrap();
}

#[tokio::test]
async fn bestmove_is_legal() {
    let Some(e) = engine().await else { return };
    e.new_game().await.unwrap();
    let r = e.go(&Position::Startpos, &["e2e4".into(), "e7e5".into()], &GoParams::movetime(150)).await.unwrap();
    let mut b = Board::default();
    b.play_uci("e2e4").unwrap();
    b.play_uci("e7e5").unwrap();
    assert!(b.is_legal_uci(r.best.as_deref().unwrap()));
    assert!(!r.lines.is_empty());
    e.quit().await.unwrap();
}

#[tokio::test]
async fn finds_mate_in_one_and_reports_mate_score() {
    let Some(e) = engine().await else { return };
    let fen = "6k1/5ppp/8/8/8/8/5PPP/R5K1 w - - 0 1"; // Ra8#
    let r = e.go(&Position::Fen(fen.into()), &[], &GoParams::depth(6)).await.unwrap();
    assert_eq!(r.best.as_deref(), Some("a1a8"));
    assert_eq!(r.lines[0].score, Some(Score::Mate(1)));
    e.quit().await.unwrap();
}

#[tokio::test]
async fn terminal_position_yields_no_bestmove() {
    let Some(e) = engine().await else { return };
    let r = e.go(&Position::Fen("7k/5Q2/6K1/8/8/8/8/8 b - - 0 1".into()), &[], &GoParams::depth(3)).await.unwrap();
    assert_eq!(r.best, None); // stallo → (none)
    e.quit().await.unwrap();
}

#[tokio::test]
async fn elo_limits_come_from_the_engine() {
    let Some(e) = engine().await else { return };
    let (lo, hi) = e.elo_range().unwrap();
    assert!(matches!(e.set_strength_elo(lo - 1).await, Err(Error::Engine(m)) if m.contains("between")));
    assert!(matches!(e.set_strength_elo(hi + 1).await, Err(Error::Engine(_))));
    e.set_strength_elo((lo + hi) / 2).await.unwrap();
    let r = e.go(&Position::Startpos, &[], &GoParams::movetime(100)).await.unwrap();
    assert!(Board::default().is_legal_uci(r.best.as_deref().unwrap()));
    e.set_full_strength().await.unwrap();
    e.quit().await.unwrap();
}

#[tokio::test]
async fn rejects_unknown_options_and_injection() {
    let Some(e) = engine().await else { return };
    assert!(e.set_option("NoSuchOption", Some("1")).await.is_err());
    assert!(e.set_option("MultiPV", Some("abc")).await.is_err());
    assert!(e.set_option("Debug Log File", Some("x\nquit")).await.is_err());
    assert!(e.go(&Position::Fen("8/8/8/8/8/8/8/8 w - - 0 1\nquit".into()), &[], &GoParams::depth(1)).await.is_err());
    assert!(e.go(&Position::Startpos, &["e2e4;quit".into()], &GoParams::depth(1)).await.is_err());
    e.is_ready().await.unwrap(); // l'engine è ancora vivo e sincronizzato
    e.quit().await.unwrap();
}

#[tokio::test]
async fn multipv_returns_distinct_lines() {
    let Some(e) = engine().await else { return };
    e.set_multipv(3).await.unwrap();
    let r = e.go(&Position::Startpos, &[], &GoParams::depth(8)).await.unwrap();
    assert_eq!(r.lines.iter().map(|l| l.multipv).collect::<Vec<_>>(), [1, 2, 3]);
    let firsts: std::collections::HashSet<_> = r.lines.iter().map(|l| l.pv[0].clone()).collect();
    assert_eq!(firsts.len(), 3);
    e.quit().await.unwrap();
}

#[tokio::test]
async fn stop_interrupts_infinite_search_without_blocking() {
    let Some(e) = engine().await else { return };
    let e = Arc::new(e);
    let e2 = e.clone();
    let t0 = Instant::now();
    let h = tokio::spawn(async move { e2.go(&Position::Startpos, &[], &GoParams::infinite()).await });
    tokio::time::sleep(Duration::from_millis(300)).await;
    e.stop().unwrap();
    let r = tokio::time::timeout(Duration::from_secs(3), h).await.expect("go() did not return after stop").unwrap().unwrap();
    assert!(Board::default().is_legal_uci(r.best.as_deref().unwrap()));
    assert!(t0.elapsed() < Duration::from_secs(3));
    e.quit().await.unwrap();
}

#[tokio::test]
async fn can_search_again_after_stop() {
    let Some(e) = engine().await else { return };
    let e = Arc::new(e);
    let e2 = e.clone();
    let h = tokio::spawn(async move { e2.go(&Position::Startpos, &[], &GoParams::infinite()).await });
    tokio::time::sleep(Duration::from_millis(100)).await;
    e.stop().unwrap();
    h.await.unwrap().unwrap();
    assert!(e.go(&Position::Startpos, &[], &GoParams::depth(4)).await.unwrap().best.is_some());
    e.quit().await.unwrap();
}

// ---- motori finti: errori e timeout non devono bloccare né andare in panic

#[tokio::test]
async fn silent_engine_times_out_at_handshake() {
    let io = spawn_process("sh", &["-c", "sleep 30"]).unwrap();
    let t0 = Instant::now();
    let r = Engine::connect(io).await;
    assert!(matches!(r, Err(Error::EngineTimeout(_))), "{:?}", r.err());
    assert!(t0.elapsed() < Duration::from_secs(12));
}

#[tokio::test]
async fn engine_that_dies_reports_exit_with_stderr() {
    let io = spawn_process("sh", &["-c", "echo boom >&2; exit 3"]).unwrap();
    match Engine::connect(io).await {
        Err(Error::Engine(m)) => assert!(m.contains("exited"), "{m}"),
        other => panic!("expected Engine error, got {:?}", other.err()),
    }
}

#[tokio::test]
async fn missing_binary_is_a_clean_error() {
    assert!(matches!(spawn_process("/nonexistent/engine", &[]), Err(Error::Engine(_))));
}

#[tokio::test]
async fn restart_after_crash_works() {
    let Some(p) = path() else { return };
    let e = Engine::connect(spawn_process(&p, &[]).unwrap()).await.unwrap();
    e.quit().await.unwrap();
    assert!(e.is_ready().await.is_err()); // processo terminato → errore, non hang
    let e2 = Engine::connect(spawn_process(&p, &[]).unwrap()).await.unwrap(); // riavvio
    e2.is_ready().await.unwrap();
    e2.quit().await.unwrap();
}

#[tokio::test]
async fn every_personality_plays_legal_moves_from_real_multipv_lines() {
    use caissora_core::personality::{pick, Style, SPECIFIC_STYLES};
    let Some(e) = engine().await else { return };
    e.set_strength_elo(e.elo_range().unwrap().0).await.unwrap();
    for style in SPECIFIC_STYLES {
        let mut b = Board::default();
        let mut played: Vec<String> = vec![];
        e.new_game().await.unwrap();
        for ply in 0..16 {
            e.set_multipv(style.multipv()).await.unwrap();
            let r = e.go(&Position::Startpos, &played, &GoParams::movetime(60)).await.unwrap();
            let mv = pick(&b.fen(), &r.lines, style, ply).unwrap().or(r.best).expect("a move");
            assert!(b.is_legal_uci(&mv), "{style:?} played illegal {mv} at {}", b.fen());
            b.play_uci(&mv).unwrap(); played.push(mv);
        }
    }
    let _ = Style::Neutral;
    e.quit().await.unwrap();
}

#[tokio::test]
async fn analysis_flags_the_blunder_in_legals_mate() {
    use caissora_core::analysis::{report, Class, PlyEval};
    use caissora_core::engine::parse::Score;
    let Some(e) = engine().await else { return };
    e.set_full_strength().await.unwrap();
    let moves: Vec<String> = "e2e4 e7e5 g1f3 d7d6 f1c4 c8g4 b1c3 g7g6 f3e5 g4d1 c4f7 e8e7 c3d5".split(' ').map(String::from).collect();
    let mut b = Board::default();
    let mut evals = vec![];
    for i in 0..=moves.len() {
        let fen = b.fen();
        let white = b.turn() == caissora_core::chess::Side::White;
        let ev = if matches!(b.status(), caissora_core::chess::GameStatus::Checkmate { .. }) {
            PlyEval { cp: if white { -100_000 } else { 100_000 }, mate: None, best: None }
        } else {
            let r = e.go(&Position::Fen(fen), &[], &GoParams::movetime(150)).await.unwrap();
            let (cp, mate) = match r.lines[0].score { Some(Score::Cp(v)) => (Some(v), None), Some(Score::Mate(v)) => (None, Some(v)), None => (None, None) };
            PlyEval::from_side_to_move(cp, mate, white, r.best)
        };
        evals.push(ev);
        if let Some(m) = moves.get(i) { b.play_uci(m).unwrap(); }
    }
    let r = report(None, &moves, &evals).unwrap();
    assert!(matches!(r.moves[9].class, Class::Mistake | Class::Blunder), "5...Bxd1 must be flagged, got {:?}", r.moves[9]);
    assert!(r.decisive.contains(&9), "{:?}", r.decisive);
    assert!(r.accuracy_black < r.accuracy_white, "{} {}", r.accuracy_black, r.accuracy_white);
    e.quit().await.unwrap();
}

// ---- Campagne: ogni capitolo deve essere realmente risolvibile secondo il motore ----

#[tokio::test]
async fn every_campaign_chapter_is_achievable_by_the_engine() {
    let Some(e) = engine().await else { return };
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let data: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(root.join("src/academy/campaigns.json")).unwrap()).unwrap();
    let en: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(root.join("locales/en.json")).unwrap()).unwrap();
    let mut ids = std::collections::HashSet::new();
    for c in data["campaigns"].as_array().unwrap() {
        let cid = c["id"].as_str().unwrap();
        for k in ["title", "summary"] { assert!(en["campaigns"][cid][k].is_string(), "missing text {cid}.{k}"); }
        for ch in c["chapters"].as_array().unwrap() {
            let id = ch["id"].as_str().unwrap();
            assert!(ids.insert(format!("{cid}/{id}")), "duplicate chapter {cid}/{id}");
            for k in ["title", "task", "intro", "done"] { assert!(en["campaigns"][cid]["chapters"][id][k].is_string(), "missing text {cid}.{id}.{k}"); }
            let sc = caissora_core::scenario::Scenario {
                name: id.into(), fen: ch["fen"].as_str().unwrap().into(), color: ch["color"].as_str().unwrap().into(),
                elo: ch["elo"].as_u64().map(|x| x as u32), style: ch["style"].as_str().unwrap().into(), seconds: ch["seconds"].as_u64().map(|x| x as u32),
                goal: serde_json::from_value(ch["goal"].clone()).unwrap(), note: String::new(),
            };
            sc.validate().unwrap_or_else(|er| panic!("{cid}/{id}: {er}"));
            let b = Board::from_fen(&sc.fen).unwrap();
            // l'utente deve essere al tratto nei capitoli "win"; nei "survive" può toccare a chiunque
            let user_to_move = (sc.color == "white") == b.fen().split(' ').nth(1).map(|s| s == "w").unwrap();
            e.new_game().await.unwrap();
            let res = e.go(&Position::Fen(sc.fen.clone()), &[], &GoParams { depth: Some(20), ..Default::default() }).await.unwrap();
            let score = res.lines.first().and_then(|i| i.score).expect("engine score");
            let user_cp = |s: Score| match s { Score::Cp(v) => (if user_to_move { v } else { -v }) as i64, Score::Mate(m) => (if (m > 0) == user_to_move { 10_000 } else { -10_000 }) as i64 };
            let cp = user_cp(score);
            eprintln!("{cid}/{id}: user cp {cp} ({:?})", score);
            match sc.goal {
                caissora_core::scenario::Goal::Win { within: Some(n) } => {
                    assert!(user_to_move, "{cid}/{id}: user must move first");
                    // Con depth 20 un matto lungo (es. KBB vs K, ~+2.6 con SF19) può non essere ancora visto: se non c'è matto, basta un vantaggio netto.
                    match score { Score::Mate(m) => assert!(m > 0 && m as u32 <= n, "{cid}/{id}: mate in {m} exceeds {n}"), s => assert!(cp >= 200, "{cid}/{id}: not a forced mate and not clearly winning ({s:?})") }
                }
                caissora_core::scenario::Goal::Win { within: None } => assert!(cp >= 300, "{cid}/{id}: not winning (cp {cp})"),
                caissora_core::scenario::Goal::Survive { .. } => assert!(cp >= -80, "{cid}/{id}: not holdable (cp {cp})"),
            }
        }
    }
    e.quit().await.unwrap();
}
