# CaissoraChess

Free, offline-first chess for **Windows, Linux and Android**. No ads, no accounts, no telemetry.
Tauri 2 · Rust (shakmaty, SQLite, UCI) · TypeScript · Canvas 2D + three.js.

Sections: **Play** (vs Stockfish with Elo/personalities/adaptive difficulty, local gauntlet tournaments, saved games) ·
**Training** (Opening Explorer, Opening Memory, Puzzle Explorer) · **Academy** (lessons, campaigns, scenario creator) ·
**Archive** (own games, historical games, Chess DNA) · **Themes** (`.cctheme`, Theme Studio) · **Settings** (language, backup/restore, companion).

## Build

Requirements: Node 22+, Rust stable, the Tauri 2 system libraries for your OS.

```bash
npm ci
node scripts/fetch-stockfish.mjs <target>     # official Stockfish sf_19, SHA-256 verified

# Linux (needs libwebkit2gtk-4.1-dev etc.)
node scripts/fetch-stockfish.mjs linux-x64    # or linux-arm64
npx tauri build                               # .deb + AppImage

# Windows (PowerShell, MSVC toolchain)
node scripts/fetch-stockfish.mjs windows-x64  # or windows-arm64
npx tauri build                               # NSIS installer

# Android (JDK 17, Android SDK + NDK 27, rustup targets aarch64-linux-android armv7-linux-androideabi)
node scripts/fetch-stockfish.mjs android-arm64 android-armv7
npx tauri android init
node scripts/android-prepare.mjs              # packages Stockfish, sets extractNativeLibs
npx tauri android build --apk --target aarch64 --target armv7
```

Development: `npx tauri dev`. Tests: `npm test` (frontend), `cargo test --workspace` (Rust).
Engine tests need a real Stockfish: `CAISSORA_STOCKFISH=/path/to/stockfish cargo test --workspace`
(they skip when none is found). `.github/workflows/build.yml` runs all of this in CI.

Android engine: Stockfish ships as `libstockfish.so` in `jniLibs/<abi>/`; Android extracts it to the app's native
library directory and the app runs it as a UCI child process (see `src-tauri/src/engine_path.rs`). There is no JNI/Kotlin code.

## Data

`caissora_data/` (puzzles, openings, puzzle index) is read-only input and is never modified.
To regenerate the puzzle index from the partitions: `cargo run -p puzzle-index --release -- caissora_data/puzzles <output-dir>`.
Opening data is downloaded from raw GitHub as parquet and imported into SQLite on first use.

## Translations

`locales/en.json` is the reference; `locales/template.json` is an identical empty-to-fill copy.

1. Copy `template.json` to `XX.json` (the file name is the language code, e.g. `IT.json`) and translate the values only; keep keys, `{placeholders}` and structure.
   Arrays are not allowed; lists use keyed objects (`"0"`, `"1"`, …). Set `meta.name` to the language's own name.
2. Missing keys fall back to English. Run `node scripts/check-i18n.mjs` to check the English files against the code.
3. Publish the file in `locales/` of the GitHub repository. The app lists files from there at startup and downloads the chosen one;
   the file is validated against `en.json` before use. The language is also chosen on first run.

## Themes (`.cctheme`)

A `.cctheme` is a ZIP with `theme.json` (+ images). Themes are purely declarative: no code. `theme.json` has `format` (1), `id`, `name`,
`version`, `author`, `license`, optional `description`/`sourceUrl`, and independent `board` and `pieces` sections (2D, 3D, HD/Ultra-HD textures,
animations, highlights, coordinates). Imports are validated before anything is written: manifest types and ranges, colours, safe relative paths,
allowed file types checked by real file signatures (PNG/JPEG/WebP), image size limits and zip-bomb limits (see the constants at the top of
`crates/core/src/theme.rs`, which is the format specification). Use **Themes → Create** (Theme Studio) to build, preview and export one;
**Import** (or drag-and-drop) to preview, install and remove.

## Backup

Settings → Backup creates a `.caissora` file (ZIP: database, settings, installed themes). Restoring validates it, then replaces the data atomically.

## Licences

CaissoraChess bundles **Stockfish (GPL-3.0)**, so the distributed app is effectively **GPL-3.0**. three.js (MIT), cburnett piece set (GPL-2.0+),
other crates/packages under their own permissive licences (see `Cargo.lock`/`package-lock.json`). Built-in themes are CC0-1.0.
Lichess puzzles/openings: CC0; Lichess Broadcast games: CC BY-SA 4.0 (attribution and provenance are stored with every imported game).

## Not verified / open problems

* Windows and Android builds were **not** built or run by the author; the Android engine bridge, `android-prepare.mjs` and the CI workflow are untested.
* No GPU, touch/pinch or Android performance testing. Visual checks were done in a real Tauri debug build under Xvfb (software rendering) on Linux.
* Network features (Lichess Broadcast download, remote language download, opening download) could not be exercised from the build sandbox.
* Engine Elo is limited to the range the engine reports (Stockfish: 1320–3190); lower requests are clamped and the UI says so.
