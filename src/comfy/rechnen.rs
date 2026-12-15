//! Ein Bild rechnen: Auftrag an ComfyUI geben, auf das Ergebnis warten, die Bilder holen.

use super::{BildEinstellungen, BildModell};
use crate::kern::{Art, Geteilt};
use crate::kodierung::{base64, url_kodieren};
use crate::{felder, netz};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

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
    let beginn = Instant::now();
    let agent = netz::agent_lokal(Duration::from_secs(60));
    let auftrag = json!({"prompt": arbeitsablauf(m, a), "client_id": "llama-control"});
    let anfrage = agent.post(&format!("{}/prompt", b.comfy_url)).content_type("application/json");
    let antwort = netz::json(anfrage.send(auftrag.to_string())).map_err(|e| format!("ComfyUI: {e}"))?;
    let nummer = felder::text(&antwort, "prompt_id");
    if nummer.is_empty() {
        return Err(format!("ComfyUI lehnt den Auftrag ab: {}", antwort.get("error").unwrap_or(&antwort)));
    }
    z.log(format!("ComfyUI: Bild „{}“ in Arbeit ({}×{})", m.id, a.breite, a.hoehe), Art::Info);

    let ergebnis = ergebnis_abwarten(&agent, &b.comfy_url, nummer)?;
    let mut daten = Vec::new();
    for ausgabe in ergebnis.get("outputs").and_then(Value::as_object).into_iter().flat_map(|o| o.values()) {
        for bild in felder::liste(ausgabe, "images") {
            let teil = |k: &str| url_kodieren(felder::text(bild, k));
            let art = if felder::text(bild, "type").is_empty() { "output".into() } else { teil("type") };
            let url = format!("{}/view?filename={}&subfolder={}&type={art}", b.comfy_url, teil("filename"), teil("subfolder"));
            let r = agent.get(&url).call().map_err(|e| format!("Bild holen: {e}"))?;
            let bytes = r.into_body().with_config().limit(200 * 1024 * 1024).read_to_vec().map_err(|e| e.to_string())?;
            daten.push(json!({"b64_json": base64(&bytes), "revised_prompt": a.prompt}));
        }
    }
    if daten.is_empty() {
        return Err("ComfyUI hat kein Bild geliefert.".into());
    }
    z.log(format!("ComfyUI: {} Bild(er) fertig nach {} s", daten.len(), beginn.elapsed().as_secs()), Art::Ok);
    Ok(daten)
}

/// Eintrag des Auftrags im Verlauf von ComfyUI, sobald er fertig ist
fn ergebnis_abwarten(agent: &ureq::Agent, url: &str, nummer: &str) -> Result<Value, String> {
    let beginn = Instant::now();
    while beginn.elapsed() < Duration::from_secs(15 * 60) {
        std::thread::sleep(Duration::from_secs(2));
        let verlauf = netz::json(agent.get(&format!("{url}/history/{nummer}")).call()).unwrap_or_default();
        let Some(eintrag) = verlauf.get(nummer) else { continue };
        let status = &eintrag["status"];
        if felder::text(status, "status_str") != "error" {
            return Ok(eintrag.clone());
        }
        let fehler = felder::liste(status, "messages").iter().find(|m| m[0] == "execution_error");
        let text = fehler.map_or("", |f| felder::text(&f[1], "exception_message"));
        return Err(format!("ComfyUI-Fehler: {}", if text.is_empty() { "unbekannt" } else { text }));
    }
    Err("ComfyUI: kein Ergebnis nach 15 Minuten.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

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
