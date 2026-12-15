//! ComfyUI: Bildmodelle (bilder.json), Start und Ende des Dienstes, Bilder rechnen.

use crate::kern::{Art, Geteilt};
use crate::prozess::Dienstprozess;
use crate::{konfig, netz};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::PathBuf;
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
            comfy_argumente: vec![
                "-s".into(),
                r"ComfyUI\main.py".into(),
                "--windows-standalone-build".into(),
                "--disable-pinned-memory".into(),
                "--disable-auto-launch".into(),
            ],
            bildmodelle: vec![flux],
        }
    }
}

fn bilder_pfad() -> PathBuf {
    konfig::daten_pfad("bilder.json")
}

/// bilder.json; beim ersten Mal mit den Vorgaben angelegt
pub fn bilder_laden() -> BildEinstellungen {
    let pfad = bilder_pfad();
    if !pfad.exists() {
        let _ = bilder_speichern(&BildEinstellungen::default());
    }
    konfig::json_laden(&pfad).unwrap_or_default()
}

pub fn bilder_speichern(b: &BildEinstellungen) -> Result<(), String> {
    konfig::json_speichern(&bilder_pfad(), b)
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
    let python = ordner.join("python_embeded").join("python.exe");
    if !python.exists() {
        return Err(format!("{} fehlt.", python.display()));
    }
    let pid = PROZESS
        .starten(Command::new(&python).args(&b.comfy_argumente).current_dir(&ordner), &log_pfad(), "ComfyUI-Start")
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
