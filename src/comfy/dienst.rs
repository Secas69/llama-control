//! ComfyUI starten und beenden, nach seinem Befinden fragen und seinen Grafikspeicher zurueckholen.

use super::installation::python;
use super::{BildEinstellungen, BildModell, einstellungen_laden};
use crate::kern::{Art, Geteilt};
use crate::prozess::{Anlauf, Dienstprozess};
use crate::{felder, konfig, netz, system};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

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

/// PID des ComfyUI aus dem eingestellten Ordner, auch wenn es sich selbst neu gestartet hat: Nach dem Installieren von
/// Erweiterungen laeuft es als neuer Prozess weiter. Dauert einen Moment, nicht aus der Oberflaeche aufrufen.
pub fn prozess() -> Option<u32> {
    let b = einstellungen_laden();
    pid().or_else(|| am_port(b.port(), &python(Path::new(&b.comfy_ordner))))
}

/// Wer auf dem Port lauscht, wenn es dieses Programm ist
fn am_port(port: u16, programm: &Path) -> Option<u32> {
    let klein = |p: &Path| p.to_string_lossy().replace('/', "\\").to_lowercase();
    system::port_pid(port).filter(|pid| system::programm_pfad(*pid).is_some_and(|p| klein(&p) == klein(programm)))
}

/// Beendet das ComfyUI aus dem eingestellten Ordner, egal wie es gestartet wurde
pub fn stoppen() {
    let pid = prozess();
    PROZESS.beenden();
    if let Some(pid) = pid {
        system::beenden(pid, true);
        // Windows raeumt noch auf; ein Update direkt danach faende sonst gesperrte Dateien
        let beginn = Instant::now();
        while system::programm_pfad(pid).is_some() && beginn.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(200));
        }
    }
}

/// Antwortet ComfyUI unter dieser Adresse (egal, wer es gestartet hat)?
pub fn erreichbar(url: &str) -> bool {
    netz::agent_lokal(Duration::from_secs(3)).get(&format!("{url}/system_stats")).call().is_ok_and(|r| r.status().is_success())
}

/// Was ComfyUI ueber seine Auftraege sagt
#[derive(Debug, Default, PartialEq)]
pub struct Auftraege {
    /// rechnet gerade oder hat etwas in der Warteschlange
    pub rechnet: bool,
    /// Nummer des zuletzt fertigen Auftrags
    pub letzter: Option<String>,
    /// Modell des laufenden, sonst des letzten Auftrags. Was geladen ist, sagt ComfyUI nicht selbst.
    pub modell: Option<String>,
}

/// None, wenn ComfyUI laeuft, aber gerade keine Auskunft gibt; laeuft es nicht, gibt es keine Auftraege
pub fn auftraege() -> Option<Auftraege> {
    let b = einstellungen_laden();
    let fragen = |pfad: &str| netz::json(netz::agent_lokal(Duration::from_secs(3)).get(&format!("{}{pfad}", b.comfy_url)).call());
    match (fragen("/queue"), fragen("/history?max_items=1")) {
        (Ok(schlange), Ok(verlauf)) => Some(auftraege_lesen(&schlange, &verlauf, &b.bildmodelle)),
        _ if erreichbar(&b.comfy_url) => None,
        _ => Some(Auftraege::default()),
    }
}

fn auftraege_lesen(schlange: &Value, verlauf: &Value, modelle: &[BildModell]) -> Auftraege {
    let laufend = felder::liste(schlange, "queue_running").first();
    let letzter = verlauf.as_object().and_then(|v| v.iter().next());
    // ein Auftrag ist [Nummer, ID, Workflow, ...]
    let workflow = laufend.or_else(|| letzter?.1.get("prompt")).and_then(|auftrag| auftrag.get(2));
    Auftraege {
        rechnet: laufend.is_some() || !felder::liste(schlange, "queue_pending").is_empty(),
        letzter: letzter.map(|(nummer, _)| nummer.clone()),
        modell: workflow.and_then(|w| modell_im_workflow(w, modelle)),
    }
}

/// Name des Modells, das ein Workflow laedt: wie in „Bildmodelle“, sonst nach der Datei
fn modell_im_workflow(workflow: &Value, modelle: &[BildModell]) -> Option<String> {
    let werte = |feld: &str| -> Vec<&str> {
        let nodes = workflow.as_object().into_iter().flat_map(|w| w.values());
        nodes.filter_map(|n| n.get("inputs")?.get(feld)?.as_str()).collect()
    };
    let datei = *werte("unet_name").first().or(werte("ckpt_name").first())?;
    let loras = werte("lora_name");
    let mut gleiche: Vec<&BildModell> = modelle.iter().filter(|m| m.unet == datei).collect();
    // dieselbe Datei kann mit und ohne LoRA in der Liste stehen
    gleiche.sort_by_key(|m| if m.lora.is_empty() { !loras.is_empty() } else { !loras.contains(&m.lora.as_str()) });
    let dateiname = || Path::new(datei).file_stem().map(|n| n.to_string_lossy().into_owned());
    gleiche.first().map(|m| m.name.clone()).or_else(dateiname)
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn eigenes_comfyui_am_port() {
        let lauscher = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = lauscher.local_addr().unwrap().port();
        let ich = std::env::current_exe().unwrap();
        assert_eq!(am_port(port, &ich), Some(std::process::id()));
        assert_eq!(am_port(port, Path::new(r"C:\anderswo\python.exe")), None, "ein fremdes Programm bleibt in Ruhe");
        drop(lauscher);
        assert_eq!(am_port(port, &ich), None);
    }

    #[test]
    fn modell_aus_den_auftraegen() {
        let m = |name: &str, unet: &str, lora: &str| BildModell {
            name: name.into(),
            unet: unet.into(),
            lora: lora.into(),
            ..Default::default()
        };
        let liste = [m("Mit LoRA", "a.safetensors", "x.safetensors"), m("Ohne", "a.safetensors", "")];
        let lader = |feld: &str, datei: &str| json!({"class_type": "Lader", "inputs": {feld: datei}});
        let leer = json!({"queue_running": [], "queue_pending": []});
        let lesen = |schlange: &Value, workflow: Value| auftraege_lesen(schlange, &json!({"n1": {"prompt": [0, "n1", workflow]}}), &liste);

        let a = lesen(&leer, json!({"1": lader("unet_name", "a.safetensors")}));
        assert_eq!(a, Auftraege { rechnet: false, letzter: Some("n1".into()), modell: Some("Ohne".into()) });
        let a = lesen(&leer, json!({"1": lader("unet_name", "a.safetensors"), "2": lader("lora_name", "x.safetensors")}));
        assert_eq!(a.modell.as_deref(), Some("Mit LoRA"));
        let a = lesen(&leer, json!({"1": lader("ckpt_name", "sdxl\\fremd.safetensors")}));
        assert_eq!(a.modell.as_deref(), Some("fremd"));
        assert_eq!(lesen(&leer, json!({"1": lader("image", "a.png")})).modell, None);

        let schlange = json!({"queue_running": [[1, "n2", {"1": lader("ckpt_name", "neu.safetensors")}]], "queue_pending": []});
        let a = lesen(&schlange, json!({"1": lader("unet_name", "a.safetensors")}));
        assert_eq!((a.rechnet, a.modell.as_deref()), (true, Some("neu")), "der laufende Auftrag zaehlt vor dem letzten");
        assert_eq!(auftraege_lesen(&leer, &json!({}), &liste), Auftraege::default());
    }
}
