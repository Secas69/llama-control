//! ComfyUI portable: installierte und neueste Version, Installation, Uebernahme einer vorhandenen, Update.

use super::{BildEinstellungen, ORDNER, einstellungen_laden, einstellungen_speichern, erreichbar, log_pfad, prozess as laufendes, stoppen};
use crate::kern::{Art, Geteilt};
use crate::pakete::{self, Paket};
use crate::vorgang::{Ergebnis, Vorgang};
use crate::{prozess, system};
use std::path::{Path, PathBuf};

const PROJEKT: &str = "Comfy-Org/ComfyUI";
/// Archiv, entpackte Dateien und etwas Luft; ohne Bildmodelle
const PLATZ_GB: u64 = 14;

/// Neueste Fassung auf GitHub
#[derive(Debug, Clone)]
pub struct Fassung {
    pub version: String,
    pub datum: String,
    pub seite: String,
    /// portable Fassung fuer NVIDIA; None, wenn es fuer diesen PC keine gibt
    pub paket: Option<Paket>,
}

impl BildEinstellungen {
    /// Liegt im eingestellten Ordner ein ComfyUI portable?
    pub fn eingerichtet(&self) -> bool {
        !self.comfy_ordner.is_empty() && ist_portable(Path::new(&self.comfy_ordner))
    }

    /// Version aus comfyui_version.py
    pub fn version(&self) -> Option<String> {
        let pfad = Path::new(&self.comfy_ordner).join("ComfyUI").join("comfyui_version.py");
        version_lesen(&std::fs::read_to_string(pfad).ok()?)
    }
}

pub fn eingerichtet() -> bool {
    einstellungen_laden().eingerichtet()
}

pub fn version_installiert() -> Option<String> {
    einstellungen_laden().version()
}

/// Das Python, das ComfyUI portable mitbringt
pub(super) fn python(ordner: &Path) -> PathBuf {
    ordner.join("python_embeded").join("python.exe")
}

fn ist_portable(ordner: &Path) -> bool {
    python(ordner).is_file() && ordner.join("ComfyUI").join("main.py").is_file()
}

fn version_lesen(text: &str) -> Option<String> {
    let zeile = text.lines().find(|z| z.trim_start().starts_with("__version__"))?;
    Some(zeile.split('"').nth(1)?.to_string())
}

pub fn neueste_fassung() -> Result<Fassung, String> {
    let r = pakete::neuestes_release(PROJEKT)?;
    // CUDA 12 ist fuer aeltere Treiber; ohne NVIDIA-Karte waehlt man besser selbst
    let name = system::cuda_version()
        .map(|v| if v >= 13 { "ComfyUI_windows_portable_nvidia.7z" } else { "ComfyUI_windows_portable_nvidia_cu126.7z" });
    let paket = name.and_then(|n| r.paket(n)).cloned();
    Ok(Fassung { version: r.tag.trim_start_matches('v').to_string(), datum: r.datum, seite: r.seite, paket })
}

/// Vorhandenes ComfyUI benutzen; auch der Ordner darueber oder darunter wird erkannt
pub fn uebernehmen(pfad: &Path) -> Ergebnis {
    let kandidaten = [Some(pfad.to_path_buf()), Some(pfad.join(ORDNER)), pfad.parent().map(Path::to_path_buf)];
    let ordner = kandidaten
        .into_iter()
        .flatten()
        .find(|p| ist_portable(p))
        .ok_or_else(|| format!("In {} liegt kein ComfyUI portable (gesucht: python_embeded und ComfyUI\\main.py).", pfad.display()))?;
    let mut b = einstellungen_laden();
    b.comfy_ordner = ordner.to_string_lossy().into_owned();
    einstellungen_speichern(&b)?;
    Ok(format!("ComfyUI {} in {} wird benutzt.", b.version().unwrap_or_default(), ordner.display()))
}

/// Portable Fassung laden und unter `ziel` entpacken
pub fn installieren(ziel: &Path, v: &Vorgang) -> Ergebnis {
    if ist_portable(&ziel.join(ORDNER)) {
        return uebernehmen(ziel);
    }
    let f = neueste_fassung()?;
    let paket =
        f.paket.ok_or("Automatisch geht das nur mit einer NVIDIA-Karte. Für andere Karten gibt es Pakete auf der Release-Seite.")?;
    if let Some(frei) = system::platz_gb(ziel).filter(|g| *g < PLATZ_GB) {
        return Err(format!("Auf dem Laufwerk sind nur {frei} GB frei, nötig sind etwa {PLATZ_GB} GB."));
    }
    v.schritt(format!("ComfyUI {} wird geladen …", f.version));
    let archiv = pakete::holen(&paket, v)?;
    v.schritt(format!("ComfyUI {} wird entpackt …", f.version));
    pakete::siebenz_entpacken(&archiv, ziel, v).map_err(|e| format!("Entpacken fehlgeschlagen: {e}"))?;
    let _ = std::fs::remove_file(archiv);
    uebernehmen(ziel)?;
    Ok(format!("ComfyUI {} ist installiert. Es fehlen noch die Bildmodelle, Vorlagen dafür gibt es in ComfyUI selbst.", f.version))
}

/// Aktualisieren mit dem Updater, den ComfyUI mitbringt (stabile Fassung, legt einen Sicherungszweig an)
pub fn aktualisieren(v: &Vorgang, z: &Geteilt) -> Ergebnis {
    let b = einstellungen_laden();
    if laufendes().is_none() && erreichbar(&b.comfy_url) {
        return Err("ComfyUI läuft außerhalb von Llama Control. Bitte dort beenden und noch einmal versuchen.".into());
    }
    stoppen();
    let ordner = Path::new(&b.comfy_ordner);
    let update = ordner.join("update");
    let vorher = b.version().unwrap_or_default();
    v.schritt("ComfyUI wird aktualisiert, das kann einige Minuten dauern …");
    let updater = |optionen: &[&str]| {
        let mut c = system::befehl(python(ordner));
        c.args(["update.py", "..\\ComfyUI\\"]).args(optionen).current_dir(&update).env("PYTHONIOENCODING", "utf-8");
        let r = prozess::ausfuehren(&mut c, &log_pfad(), "ComfyUI-Update");
        r.map_err(|e| format!("Das Update ist gescheitert, siehe Reiter „Protokoll“: {e}"))
    };
    updater(&["--stable"])?;
    // der Updater hat sich selbst erneuert: wie seine .bat noch einmal mit der neuen Fassung
    let neu = update.join("update_new.py");
    if neu.exists() {
        std::fs::rename(&neu, update.join("update.py")).map_err(|e| e.to_string())?;
        updater(&["--skip_self_update", "--stable"])?;
    }
    let jetzt = b.version().unwrap_or_default();
    // der Updater verschweigt Fehler bei den Python-Paketen; erledigt ist es nur, wenn beide Listen gleich sind
    let lesen = |p: PathBuf| std::fs::read(p).ok();
    if lesen(update.join("current_requirements.txt")) != lesen(ordner.join("ComfyUI").join("requirements.txt")) {
        return Err(format!("ComfyUI steht auf {jetzt}, aber die Python-Pakete wurden nicht vollständig aktualisiert, siehe „Protokoll“."));
    }
    z.log(format!("ComfyUI von {vorher} auf {jetzt} aktualisiert"), Art::Ok);
    if vorher == jetzt {
        return Ok(format!("ComfyUI {jetzt} ist aktuell."));
    }
    Ok(format!("ComfyUI {jetzt} ist installiert (vorher {vorher})."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_und_ordner() {
        assert_eq!(version_lesen("# generated\n__version__ = \"0.43.2\"\n").as_deref(), Some("0.43.2"));
        assert_eq!(version_lesen("x = 1"), None);
        let o = std::env::temp_dir().join(format!("llama_control_comfy_{}", std::process::id()));
        assert!(!ist_portable(&o));
        for (ordner, datei) in [("python_embeded", "python.exe"), ("ComfyUI", "main.py")] {
            std::fs::create_dir_all(o.join(ordner)).unwrap();
            std::fs::write(o.join(ordner).join(datei), "").unwrap();
        }
        assert!(ist_portable(&o));
        std::fs::remove_dir_all(&o).unwrap();
    }
}
