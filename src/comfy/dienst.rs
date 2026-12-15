//! ComfyUI starten und beenden, nach seinem Befinden fragen und seinen Grafikspeicher zurueckholen.

use super::installation::python;
use super::{BildEinstellungen, einstellungen_laden};
use crate::kern::{Art, Geteilt};
use crate::prozess::{Anlauf, Dienstprozess};
use crate::{felder, konfig, netz, system};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// von Llama Control gestartetes ComfyUI
static PROZESS: Dienstprozess = Dienstprozess::neu();

pub fn log_pfad() -> PathBuf {
    konfig::log_pfad("comfyui.log")
}

/// PID des selbst gestarteten ComfyUI, falls es noch laeuft
pub fn pid() -> Option<u32> {
    PROZESS.pid()
}

/// nur das selbst gestartete ComfyUI
pub fn beenden() {
    PROZESS.beenden();
}

/// Antwortet ComfyUI unter dieser Adresse (egal, wer es gestartet hat)?
pub fn erreichbar(url: &str) -> bool {
    netz::agent_lokal(Duration::from_secs(3)).get(&format!("{url}/system_stats")).call().is_ok_and(|r| r.status().is_success())
}

/// Rechnet ComfyUI gerade oder steht etwas in seiner Warteschlange?
pub fn beschaeftigt() -> bool {
    let url = format!("{}/queue", einstellungen_laden().comfy_url);
    let schlange = netz::json(netz::agent_lokal(Duration::from_secs(3)).get(&url).call()).unwrap_or_default();
    ["queue_running", "queue_pending"].iter().any(|k| !felder::liste(&schlange, k).is_empty())
}

/// Nummer des zuletzt fertigen Auftrags; Err, wenn ComfyUI laeuft, aber gerade keine Auskunft gibt
pub fn letzter_auftrag() -> Result<Option<String>, ()> {
    let url = einstellungen_laden().comfy_url;
    match netz::json(netz::agent_lokal(Duration::from_secs(3)).get(&format!("{url}/history?max_items=1")).call()) {
        Ok(verlauf) => Ok(verlauf.as_object().and_then(|v| v.keys().next().cloned())),
        Err(_) if erreichbar(&url) => Err(()),
        Err(_) => Ok(None),
    }
}

/// ComfyUI soll seinen Grafikspeicher abgeben (Modelle entladen); laeuft es nicht, passiert nichts.
pub fn freigeben() {
    let url = einstellungen_laden().comfy_url;
    if erreichbar(&url) {
        let _ = netz::agent_lokal(Duration::from_secs(30))
            .post(&format!("{url}/free"))
            .header("Content-Type", "application/json")
            .send(r#"{"unload_models": true, "free_memory": true}"#);
        std::thread::sleep(Duration::from_secs(2));
    }
}

/// Startet ComfyUI, falls es nicht schon laeuft, und wartet, bis es antwortet
pub fn sicherstellen(b: &BildEinstellungen, z: &Geteilt) -> Result<(), String> {
    if erreichbar(&b.comfy_url) {
        return Ok(());
    }
    if b.comfy_ordner.is_empty() {
        return Err(format!("ComfyUI antwortet nicht unter {}.", b.comfy_url));
    }
    let ordner = Path::new(&b.comfy_ordner);
    let python = python(ordner);
    if !python.exists() {
        return Err(format!("{} fehlt.", python.display()));
    }
    if !b.modell_ordner.is_empty() && !b.modelle_pfad().is_dir() {
        return Err(format!("Der Modellordner {} fehlt (Reiter ComfyUI, „Startoptionen“).", b.modell_ordner));
    }
    let mut befehl = system::befehl(&python);
    befehl.args(b.startargumente()).current_dir(ordner);
    let pid = PROZESS.starten(&mut befehl, &log_pfad(), "ComfyUI-Start").map_err(|e| format!("ComfyUI startet nicht: {e}"))?;
    z.log(format!("ComfyUI gestartet (PID {pid})"), Art::Info);
    match PROZESS.abwarten(pid, Duration::from_secs(240), || erreichbar(&b.comfy_url)) {
        Anlauf::Bereit => Ok(()),
        Anlauf::Beendet(ende) => Err(format!("ComfyUI hat sich beendet ({ende}), siehe {}", log_pfad().display())),
        Anlauf::Ueberholt => Err("ComfyUI wurde beim Starten angehalten.".into()),
        Anlauf::Zeitablauf => Err("ComfyUI wurde in 4 Minuten nicht bereit.".into()),
    }
}
