//! Wo llama.cpp, die Modelle und LiteLLM liegen. Ohne eigene Angabe unterhalb von Llama Control selbst.

use super::{Einstellungen, daten_pfad, einstellungen_aendern, einstellungen_laden};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, PoisonError, RwLock};

#[derive(Debug, Clone)]
struct Ordner {
    llama: PathBuf,
    modelle: PathBuf,
    litellm: PathBuf,
}

impl Ordner {
    fn aus(e: &Einstellungen) -> Ordner {
        let modelle = if e.modell_ordner.is_empty() { daten_pfad("modelle") } else { PathBuf::from(&e.modell_ordner) };
        Ordner { llama: ordner_finden(&e.llama_ordner, "llama.cpp"), modelle, litellm: ordner_finden(&e.litellm_ordner, "litellm") }
    }
}

/// Eigener Ordner eines Programms oder der uebliche neben der exe. Gibt es den eigenen nicht mehr, den
/// ueblichen aber schon, wurde alles zusammen verschoben.
pub fn ordner_finden(eigener: &str, ueblich: &str) -> PathBuf {
    vorhandener(Path::new(eigener), daten_pfad(ueblich))
}

fn vorhandener(eigener: &Path, ueblich: PathBuf) -> PathBuf {
    let verschoben = !eigener.exists() && ueblich.exists();
    if eigener.as_os_str().is_empty() || verschoben { ueblich } else { eigener.to_path_buf() }
}

/// im Fenster aenderbar, deshalb nicht fest
static ORDNER: LazyLock<RwLock<Ordner>> = LazyLock::new(|| RwLock::new(Ordner::aus(&einstellungen_laden())));

fn ordner() -> Ordner {
    ORDNER.read().unwrap_or_else(PoisonError::into_inner).clone()
}

/// Ordner mit llama-server.exe
pub fn llama_ordner() -> PathBuf {
    ordner().llama
}

/// Wurzel der GGUF-Sammlung
pub fn modell_ordner() -> PathBuf {
    ordner().modelle
}

/// venv, Konfiguration und Schluessel von LiteLLM
pub fn litellm_ordner() -> PathBuf {
    ordner().litellm
}

/// Hier darf der Chat lesen und schreiben, wenn er auf einen Ordner beschraenkt ist
pub fn arbeitsordner(e: &Einstellungen) -> PathBuf {
    if e.arbeitsordner.is_empty() { daten_pfad("arbeitsordner") } else { PathBuf::from(&e.arbeitsordner) }
}

/// Ordner in den Einstellungen aendern; gilt sofort
pub fn ordner_setzen(aendern: impl FnOnce(&mut Einstellungen)) -> Einstellungen {
    let e = einstellungen_aendern(aendern);
    *ORDNER.write().unwrap_or_else(PoisonError::into_inner) = Ordner::aus(&e);
    e
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verschobene_ordner_werden_gefunden() {
        let da = std::env::temp_dir();
        let weg = da.join("gibt_es_nicht_llama_control");
        let finden = |eigener: &Path, ueblich: &Path| vorhandener(eigener, ueblich.to_path_buf());
        assert_eq!(finden(Path::new(""), &weg), weg);
        assert_eq!(finden(&weg, &da), da);
        assert_eq!(finden(&da, &weg), da);
        // beide fehlen: bei der Wahl bleiben, sie ist das Ziel der Installation
        assert_eq!(finden(&weg, &weg.join("x")), weg);
    }
}
