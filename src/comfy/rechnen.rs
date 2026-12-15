//! Ein Bild rechnen: Auftrag an ComfyUI geben, auf das Ergebnis warten, die Bilder holen.

use super::{BildEinstellungen, BildModell, Familie};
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

/// Was ein SDXL-Modell nicht malen soll; die anderen Familien brauchen das nicht
const SDXL_OHNE: &str = "worst quality, low quality, blurry, bad anatomy, extra fingers, watermark, text";

/// Arbeitsablauf im API-Format von ComfyUI. Jede Familie laedt ihre Teile anders, gerechnet wird ueberall gleich.
pub fn arbeitsablauf(m: &BildModell, a: &Auftrag) -> Value {
    let knoten = |art: &str, inputs: Value| json!({"class_type": art, "inputs": inputs});
    let text = |text: &str| knoten("CLIPTextEncode", json!({"text": text, "clip": ["3", 0]}));
    let encoder = || knoten("CLIPLoader", json!({"clip_name": m.clip, "type": m.clip_typ, "device": "default"}));
    let mut wf = json!({
        "1": if m.unet.to_lowercase().ends_with(".gguf") {
            knoten("UnetLoaderGGUF", json!({"unet_name": m.unet}))
        } else {
            knoten("UNETLoader", json!({"unet_name": m.unet, "weight_dtype": "default"}))
        },
        "4": knoten("VAELoader", json!({"vae_name": m.vae})),
        "5": text(&a.prompt),
        "6": text(""),
        "8": knoten("EmptyLatentImage", json!({"width": a.breite, "height": a.hoehe, "batch_size": a.anzahl})),
        "9": knoten("KSampler", json!({"model": ["1", 0], "positive": ["5", 0], "negative": ["6", 0], "latent_image": ["8", 0],
              "seed": a.seed, "steps": m.schritte, "cfg": m.cfg, "sampler_name": m.sampler, "scheduler": m.scheduler, "denoise": 1.0})),
        "10": knoten("VAEDecode", json!({"samples": ["9", 0], "vae": ["4", 0]})),
        "11": knoten("SaveImage", json!({"filename_prefix": "llama_control/bild", "images": ["10", 0]})),
    });
    // LoRA gleich hinter dem Modell
    let modell = if m.lora.is_empty() {
        json!(["1", 0])
    } else {
        wf["20"] = knoten("LoraLoaderModelOnly", json!({"model": ["1", 0], "lora_name": m.lora, "strength_model": m.lora_staerke}));
        json!(["20", 0])
    };
    wf["9"]["inputs"]["model"] = modell.clone();
    match m.art {
        Familie::Flux3 => {
            wf["3"] = encoder();
            wf["8"]["class_type"] = "EmptyFlux2LatentImage".into();
            wf["2"] = knoten(
                "ModelSamplingFlux",
                json!({"model": modell, "max_shift": 2.77259, "base_shift": 2.77259, "width": a.breite, "height": a.hoehe}),
            );
            wf["9"]["inputs"]["model"] = json!(["2", 0]);
        }
        Familie::Flux2 => {
            // FLUX 2 hat seinen eigenen Schrittplan, deshalb die zerlegte Fassung von KSampler
            wf["3"] = encoder();
            wf["8"]["class_type"] = "EmptyFlux2LatentImage".into();
            wf["12"] = knoten("RandomNoise", json!({"noise_seed": a.seed}));
            wf["13"] = knoten("KSamplerSelect", json!({"sampler_name": m.sampler}));
            wf["14"] = knoten("Flux2Scheduler", json!({"steps": m.schritte, "width": a.breite, "height": a.hoehe}));
            wf["15"] = knoten("CFGGuider", json!({"model": modell, "positive": ["5", 0], "negative": ["6", 0], "cfg": m.cfg}));
            wf["9"] = knoten(
                "SamplerCustomAdvanced",
                json!({"noise": ["12", 0], "guider": ["15", 0], "sampler": ["13", 0], "sigmas": ["14", 0], "latent_image": ["8", 0]}),
            );
        }
        Familie::Flux1 => {
            wf["3"] = knoten("DualCLIPLoader", json!({"clip_name1": m.clip, "clip_name2": m.clip2, "type": "flux"}));
            wf["7"] = knoten("FluxGuidance", json!({"conditioning": ["5", 0], "guidance": 3.5}));
            wf["9"]["inputs"]["positive"] = json!(["7", 0]);
        }
        Familie::Sdxl => {
            wf["1"] = knoten("CheckpointLoaderSimple", json!({"ckpt_name": m.unet}));
            wf["5"]["inputs"]["clip"] = json!(["1", 1]);
            wf["6"] = knoten("CLIPTextEncode", json!({"text": SDXL_OHNE, "clip": ["1", 1]}));
            wf["10"]["inputs"]["vae"] = json!(["1", 2]);
            wf.as_object_mut().map(|w| w.remove("4"));
        }
        Familie::Qwen21 => {
            wf["3"] = encoder();
            let inputs = json!({"clip": ["3", 0], "prompt": a.prompt, "negative_prompt": "", "resolution": 1024});
            wf["5"] = knoten("TextEncodeQwenImage21", inputs);
            wf["9"]["inputs"]["negative"] = json!(["5", 1]);
            wf.as_object_mut().map(|w| w.remove("6"));
        }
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

    /// Jede Verbindung muss auf einen vorhandenen Knoten zeigen, und jeder Knoten muss gebraucht werden
    #[test]
    fn rechenwege_sind_vollstaendig() {
        let a = Auftrag { prompt: "x".into(), breite: 512, hoehe: 768, anzahl: 1, seed: 1 };
        for art in [Familie::Flux3, Familie::Flux2, Familie::Flux1, Familie::Sdxl, Familie::Qwen21] {
            for lora in ["", "stil.safetensors"] {
                let m = BildModell { art, unet: "m.gguf".into(), lora: lora.into(), ..Default::default() };
                let wf = arbeitsablauf(&m, &a);
                let knoten = wf.as_object().unwrap();
                let ziele = knoten.values().flat_map(|k| k["inputs"].as_object().unwrap().values());
                let ziele: Vec<&str> = ziele.filter_map(|v| v.as_array()?.first()?.as_str()).collect();
                assert!(ziele.iter().all(|z| knoten.contains_key(*z)), "{art:?}: {wf:#}");
                for id in knoten.keys().filter(|id| *id != "11") {
                    assert!(ziele.contains(&id.as_str()), "{art:?}: Knoten {id} haengt in der Luft");
                }
            }
        }
    }
}
