//! Stress test del repertorio: per ogni punto in cui l'avversario può scegliere, il motore propone
//! le sue alternative ragionevoli; quelle che il repertorio non copre sono varianti da preparare.
//!
//! La parte che parla col motore sta nel comando Tauri; qui c'è la logica pura (testabile senza motore).

use crate::chess::Board;
use crate::engine::parse::Info;
use crate::error::Result;
use crate::personality::{self, cp_of, Style, SPECIFIC_STYLES};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

/// Una linea del repertorio.
#[derive(Clone, Debug)]
pub struct Line {
    pub opening_id: i64,
    pub name: String,
    pub eco: String,
    pub user_white: bool,
    pub uci: Vec<String>,
}

/// Una posizione in cui muove l'avversario e il repertorio prevede almeno una sua risposta.
#[derive(Clone, Debug)]
pub struct Node {
    pub fen: String,
    pub path: Vec<String>,
    pub user_white: bool,
    pub covered: BTreeSet<String>,
    pub opening_id: i64,
    pub name: String,
    pub eco: String,
}

fn key(fen: &str) -> String { fen.split(' ').take(4).collect::<Vec<_>>().join(" ") }

/// Tutte le posizioni "scelta dell'avversario" dell'albero del repertorio, le più vicine alla radice per prime.
pub fn opponent_nodes(lines: &[Line]) -> Result<Vec<Node>> {
    let mut map: BTreeMap<(bool, String), Node> = BTreeMap::new();
    for l in lines {
        let mut b = Board::default();
        let mut path: Vec<String> = vec![];
        for (i, m) in l.uci.iter().enumerate() {
            let white_to_move = i % 2 == 0;
            if white_to_move != l.user_white {
                let fen = b.fen();
                let n = map.entry((l.user_white, key(&fen))).or_insert_with(|| Node {
                    fen: fen.clone(), path: path.clone(), user_white: l.user_white, covered: BTreeSet::new(),
                    opening_id: l.opening_id, name: l.name.clone(), eco: l.eco.clone(),
                });
                n.covered.insert(m.clone());
            }
            b.play_uci(m)?;
            path.push(m.clone());
        }
    }
    let mut v: Vec<Node> = map.into_values().collect();
    v.sort_by(|a, b| a.path.len().cmp(&b.path.len()).then(a.fen.cmp(&b.fen)));
    Ok(v)
}

#[derive(Clone, Debug, Serialize)]
pub struct Finding {
    pub opening_id: i64,
    pub name: String,
    pub eco: String,
    pub user_white: bool,
    /// Semimossa a cui l'avversario esce dal repertorio.
    pub ply: usize,
    pub path: Vec<String>,
    /// Il percorso in notazione SAN con numeri di mossa (es. `1. e4 e5 2. Nf3`).
    pub path_san: String,
    pub mv_uci: String,
    pub mv_san: String,
    /// Valutazione per l'utente dopo la mossa dell'avversario (centipawn; i matti sono ±100000).
    pub user_cp: i32,
    /// Quanto la mossa è peggiore della migliore per l'avversario.
    pub loss_cp: i32,
    /// Stili di avversario che sceglierebbero questa mossa.
    pub styles: Vec<String>,
    /// Continuazione consigliata dal motore (inizia con la mossa dell'avversario).
    pub pv: Vec<String>,
    /// "danger" se l'utente sta peggio di mezzo pedone, "playable" altrimenti.
    pub severity: &'static str,
}

/// Alternative non coperte per un nodo, dalle linee MultiPV (punteggi dal punto di vista di chi muove, cioè l'avversario).
pub fn findings(node: &Node, lines: &[Info], tolerance_cp: i32) -> Result<Vec<Finding>> {
    let cands: Vec<&Info> = lines.iter().filter(|l| !l.pv.is_empty()).collect();
    let Some(best) = cands.iter().map(|l| cp_of(l)).max() else { return Ok(vec![]) };
    // Quali stili sceglierebbero quale mossa (Imprevedibile: più estrazioni).
    let mut by_style: BTreeMap<String, BTreeSet<&'static str>> = BTreeMap::new();
    for st in SPECIFIC_STYLES {
        let seeds: &[u64] = if st == Style::Unpredictable { &[1, 2, 3, 4, 5, 6] } else { &[1] };
        for &seed in seeds {
            if let Some(m) = personality::pick(&node.fen, lines, st, seed)? {
                by_style.entry(m).or_default().insert(style_name(st));
            }
        }
    }
    let board = Board::from_fen(&node.fen)?;
    let path_san = {
        let mut b = Board::default();
        let mut parts = vec![];
        for (i, m) in node.path.iter().enumerate() {
            let san = b.play_uci(m)?;
            parts.push(if i % 2 == 0 { format!("{}. {san}", i / 2 + 1) } else { san });
        }
        parts.join(" ")
    };
    let mut out = vec![];
    for l in cands {
        let mv = &l.pv[0];
        if node.covered.contains(mv) { continue; }
        let loss = best - cp_of(l);
        if loss > tolerance_cp { continue; }
        let mut b = board.clone();
        let san = b.play_uci(mv)?;
        let user_cp = -cp_of(l);
        out.push(Finding {
            opening_id: node.opening_id, name: node.name.clone(), eco: node.eco.clone(), user_white: node.user_white,
            ply: node.path.len(), path: node.path.clone(), path_san: path_san.clone(), mv_uci: mv.clone(), mv_san: san, user_cp, loss_cp: loss,
            styles: by_style.get(mv).map(|s| s.iter().map(|x| x.to_string()).collect()).unwrap_or_default(),
            pv: l.pv.clone(),
            severity: if user_cp <= -50 { "danger" } else { "playable" },
        });
    }
    Ok(out)
}

fn style_name(s: Style) -> &'static str {
    match s { Style::Neutral => "neutral", Style::Aggressive => "aggressive", Style::Defensive => "defensive", Style::Positional => "positional", Style::Tactical => "tactical", Style::Unpredictable => "unpredictable" }
}

/// Ordina: prima le varianti più pericolose per l'utente, poi quelle scelte da più stili, poi le più vicine alla radice.
pub fn rank(f: &mut [Finding]) {
    f.sort_by(|a, b| a.user_cp.cmp(&b.user_cp).then(b.styles.len().cmp(&a.styles.len())).then(a.ply.cmp(&b.ply)).then(a.mv_uci.cmp(&b.mv_uci)));
}

/// Linea di allenamento mirato: percorso fino alla deviazione + continuazione del motore (al massimo `max_plies` semimosse in tutto).
/// Termina sempre con una mossa dell'utente, in modo che la linea finisca dopo la sua risposta.
pub fn training_line(f: &Finding, max_plies: usize) -> Vec<String> {
    let mut line = f.path.clone();
    line.extend(f.pv.iter().cloned());
    line.truncate(max_plies.max(f.path.len() + 2));
    // la mossa dell'utente è a indice pari se bianco
    let user_parity = if f.user_white { 0 } else { 1 };
    while !line.is_empty() && (line.len() - 1) % 2 != user_parity { line.pop(); }
    line
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::parse::Score;

    fn line(id: i64, white: bool, uci: &str) -> Line {
        Line { opening_id: id, name: format!("L{id}"), eco: "C50".into(), user_white: white, uci: uci.split(' ').map(String::from).collect() }
    }
    fn info(mv: &str, cp: i32, pv_tail: &str) -> Info {
        let mut pv = vec![mv.to_string()];
        pv.extend(pv_tail.split_whitespace().map(String::from));
        Info { depth: Some(12), multipv: 1, score: Some(Score::Cp(cp)), nodes: None, nps: None, time_ms: None, pv }
    }

    #[test]
    fn tree_nodes_merge_branches_and_skip_leaf_positions() {
        // Bianco: 1.e4 e5 2.Nf3 Nc6 3.Bc4 e 1.e4 e5 2.Nf3 Nf6 3.Nxe5
        let lines = vec![line(1, true, "e2e4 e7e5 g1f3 b8c6 f1c4"), line(2, true, "e2e4 e7e5 g1f3 g8f6 f3e5")];
        let nodes = opponent_nodes(&lines).unwrap();
        // L'avversario sceglie dopo 1.e4 (e5) e dopo 2.Nf3 (Nc6 / Nf6); dopo la 3ª mossa del bianco la linea finisce.
        assert_eq!(nodes.len(), 2);
        assert_eq!(nodes[0].path, vec!["e2e4"]);
        assert_eq!(nodes[0].covered.iter().cloned().collect::<Vec<_>>(), vec!["e7e5"]);
        assert_eq!(nodes[1].path.len(), 3);
        assert_eq!(nodes[1].covered.len(), 2, "the two lines share the node after 2.Nf3");
    }

    #[test]
    fn transpositions_share_a_node() {
        let lines = vec![line(1, true, "d2d4 g8f6 c2c4 e7e6"), line(2, true, "c2c4 g8f6 d2d4 e7e6")];
        let nodes = opponent_nodes(&lines).unwrap();
        let after_both = nodes.iter().filter(|n| n.path.len() == 3).count();
        assert_eq!(after_both, 1, "same position reached by two move orders");
    }

    #[test]
    fn black_repertoire_nodes_are_after_white_moves() {
        let lines = vec![line(1, false, "e2e4 c7c5 g1f3 d7d6")];
        let nodes = opponent_nodes(&lines).unwrap();
        // Il Nero è l'utente: l'avversario (Bianco) sceglie alla radice e dopo ...c5.
        assert_eq!(nodes.iter().map(|n| n.path.len()).collect::<Vec<_>>(), vec![0, 2]);
        assert!(nodes.iter().all(|n| !n.user_white));
    }

    #[test]
    fn findings_report_only_uncovered_reasonable_moves() {
        let lines = vec![line(1, true, "e2e4 e7e5 g1f3 b8c6 f1c4")];
        let nodes = opponent_nodes(&lines).unwrap();
        let n = &nodes[1]; // dopo 1.e4 e5 2.Nf3: il Nero può giocare Nc6 (coperta), Nf6, d6; a7a6 è troppo debole
        let mls = vec![info("b8c6", 20, ""), info("g8f6", 10, "f3e5 d7d6"), info("d7d6", -20, ""), info("a7a6", -150, "")];
        let f = findings(n, &mls, 100).unwrap();
        let mvs: Vec<_> = f.iter().map(|x| x.mv_uci.as_str()).collect();
        assert_eq!(mvs, vec!["g8f6", "d7d6"], "Nc6 is covered, a6 is too weak to be a real option");
        assert_eq!(f[0].mv_san, "Nf6");
        assert_eq!(f[0].user_cp, -10);
        assert_eq!(f[0].loss_cp, 10);
        assert_eq!(f[0].severity, "playable");
        assert_eq!(f[0].ply, 3);
        assert_eq!(f[0].path_san, "1. e4 e5 2. Nf3");
    }

    #[test]
    fn severity_and_ranking_put_dangerous_lines_first() {
        let lines = vec![line(1, true, "e2e4 e7e5 g1f3 b8c6 f1c4")];
        let n = &opponent_nodes(&lines).unwrap()[1];
        let mls = vec![info("g8f6", 60, "f3e5"), info("d7d6", 40, ""), info("b8c6", 80, "")];
        let mut f = findings(n, &mls, 100).unwrap();
        // Nf6 vale +60 per l'avversario => -60 per l'utente: pericolosa.
        rank(&mut f);
        assert_eq!(f[0].mv_uci, "g8f6");
        assert_eq!(f[0].severity, "danger");
        assert_eq!((f[1].mv_uci.as_str(), f[1].user_cp, f[1].severity), ("d7d6", -40, "playable"));
    }

    #[test]
    fn training_line_ends_on_the_users_move_and_is_legal() {
        let lines = vec![line(1, true, "e2e4 e7e5 g1f3 b8c6 f1c4")];
        let n = &opponent_nodes(&lines).unwrap()[1];
        let mls = vec![info("g8f6", 10, "f3e5 d7d6 e5f3 f6e4")];
        let f = &findings(n, &mls, 100).unwrap()[0];
        let l = training_line(f, 8);
        assert_eq!(l.len() % 2, 1, "white user: the line ends on a white move");
        let mut b = Board::default();
        for m in &l { b.play_uci(m).unwrap(); }
        assert_eq!(&l[..3], &["e2e4", "e7e5", "g1f3"]);
        assert_eq!(l[3], "g8f6");
    }

    #[test]
    fn styles_are_attributed_to_moves_actually_picked() {
        let lines = vec![line(1, true, "e2e4 e7e5 g1f3 b8c6 f1c4")];
        let n = &opponent_nodes(&lines).unwrap()[1];
        let mls = vec![info("g8f6", 10, ""), info("d7d6", 5, "")];
        let f = findings(n, &mls, 100).unwrap();
        let tagged: usize = f.iter().map(|x| x.styles.len()).sum();
        assert!(tagged >= 4, "every specific style picks some move: {f:?}");
    }
}
