//! Dove si trova il binario Stockfish. Desktop: accanto all'eseguibile (installato) o in
//! `src-tauri/binaries` (sviluppo). Android: Stockfish è impacchettato come `libstockfish.so` in
//! `jniLibs/<abi>/` (vedi `scripts/android-prepare.mjs`); con `extractNativeLibs=true` Android lo
//! estrae in `nativeLibraryDir`, l'unica cartella da cui un'app può eseguire un binario (targetSdk ≥ 29).
//! Lo si avvia come processo figlio UCI, come su desktop: nessun codice JNI/Kotlin è necessario, perché
//! la cartella si ricava dalla mappa di memoria del processo (dove è caricata la libreria dell'app).

use std::path::PathBuf;

pub fn resolve() -> Result<PathBuf, String> {
    if let Ok(p) = std::env::var("CAISSORA_STOCKFISH") {
        return exists(PathBuf::from(p));
    }
    #[cfg(target_os = "android")]
    {
        let maps = std::fs::read_to_string("/proc/self/maps").map_err(|e| format!("cannot read /proc/self/maps: {e}"))?;
        let dir = native_lib_dir(&maps).ok_or("cannot locate the app's native library directory")?;
        return exists(dir.join("libstockfish.so"));
    }
    #[cfg(not(target_os = "android"))]
    {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let dir = exe.parent().ok_or("no executable directory")?;
        let name = if cfg!(windows) { "stockfish.exe" } else { "stockfish" };
        let installed = dir.join(name);
        if installed.exists() {
            return Ok(installed);
        }
        let dev = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("binaries").join(format!(
            "stockfish-{}{}",
            env!("CAISSORA_TARGET"),
            if cfg!(windows) { ".exe" } else { "" }
        ));
        exists(dev)
    }
}

fn exists(p: PathBuf) -> Result<PathBuf, String> {
    if p.exists() { Ok(p) } else { Err(format!("Stockfish binary not found at {}. Run `node scripts/fetch-stockfish.mjs`.", p.display())) }
}

/// Cartella delle librerie native dell'app, ricavata dalla mappa di memoria: la prima libreria mappata il cui
/// percorso contiene `/lib/<abi>/` (es. `/data/app/~~x/com.caissora.chess-y/lib/arm64/libcaissora_lib.so`).
#[allow(dead_code)]
pub(crate) fn native_lib_dir(maps: &str) -> Option<PathBuf> {
    for line in maps.lines() {
        let Some(path) = line.split_whitespace().nth(5) else { continue };
        if !path.starts_with("/data/app/") || !path.ends_with(".so") { continue; }
        let p = PathBuf::from(path);
        let dir = p.parent()?;
        let abi = dir.file_name()?.to_str()?;
        if dir.parent()?.file_name()?.to_str()? == "lib" && matches!(abi, "arm64" | "arm" | "x86" | "x86_64") {
            return Some(dir.to_path_buf());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn finds_native_dir_in_a_proc_maps_dump() {
        let maps = "7f00000000-7f00001000 r--p 00000000 fd:01 1 /system/lib64/libc.so
7f10000000-7f10002000 r-xp 00000000 fd:01 2 /data/app/~~abc==/com.caissora.chess-xyz==/lib/arm64/libcaissorachess_lib.so
7f20000000-7f20001000 rw-p 00000000 00:00 0 [anon:stack]";
        assert_eq!(native_lib_dir(maps), Some(PathBuf::from("/data/app/~~abc==/com.caissora.chess-xyz==/lib/arm64")));
        assert_eq!(native_lib_dir("7f00 r--p 0 fd:01 1 /system/lib64/libc.so"), None);
        assert_eq!(native_lib_dir(""), None);
    }
}
