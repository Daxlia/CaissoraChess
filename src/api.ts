// Wrapper tipizzati dei comandi Tauri. Gli argomenti Rust snake_case diventano camelCase in JS.
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export interface TournamentStandings { played: number; total: number; points: number; wins: number; draws: number; losses: number; complete: boolean; performance: number | null }
export interface Tournament { id: string; name: string; created_at: string; opponents: { name: string; elo: number; style: string }[]; colors: ("white" | "black")[]; results: ("win" | "draw" | "loss" | null)[]; standings: TournamentStandings }
export interface BoardAfter { fen: string; san: string; status: "ongoing" | "checkmate" | "stalemate" | "insufficient_material"; winner: "white" | "black" | null; check: boolean; check_square: string | null }
export interface EngineInfo { name: string; elo_min: number | null; elo_max: number | null }
export interface BestMove { best: string | null; cp: number | null; mate: number | null }
export interface Opening { id: number; eco: string; name: string; pgn: string; uci: string }
export interface PracticeStart { fen: string; opponent_moves: string[]; hint: [string, string] | null; finished: boolean }
export interface PracticeStep { verdict: "on_line" | "deviation" | "illegal"; expected: string | null; opponent_reply: string | null; finished: boolean; fen: string; hint: [string, string] | null }
export interface PuzzleQuery { rating_min?: number | null; rating_max?: number | null; themes?: string[]; opening_tag?: string | null; partition?: number | null; saved_only?: boolean; unsolved_only?: boolean }
export interface PuzzleSummary { id: string; partition: number; rating: number; themes: string[]; opening_tags: string[]; saved: boolean; solved: boolean }
export interface PuzzleStats { attempts: number; solved: number; clean: number; streak: number; avg_ms: number; recent_solved_rating: number | null; by_theme: { theme: string; attempts: number; solved: number }[]; saved: number }
export interface PuzzleOverview { partitions: { n: number; installed: boolean; rows: number | null; index_rows: number | null }[]; total: number; themes: [string, number][]; index_loaded: boolean; stats: PuzzleStats }
export interface PuzzleStart { id: string; rating: number; themes: string[]; opening_tags: string[]; fen_before: string; opponent_move: string; fen: string; user_is_white: boolean; saved: boolean; plays: number }
export interface PuzzleMoveResult { status: "correct" | "wrong" | "illegal"; reply: string | null; solved: boolean; fen: string }
export interface HistSource { id: string; name: string; licence: string; licence_url: string; url: string; games: number; skipped: number }
export interface HistQuery { text?: string | null; year_min?: number | null; year_max?: number | null; result?: string | null; min_elo?: number | null; source?: string | null }
export interface HistSummary { id: number; source: string; event: string; date: string; white: string; black: string; result: string; white_elo: number | null; black_elo: number | null; opening: string; note: string; plies: number }
export interface HistDetail extends HistSummary { site: string; round: string; eco: string; url: string; moves_uci: string; licence: string; licence_url: string; attribution: string; source_name: string }
export interface PlyEval { cp: number; mate: number | null; best: string | null }
export type MoveClass = "best" | "good" | "inaccuracy" | "mistake" | "blunder";
export interface MoveReport { ply: number; san: string; uci: string; white: boolean; loss: number; class: MoveClass; best_san: string | null; best_uci: string | null; cp_after: number; mate_after: number | null }
export interface AnalysisReport { moves: MoveReport[]; accuracy_white: number; accuracy_black: number; decisive: number[]; curve: number[]; counts_white: number[]; counts_black: number[] }
export interface GameRow { id: number; played_at: string; opponent: string; engine_elo: number | null; time_control: string; user_is_white: boolean; result: string; moves_uci: string }

export interface InstalledTheme { id: string; installed_at: string; manifest: unknown }

export const api = {
  legalMoves: (fen: string) => invoke<string[]>("board_legal_moves", { fen }),
  play: (fen: string, uci: string) => invoke<BoardAfter>("board_play", { fen, uci }),
  drawStatus: (moves: string[], fen?: string | null) => invoke<"threefold_repetition" | "fifty_move_rule" | null>("game_draw_status", { moves, fen: fen ?? null }),
  engineStart: () => invoke<EngineInfo>("engine_start"),
  engineSetStrength: (elo: number | null) => invoke<void>("engine_set_strength", { elo }),
  engineNewGame: () => invoke<void>("engine_new_game"),
  engineGo: (fen: string | null, moves: string[], movetimeMs: number, style?: string, seed?: number) => invoke<BestMove>("engine_go", { fen, moves, movetimeMs, style: style ?? null, seed: seed ?? null }),
  puzzlesOverview: () => invoke<PuzzleOverview>("puzzles_overview"),
  puzzlesFetchIndex: () => invoke<boolean>("puzzles_fetch_index"),
  puzzlesDownload: (n: number) => invoke<number>("puzzles_download", { n }),
  puzzlesRemove: (n: number) => invoke<void>("puzzles_remove", { n }),
  puzzlesFind: (query: PuzzleQuery, limit = 50, offset = 0) => invoke<{ total: number; items: PuzzleSummary[] }>("puzzles_find", { query, limit, offset }),
  puzzlesStart: (id: string | null, query: PuzzleQuery | null, seed: number) => invoke<PuzzleStart | null>("puzzles_start", { id, query, seed }),
  puzzlesMove: (uci: string) => invoke<PuzzleMoveResult>("puzzles_move", { uci }),
  puzzlesHint: () => invoke<string | null>("puzzles_hint"),
  puzzlesGiveUp: () => invoke<string[]>("puzzles_give_up"),
  puzzlesSave: (id: string, saved: boolean) => invoke<void>("puzzles_save", { id, saved }),
  histOverview: () => invoke<HistSource[]>("hist_overview"),
  histFind: (query: HistQuery, limit = 50, offset = 0) => invoke<{ total: number; items: HistSummary[] }>("hist_find", { query, limit, offset }),
  histGet: (id: number) => invoke<HistDetail | null>("hist_get", { id }),
  histDownload: (month: string) => invoke<{ games: number; skipped: number }>("hist_download", { month }),
  histRemove: (id: string) => invoke<void>("hist_remove", { id }),
  engineEval: (fen: string, movetimeMs: number) => invoke<PlyEval>("engine_eval", { fen, movetimeMs }),
  analysisRun: (fen: string | null, moves: string[], movetimeMs: number) => invoke<AnalysisReport>("analysis_run", { fen, moves, movetimeMs }),
  analysisCancel: () => invoke<void>("analysis_cancel"),
  onAnalysisProgress: (cb: (p: { done: number; total: number }) => void): Promise<UnlistenFn> => listen("analysis-progress", (e) => cb(e.payload as { done: number; total: number })),
  adaptiveSuggest: (current: number, min: number, max: number) => invoke<number>("adaptive_suggest", { current, min, max }),
  engineStop: () => invoke<void>("engine_stop"),
  openingsEnsure: () => invoke<number>("openings_ensure"),
  openingsSearch: (query: string, limit?: number) => invoke<Opening[]>("openings_search", { query, limit }),
  openingsSaved: () => invoke<Opening[]>("openings_saved"),
  openingsSave: (openingId: number, saved: boolean) => invoke<void>("openings_set_saved", { openingId, saved }),
  practiceStart: (openingId: number, userWhite: boolean, mode: "guided" | "recall") => invoke<PracticeStart>("practice_start", { openingId, userWhite, mode }),
  practiceMove: (uci: string) => invoke<PracticeStep>("practice_move", { uci }),
  stressRun: (movetimeMs: number, maxNodes: number) => invoke<StressFinding[]>("stress_run", { movetimeMs, maxNodes }),
  onStressProgress: (cb: (p: { done: number; total: number }) => void): Promise<UnlistenFn> => listen("stress-progress", (e) => cb(e.payload as { done: number; total: number })),
  practiceStartLine: (uci: string[], userWhite: boolean, mode: "guided" | "recall") => invoke<PracticeStart>("practice_start_line", { uci, userWhite, mode }),
  scenarioValidate: (sc: Scenario) => invoke<void>("scenario_validate", { sc }),
  scenarioSave: (sc: Scenario) => invoke<string>("scenario_save", { sc }),
  scenarioList: () => invoke<SavedScenario[]>("scenario_list"),
  scenarioRemove: (id: string) => invoke<void>("scenario_remove", { id }),
  scenarioEncode: (sc: Scenario) => invoke<string>("scenario_encode", { sc }),
  scenarioDecode: (code: string) => invoke<Scenario>("scenario_decode", { code }),
  tournamentCreate: (name: string, opponents: number, eloStart: number, eloStep: number, userWhiteFirst: boolean) => invoke<Tournament>("tournament_create", { name, opponents, eloStart, eloStep, userWhiteFirst }),
  tournamentList: () => invoke<Tournament[]>("tournament_list"),
  tournamentRecord: (id: string, round: number, outcome: "win" | "draw" | "loss") => invoke<Tournament>("tournament_record", { id, round, outcome }),
  tournamentRemove: (id: string) => invoke<void>("tournament_remove", { id }),
  scenarioProgress: () => invoke<{ chapter_id: string; attempts: number; completed: boolean }[]>("scenario_progress"),
  scenarioRecord: (chapter: string, success: boolean) => invoke<void>("scenario_record", { chapter, success }),
  scenarioStatus: (fen: string, moves: string[]) => invoke<"ongoing" | "white" | "black" | "draw">("scenario_status", { fen, moves }),
  scenarioEvaluate: (goal: ScenarioGoal, end: "ongoing" | "won" | "lost" | "drawn", userMoves: number, timedOut: boolean) => invoke<{ state: "continue" | "success" | "failure"; reason?: "lost" | "drawn" | "too_slow" | "timeout" }>("scenario_evaluate", { goal, end, userMoves, timedOut }),
  companionComment: (prev: CompanionEval | null, now: CompanionEval, seed: number) => invoke<CompanionComment>("companion_comment", { prev, now, seed }),
  companionOpening: (moves: string[]) => invoke<[string, string] | null>("companion_opening", { moves }),
  localesInstalled: () => invoke<LocaleInfo[]>("locales_installed"),
  localesRemote: () => invoke<string[]>("locales_remote"),
  localesInstall: (code: string) => invoke<LocaleInfo>("locales_install", { code }),
  localesLoad: (code: string) => invoke<Record<string, unknown>>("locales_load", { code }),
  localesRemove: (code: string) => invoke<void>("locales_remove", { code }),
  backupCreate: () => invoke<BackupFile>("backup_create"),
  backupList: () => invoke<BackupFile[]>("backup_list"),
  backupRestoreSaved: (name: string) => invoke<BackupReport>("backup_restore_saved", { name }),
  backupRestoreBytes: (bytes: Uint8Array) => invoke<BackupReport>("backup_restore_bytes", bytes),
  dnaProfile: () => invoke<DnaProfile>("dna_profile"),
  memorySummary: () => invoke<MemorySummary>("memory_summary"),
  memoryAdd: (openingId: number, colour: "w" | "b") => invoke<void>("memory_add", { openingId, colour }),
  memoryRemove: (openingId: number, colour: "w" | "b") => invoke<void>("memory_remove", { openingId, colour }),
  memoryRepertoire: () => invoke<MemoryCard[]>("memory_repertoire"),
  memoryDue: (limit?: number) => invoke<MemoryCard[]>("memory_due", { limit }),
  memoryGrade: (openingId: number, colour: "w" | "b", outcome: "clean" | "hinted" | "failed") => invoke<MemoryCard>("memory_grade", { openingId, colour, outcome }),
  memoryLeastKnown: (limit?: number) => invoke<MemoryCard[]>("memory_least_known", { limit }),
  memoryQuestion: (fromRepertoire: boolean) => invoke<MemoryQuestion>("memory_question", { fromRepertoire }),
  memoryAnswer: (openingId: number, correct: boolean) => invoke<void>("memory_answer", { openingId, correct }),
  practiceHint: () => invoke<[string, string] | null>("practice_hint"),
  gamesSave: (g: { opponent: string; engineElo: number | null; timeControl: string; userIsWhite: boolean; result: string; movesUci: string }) => invoke<number>("games_save", g),
  gamesList: () => invoke<GameRow[]>("games_list"),
  settingsAll: () => invoke<Record<string, string>>("settings_get_all"),
  settingsSet: (key: string, value: string) => invoke<void>("settings_set", { key, value }),
  themesImport: (bytes: Uint8Array) => invoke<InstalledTheme>("themes_import", bytes),
  themesList: () => invoke<InstalledTheme[]>("themes_list"),
  themesRemove: (id: string) => invoke<void>("themes_remove", { id }),
  themeAsset: async (id: string, path: string): Promise<ArrayBuffer> => invoke<ArrayBuffer>("theme_asset", { id, path }),
  onDownloadProgress: (cb: (p: { name: string; done: number; total: number | null }) => void): Promise<UnlistenFn> =>
    listen("download-progress", (e) => cb(e.payload as { name: string; done: number; total: number | null })),
};

export const errText = (e: unknown): string => (typeof e === "string" ? e : e instanceof Error ? e.message : String(e));

export interface MemoryCard { opening: Opening; colour: "w" | "b"; ease: number; interval_days: number; due_at: number; reps: number; lapses: number; attempts: number; successes: number; last_at: number | null; weakness: number }
export interface MemorySummary { total: number; due: number; learned: number; recognition_seen: number; recognition_correct: number }
export interface MemoryQuestion { fen: string; moves_san: string[]; answer: number; choices: { id: number; eco: string; name: string }[] }

export interface DnaScores { aggression: number | null; tactics: number | null; defence: number | null; strategy: number | null; endgames: number | null }
export interface DnaHabit { mv: string; count: number; of: number }
export interface DnaProfile {
  games: number; wins: number; draws: number; losses: number; avg_plies: number;
  scores: DnaScores; samples: DnaScores;
  evolution: { first_game: number; last_game: number; date: string; games: number; scores: DnaScores }[];
  first_move_white: DnaHabit | null; reply_to_e4: DnaHabit | null; early_losses: number;
  label: "attacker" | "positional" | "resilient" | "endgame" | "balanced" | "unknown";
}

export interface StressFinding {
  opening_id: number; name: string; eco: string; user_white: boolean; ply: number; path: string[]; path_san: string;
  mv_uci: string; mv_san: string; user_cp: number; loss_cp: number; styles: string[]; pv: string[]; severity: "danger" | "playable";
}

export interface LocaleInfo { code: string; name: string; coverage: { total: number; translated: number } }
export interface BackupFile { name: string; bytes: number; path: string }
export interface BackupReport { created: string; restored: Record<string, number>; skipped: number; themes: number; themes_failed: string[] }

export interface CompanionEval { cp: number | null; mate: number | null }
export interface CompanionComment { class: "best" | "good" | "inaccuracy" | "mistake" | "blunder"; variant: number; status: "winning" | "losing" | "equal" | "mating" | "mated" | null; mate: number | null; loss_pp: number }

export type ScenarioGoal = { kind: "win"; within: number | null } | { kind: "survive"; moves: number };
export interface Scenario { name: string; fen: string; color: "white" | "black"; elo: number | null; style: string; seconds: number | null; goal: ScenarioGoal; note: string }
export type SavedScenario = Scenario & { id: string; created_at: string };
