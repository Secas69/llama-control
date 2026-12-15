//! Dateien neben der exe: JSON lesen und so schreiben, dass nie eine halbe Datei zurueckbleibt.

use crate::threads;
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Ordner mit modelle.json usw.: neben der exe; beim Entwickeln (target\...) das Projekt.
pub fn daten_ordner() -> PathBuf {
    // zum Testen mit leerem Ordner
    #[cfg(debug_assertions)]
    if let Some(o) = std::env::var_os("LLAMA_CONTROL_DATEN") {
        return o.into();
    }
    let exe = std::env::current_exe().unwrap_or_default();
    let heisst_target = |p: &&Path| p.file_name().is_some_and(|n| n.eq_ignore_ascii_case("target"));
    let projekt = exe.ancestors().skip(2).find(heisst_target).and_then(Path::parent);
    projekt.or(exe.parent()).map(Path::to_path_buf).unwrap_or_default()
}

/// Datei im Datenordner
pub fn daten_pfad(name: &str) -> PathBuf {
    daten_ordner().join(name)
}

/// Protokolldatei im Ordner logs
pub fn log_pfad(name: &str) -> PathBuf {
    daten_ordner().join("logs").join(name)
}

/// Dateien, die es gibt, die sich aber nicht lesen lassen: Pfad -> Fehler (das Fenster zeigt sie an)
static UNLESBAR: Mutex<BTreeMap<PathBuf, String>> = Mutex::new(BTreeMap::new());

/// Meldungen zu unlesbaren Dateien
pub fn unlesbare() -> Vec<String> {
    threads::sperren(&UNLESBAR).iter().map(|(p, e)| format!("{} ist nicht lesbar: {e}", p.display())).collect()
}

/// `None`, wenn die Datei fehlt oder unlesbar ist; Letzteres wird gemerkt und gemeldet
pub fn json_laden<T: DeserializeOwned>(pfad: &Path) -> Option<T> {
    let ergebnis = std::fs::read_to_string(pfad).ok().map(|t| serde_json::from_str(&t));
    let mut unlesbar = threads::sperren(&UNLESBAR);
    match ergebnis {
        Some(Err(e)) => {
            unlesbar.insert(pfad.to_path_buf(), e.to_string());
            None
        }
        sonst => {
            unlesbar.remove(pfad);
            sonst.and_then(Result::ok)
        }
    }
}

pub fn json_speichern<T: Serialize>(pfad: &Path, wert: &T) -> Result<(), String> {
    text_speichern(pfad, &serde_json::to_string_pretty(wert).map_err(|e| e.to_string())?)
}

/// Schreibt erst in eine Nebendatei und benennt sie um: ein Absturz hinterlaesst nie eine halbe Datei.
/// Eine unlesbare Vorgaengerdatei bleibt als `.defekt` liegen.
pub fn text_speichern(pfad: &Path, text: &str) -> Result<(), String> {
    /// nur ein Schreibvorgang zur selben Zeit
    static SCHREIBEN: Mutex<()> = Mutex::new(());
    let _sperre = threads::sperren(&SCHREIBEN);
    if let Some(o) = pfad.parent() {
        std::fs::create_dir_all(o).map_err(|e| e.to_string())?;
    }
    let mit_endung = |endung: String| {
        let mut p = pfad.as_os_str().to_owned();
        p.push(endung);
        PathBuf::from(p)
    };
    if threads::sperren(&UNLESBAR).remove(pfad).is_some() {
        let _ = std::fs::copy(pfad, mit_endung(".defekt".into()));
    }
    let neben = mit_endung(format!(".{}.neu", std::process::id()));
    let schreiben = || -> std::io::Result<()> {
        let mut f = std::fs::File::create(&neben)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        std::fs::rename(&neben, pfad)
    };
    schreiben().map_err(|e| {
        let _ = std::fs::remove_file(&neben);
        e.to_string()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_schreiben_lesen_und_defekte_aufheben() {
        let ordner = std::env::temp_dir().join(format!("llama_control_test_{}", std::process::id()));
        let pfad = ordner.join("werte.json");
        assert_eq!(json_laden::<Vec<u32>>(&pfad), None);
        json_speichern(&pfad, &vec![1u32, 2]).unwrap();
        assert_eq!(json_laden::<Vec<u32>>(&pfad), Some(vec![1, 2]));

        std::fs::write(&pfad, "\0\0\0").unwrap();
        assert_eq!(json_laden::<Vec<u32>>(&pfad), None);
        assert!(unlesbare().iter().any(|m| m.contains("werte.json")));
        json_speichern(&pfad, &vec![3u32]).unwrap();
        assert_eq!(json_laden::<Vec<u32>>(&pfad), Some(vec![3]));
        assert!(ordner.join("werte.json.defekt").exists());
        assert_eq!(std::fs::read_dir(&ordner).unwrap().count(), 2, "Nebendatei blieb liegen");
        std::fs::remove_dir_all(&ordner).unwrap();
    }
}
