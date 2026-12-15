//! ComfyUI: Bildmodelle (bilder.json), Start und Ende des Dienstes, Bilder rechnen.

use crate::argumente;
use crate::kern::{Art, Geteilt};
use crate::laden::{self, Paket};
use crate::prozess::{self, Dienstprozess};
use crate::vorgang::Vorgang;
use crate::{konfig, netz, system};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

/// von Llama Control gestartetes ComfyUI
static PROZESS: Dienstprozess = Dienstprozess::neu();

// ---------------------------------------------------------------- Einstellungen

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct BildEinstellungen {
    pub comfy_url: String,
    /// ComfyUI portable; leer = nicht selbst starten
    pub comfy_ordner: String,
    pub comfy_argumente: Vec<String>,
    /// Ordner mit allen Bildmodellen; leer = ComfyUI\models
    pub modell_ordner: String,
    pub bildmodelle: Vec<BildModell>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct BildModell {
    pub id: String,
    /// Name in LiteLLM/OpenCode; leer = bild/<id>
    pub litellm_name: String,
    pub name: String,
    pub unet: String,
    pub clip: String,
    pub clip_typ: String,
    pub vae: String,
    pub schritte: u32,
    pub cfg: f32,
    pub sampler: String,
    pub scheduler: String,
    /// LoRA-Datei in ComfyUI/models/loras; leer = ohne
    pub lora: String,
    pub lora_staerke: f32,
    /// vor jeden Prompt gesetzt, wenn er fehlt (z. B. Ausloesewort des LoRA)
    pub vorspann: String,
    pub breite: u32,
    pub hoehe: u32,
}

impl Default for BildEinstellungen {
    fn default() -> Self {
        let flux = BildModell {
            id: "flux3-klein".into(),
            litellm_name: String::new(),
            name: "FLUX 3 Klein (int8, ComfyUI)".into(),
            unet: "flux3-image-klein-int8-convrot.safetensors".into(),
            clip: "qwen3vl_4b_int8_convrot.safetensors".into(),
            clip_typ: "flux3".into(),
            vae: "flux2-vae.safetensors".into(),
            schritte: 16,
            cfg: 1.0,
            sampler: "euler".into(),
            scheduler: "simple".into(),
            lora: String::new(),
            lora_staerke: 0.75,
            vorspann: String::new(),
            breite: 1024,
            hoehe: 1024,
        };
        BildEinstellungen {
            comfy_url: "http://127.0.0.1:8188".into(),
            comfy_ordner: String::new(),
            comfy_argumente: argumente_vorgabe(),
            modell_ordner: String::new(),
            bildmodelle: vec![flux],
        }
    }
}

pub fn argumente_vorgabe() -> Vec<String> {
    argumente::teilen(r"-s ComfyUI\main.py --windows-standalone-build --disable-pinned-memory --disable-auto-launch")
}

impl BildEinstellungen {
    /// Ordner, in dem ComfyUI seine Modelle sucht
    pub fn modelle_pfad(&self) -> PathBuf {
        match (self.modell_ordner.as_str(), argumente::wert(&self.comfy_argumente, MODELLE)) {
            ("", None) => Path::new(&self.comfy_ordner).join("ComfyUI").join("models"),
            ("", Some(o)) | (o, _) => PathBuf::from(o),
        }
    }

    /// Argumente fuer den Start: die eingestellten, dazu Modellordner und Port aus der Adresse
    pub fn startargumente(&self) -> Vec<String> {
        let mut a = self.comfy_argumente.clone();
        if !self.modell_ordner.is_empty() {
            argumente::wert_setzen(&mut a, MODELLE, Some(&self.modell_ordner));
        }
        let port = self.comfy_url.trim_end_matches('/').rsplit(':').next().filter(|p| p.parse::<u16>().is_ok());
        if let Some(p) = port.filter(|p| *p != "8188" && !argumente::hat(&a, "--port")) {
            argumente::wert_setzen(&mut a, "--port", Some(p));
        }
        a
    }
}

const MODELLE: &str = "--models-directory";

fn bilder_pfad() -> PathBuf {
    konfig::daten_pfad("bilder.json")
}

/// bilder.json; beim ersten Mal mit den Vorgaben angelegt
pub fn bilder_laden() -> BildEinstellungen {
    let pfad = bilder_pfad();
    if !pfad.exists() {
        let _ = bilder_speichern(&BildEinstellungen::default());
    }
    let mut b: BildEinstellungen = konfig::json_laden(&pfad).unwrap_or_default();
    // mit Llama Control zusammen verschoben
    let ueblich = konfig::daten_pfad("ComfyUI_windows_portable");
    if !b.comfy_ordner.is_empty() && !Path::new(&b.comfy_ordner).exists() && ist_portable(&ueblich) {
        b.comfy_ordner = ueblich.to_string_lossy().into_owned();
    }
    b
}

pub fn bilder_speichern(b: &BildEinstellungen) -> Result<(), String> {
    konfig::json_speichern(&bilder_pfad(), b)
}

/// Bildmodelle, die andere Programme sehen: nur, wenn ComfyUI eingerichtet ist
pub fn angebotene_modelle() -> Vec<BildModell> {
    let b = bilder_laden();
    if b.comfy_ordner.is_empty() { Vec::new() } else { b.bildmodelle }
}

// ---------------------------------------------------------------- Installation und Version

const REPO: &str = "Comfy-Org/ComfyUI";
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

fn python(ordner: &Path) -> PathBuf {
    ordner.join("python_embeded").join("python.exe")
}

/// Ist das ein Ordner von ComfyUI portable?
fn ist_portable(ordner: &Path) -> bool {
    python(ordner).is_file() && ordner.join("ComfyUI").join("main.py").is_file()
}

pub fn eingerichtet() -> bool {
    let o = bilder_laden().comfy_ordner;
    !o.is_empty() && ist_portable(Path::new(&o))
}

/// Version aus comfyui_version.py
pub fn version_installiert() -> Option<String> {
    let pfad = Path::new(&bilder_laden().comfy_ordner).join("ComfyUI").join("comfyui_version.py");
    version_lesen(&std::fs::read_to_string(pfad).ok()?)
}

fn version_lesen(text: &str) -> Option<String> {
    let zeile = text.lines().find(|z| z.trim_start().starts_with("__version__"))?;
    Some(zeile.split('"').nth(1)?.to_string())
}

pub fn neueste_fassung() -> Result<Fassung, String> {
    let r = laden::github(REPO, "releases/latest")?;
    let text = |k: &str| r.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
    // CUDA 12 ist fuer aeltere Treiber; ohne NVIDIA-Karte waehlt man besser selbst
    let name = system::cuda_version()
        .map(|v| if v >= 13 { "ComfyUI_windows_portable_nvidia.7z" } else { "ComfyUI_windows_portable_nvidia_cu126.7z" });
    Ok(Fassung {
        version: text("tag_name").trim_start_matches('v').to_string(),
        datum: text("published_at").chars().take(10).collect(),
        seite: text("html_url"),
        paket: laden::pakete(&r).into_iter().find(|p| Some(p.name.as_str()) == name),
    })
}

/// Vorhandenes ComfyUI benutzen; auch der Ordner darueber oder darunter wird erkannt
pub fn uebernehmen(pfad: &Path) -> Result<String, String> {
    let kandidaten = [pfad.to_path_buf(), pfad.join("ComfyUI_windows_portable"), pfad.parent().map(Path::to_path_buf).unwrap_or_default()];
    let ordner = kandidaten
        .into_iter()
        .find(|p| ist_portable(p))
        .ok_or_else(|| format!("In {} liegt kein ComfyUI portable (gesucht: python_embeded und ComfyUI\\main.py).", pfad.display()))?;
    let mut b = bilder_laden();
    b.comfy_ordner = ordner.to_string_lossy().into_owned();
    bilder_speichern(&b)?;
    Ok(format!("ComfyUI {} in {} wird benutzt.", version_installiert().unwrap_or_default(), ordner.display()))
}

/// Portable Fassung laden und nach `ziel`\ComfyUI_windows_portable entpacken
pub fn installieren(ziel: &Path, v: &Vorgang) -> Result<String, String> {
    if ist_portable(&ziel.join("ComfyUI_windows_portable")) {
        return uebernehmen(ziel);
    }
    let f = neueste_fassung()?;
    let paket =
        f.paket.ok_or("Automatisch geht das nur mit einer NVIDIA-Karte. Für andere Karten gibt es Pakete auf der Release-Seite.")?;
    if let Some(frei) = system::platz_gb(ziel).filter(|g| *g < PLATZ_GB) {
        return Err(format!("Auf dem Laufwerk sind nur {frei} GB frei, nötig sind etwa {PLATZ_GB} GB."));
    }
    v.schritt(format!("ComfyUI {} wird geladen …", f.version));
    let archiv = laden::holen(&paket, &konfig::daten_ordner().join("updates"), &|g, t| v.fortschritt(g, t))?;
    v.schritt(format!("ComfyUI {} wird entpackt …", f.version));
    laden::siebenz_entpacken(&archiv, ziel, &|g, t| v.fortschritt(g, t)).map_err(|e| format!("Entpacken fehlgeschlagen: {e}"))?;
    let _ = std::fs::remove_file(archiv);
    uebernehmen(ziel)?;
    Ok(format!("ComfyUI {} ist installiert. Es fehlen noch die Bildmodelle, siehe Reiter „Bildmodelle“.", f.version))
}

/// Aktualisieren mit dem Updater, den ComfyUI mitbringt (stabile Fassung, legt einen Sicherungszweig an)
pub fn aktualisieren(v: &Vorgang, z: &Geteilt) -> Result<String, String> {
    let b = bilder_laden();
    if pid().is_none() && erreichbar(&b.comfy_url) {
        return Err("ComfyUI läuft außerhalb von Llama Control. Bitte dort beenden und noch einmal versuchen.".into());
    }
    beenden();
    let ordner = Path::new(&b.comfy_ordner);
    let update = ordner.join("update");
    let vorher = version_installiert().unwrap_or_default();
    v.schritt("ComfyUI wird aktualisiert, das kann einige Minuten dauern …");
    let lauf = |argumente: &[&str]| -> Result<(), String> {
        let aus = system::befehl(python(ordner))
            .args(["update.py", "..\\ComfyUI\\"])
            .args(argumente)
            .current_dir(&update)
            .env("PYTHONIOENCODING", "utf-8")
            .output()
            .map_err(|e| format!("Der Updater startet nicht: {e}"))?;
        if let Ok(mut log) = prozess::log_oeffnen(&log_pfad()) {
            use std::io::Write;
            let _ = writeln!(log, "\n===== {} ComfyUI-Update =====", system::uhrzeit());
            let _ = log.write_all(&aus.stdout);
            let _ = log.write_all(&aus.stderr);
        }
        if aus.status.success() { Ok(()) } else { Err("Das Update ist gescheitert, siehe Reiter „Protokoll“.".into()) }
    };
    lauf(&["--stable"])?;
    // der Updater hat sich selbst erneuert: wie seine .bat noch einmal mit der neuen Fassung
    let neu = update.join("update_new.py");
    if neu.exists() {
        std::fs::rename(&neu, update.join("update.py")).map_err(|e| e.to_string())?;
        lauf(&["--skip_self_update", "--stable"])?;
    }
    let jetzt = version_installiert().unwrap_or_default();
    // der Updater verschweigt Fehler bei den Python-Paketen; erledigt ist es nur, wenn beide Listen gleich sind
    let lesen = |p: PathBuf| std::fs::read(p).ok();
    if lesen(update.join("current_requirements.txt")) != lesen(ordner.join("ComfyUI").join("requirements.txt")) {
        return Err(format!("ComfyUI steht auf {jetzt}, aber die Python-Pakete wurden nicht vollständig aktualisiert, siehe „Protokoll“."));
    }
    z.lock().unwrap().log(format!("ComfyUI von {vorher} auf {jetzt} aktualisiert"), Art::Ok);
    Ok(if vorher == jetzt {
        format!("ComfyUI {jetzt} ist aktuell.")
    } else {
        format!("ComfyUI {jetzt} ist installiert (vorher {vorher}).")
    })
}

// ---------------------------------------------------------------- Dienst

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
    let url = format!("{}/queue", bilder_laden().comfy_url);
    let Ok(r) = netz::agent_lokal(Duration::from_secs(3)).get(&url).call() else { return false };
    let v: Value = serde_json::from_str(&r.into_body().read_to_string().unwrap_or_default()).unwrap_or(Value::Null);
    ["queue_running", "queue_pending"].iter().any(|k| v.get(k).and_then(|l| l.as_array()).is_some_and(|l| !l.is_empty()))
}

/// ComfyUI soll seinen Grafikspeicher abgeben (Modelle entladen); laeuft es nicht, passiert nichts.
pub fn freigeben() {
    let b = bilder_laden();
    if erreichbar(&b.comfy_url) {
        let _ = netz::agent_lokal(Duration::from_secs(30))
            .post(&format!("{}/free", b.comfy_url))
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
    let ordner = PathBuf::from(&b.comfy_ordner);
    let python = python(&ordner);
    if !python.exists() {
        return Err(format!("{} fehlt.", python.display()));
    }
    if !b.modell_ordner.is_empty() && !b.modelle_pfad().is_dir() {
        return Err(format!("Der Modellordner {} fehlt (Reiter ComfyUI, „Startoptionen“).", b.modell_ordner));
    }
    let pid = PROZESS
        .starten(Command::new(&python).args(b.startargumente()).current_dir(&ordner), &log_pfad(), "ComfyUI-Start")
        .map_err(|e| format!("ComfyUI startet nicht: {e}"))?;
    z.lock().unwrap().log(format!("ComfyUI gestartet (PID {pid})"), Art::Info);
    let t = Instant::now();
    while t.elapsed().as_secs() < 240 {
        std::thread::sleep(Duration::from_secs(2));
        if erreichbar(&b.comfy_url) {
            return Ok(());
        }
        if let Some(s) = PROZESS.ende() {
            return Err(format!("ComfyUI hat sich beendet ({s}), siehe {}", log_pfad().display()));
        }
    }
    Err("ComfyUI wurde in 4 Minuten nicht bereit.".into())
}

// ---------------------------------------------------------------- Bilder

/// Was gerechnet werden soll
pub struct Auftrag {
    pub prompt: String,
    pub breite: u32,
    pub hoehe: u32,
    pub anzahl: u32,
    pub seed: u64,
}

/// FLUX-Arbeitsablauf im API-Format von ComfyUI
fn arbeitsablauf(m: &BildModell, a: &Auftrag) -> Value {
    let mut wf = json!({
        "1": {"class_type": "UNETLoader", "inputs": {"unet_name": m.unet, "weight_dtype": "default"}},
        "2": {"class_type": "ModelSamplingFlux", "inputs": {"model": ["1", 0], "max_shift": 2.77259, "base_shift": 2.77259, "width": a.breite, "height": a.hoehe}},
        "3": {"class_type": "CLIPLoader", "inputs": {"clip_name": m.clip, "type": m.clip_typ, "device": "default"}},
        "4": {"class_type": "VAELoader", "inputs": {"vae_name": m.vae}},
        "5": {"class_type": "CLIPTextEncode", "inputs": {"text": a.prompt, "clip": ["3", 0]}},
        "6": {"class_type": "CLIPTextEncode", "inputs": {"text": "", "clip": ["3", 0]}},
        "8": {"class_type": "EmptyFlux2LatentImage", "inputs": {"width": a.breite, "height": a.hoehe, "batch_size": a.anzahl}},
        "9": {"class_type": "KSampler", "inputs": {"model": ["2", 0], "positive": ["5", 0], "negative": ["6", 0], "latent_image": ["8", 0],
              "seed": a.seed, "steps": m.schritte, "cfg": m.cfg, "sampler_name": m.sampler, "scheduler": m.scheduler, "denoise": 1.0}},
        "10": {"class_type": "VAEDecode", "inputs": {"samples": ["9", 0], "vae": ["4", 0]}},
        "11": {"class_type": "SaveImage", "inputs": {"filename_prefix": "llama_control/bild", "images": ["10", 0]}},
    });
    if !m.lora.is_empty() {
        wf["20"] = json!({"class_type": "LoraLoaderModelOnly", "inputs": {"model": ["1", 0], "lora_name": m.lora, "strength_model": m.lora_staerke}});
        wf["2"]["inputs"]["model"] = json!(["20", 0]);
    }
    wf
}

/// Rechnet den Auftrag in einem laufenden ComfyUI; Ergebnis im Format von /v1/images/generations
pub fn rechnen(b: &BildEinstellungen, m: &BildModell, a: &Auftrag, z: &Geteilt) -> Result<Vec<Value>, String> {
    let agent = netz::agent_lokal(Duration::from_secs(60));
    let wf = arbeitsablauf(m, a);
    let antwort = agent
        .post(&format!("{}/prompt", b.comfy_url))
        .header("Content-Type", "application/json")
        .send(json!({"prompt": wf, "client_id": "llama-control"}).to_string())
        .map_err(|e| format!("ComfyUI: {e}"))?;
    let text = antwort.into_body().read_to_string().map_err(|e| e.to_string())?;
    let v: Value = serde_json::from_str(&text).map_err(|_| format!("ComfyUI: {text}"))?;
    let Some(pid) = v.get("prompt_id").and_then(|p| p.as_str()).map(str::to_string) else {
        return Err(format!("ComfyUI lehnt den Auftrag ab: {}", v.get("error").unwrap_or(&v)));
    };
    z.lock().unwrap().log(format!("ComfyUI: Bild „{}“ in Arbeit ({}×{})", m.id, a.breite, a.hoehe), Art::Info);

    let t = Instant::now();
    let eintrag = loop {
        if t.elapsed().as_secs() > 900 {
            return Err("ComfyUI: kein Ergebnis nach 15 Minuten.".into());
        }
        std::thread::sleep(Duration::from_secs(2));
        let Ok(r) = agent.get(&format!("{}/history/{pid}", b.comfy_url)).call() else { continue };
        let h: Value = serde_json::from_str(&r.into_body().read_to_string().unwrap_or_default()).unwrap_or(Value::Null);
        if let Some(e) = h.get(&pid) {
            break e.clone();
        }
    };
    if eintrag.pointer("/status/status_str").and_then(|s| s.as_str()) == Some("error") {
        let meldung = eintrag
            .pointer("/status/messages")
            .and_then(|m| m.as_array())
            .and_then(|l| l.iter().find(|m| m.get(0).and_then(|x| x.as_str()) == Some("execution_error")))
            .and_then(|m| m.pointer("/1/exception_message"))
            .and_then(|s| s.as_str())
            .unwrap_or("unbekannt");
        return Err(format!("ComfyUI-Fehler: {meldung}"));
    }
    let mut daten = Vec::new();
    if let Some(ausgaben) = eintrag.get("outputs").and_then(|o| o.as_object()) {
        for aus in ausgaben.values() {
            for bild in aus.get("images").and_then(|i| i.as_array()).into_iter().flatten() {
                let datei = bild.get("filename").and_then(|s| s.as_str()).unwrap_or("");
                let unter = bild.get("subfolder").and_then(|s| s.as_str()).unwrap_or("");
                let art = bild.get("type").and_then(|s| s.as_str()).unwrap_or("output");
                let url = format!(
                    "{}/view?filename={}&subfolder={}&type={}",
                    b.comfy_url,
                    url_kodieren(datei),
                    url_kodieren(unter),
                    url_kodieren(art)
                );
                let r = agent.get(&url).call().map_err(|e| format!("Bild holen: {e}"))?;
                let bytes = r.into_body().with_config().limit(200 * 1024 * 1024).read_to_vec().map_err(|e| e.to_string())?;
                daten.push(json!({"b64_json": base64_kodieren(&bytes), "revised_prompt": a.prompt}));
            }
        }
    }
    if daten.is_empty() {
        return Err("ComfyUI hat kein Bild geliefert.".into());
    }
    z.lock().unwrap().log(format!("ComfyUI: {} Bild(er) fertig nach {} s", daten.len(), t.elapsed().as_secs()), Art::Ok);
    Ok(daten)
}

fn url_kodieren(s: &str) -> String {
    let mut aus = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            aus.push(b as char);
        } else {
            aus.push_str(&format!("%{b:02X}"));
        }
    }
    aus
}

fn base64_kodieren(d: &[u8]) -> String {
    const Z: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut aus = String::with_capacity(d.len().div_ceil(3) * 4);
    for c in d.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        aus.push(Z[(n >> 18) as usize & 63] as char);
        aus.push(Z[(n >> 12) as usize & 63] as char);
        aus.push(if c.len() > 1 { Z[(n >> 6) as usize & 63] as char } else { '=' });
        aus.push(if c.len() > 2 { Z[n as usize & 63] as char } else { '=' });
    }
    aus
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startargumente() {
        let mut b = BildEinstellungen { comfy_ordner: r"D:\c".into(), ..Default::default() };
        assert_eq!(b.startargumente(), argumente_vorgabe());
        assert_eq!(b.modelle_pfad(), Path::new(r"D:\c\ComfyUI\models"));
        b.modell_ordner = r"D:\meine modelle".into();
        b.comfy_url = "http://127.0.0.1:8190/".into();
        assert!(argumente::text(&b.startargumente()).ends_with(r#"--models-directory "D:\meine modelle" --port 8190"#));
        assert_eq!(b.modelle_pfad(), Path::new(r"D:\meine modelle"));
    }

    #[test]
    fn version_und_ordner() {
        let t = "# generated\n__version__ = \"0.43.2\"\n";
        assert_eq!(version_lesen(t).as_deref(), Some("0.43.2"));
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

    #[test]
    fn kodierungen() {
        for (roh, soll) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foob", "Zm9vYg==")] {
            assert_eq!(base64_kodieren(roh.as_bytes()), soll);
        }
        assert_eq!(url_kodieren("a b/ü.png"), "a%20b%2F%C3%BC.png");
    }

    #[test]
    fn lora_haengt_zwischen_modell_und_sampling() {
        let mut m = BildEinstellungen::default().bildmodelle.remove(0);
        let a = Auftrag { prompt: "x".into(), breite: 512, hoehe: 512, anzahl: 1, seed: 1 };
        assert_eq!(arbeitsablauf(&m, &a)["2"]["inputs"]["model"], json!(["1", 0]));
        m.lora = "stil.safetensors".into();
        let wf = arbeitsablauf(&m, &a);
        assert_eq!(wf["2"]["inputs"]["model"], json!(["20", 0]));
        assert_eq!(wf["20"]["inputs"]["lora_name"], "stil.safetensors");
    }
}
