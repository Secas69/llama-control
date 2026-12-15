//! Weiche: OpenAI-kompatibler Eingang (Standard http://127.0.0.1:8098/v1) fuer LiteLLM und andere Programme.
//!   GET  /health, /v1/models
//!   POST /v1/chat/completions, /v1/completions  → laedt das verlangte Modell bei Bedarf, reicht an llama-server weiter
//!   POST /v1/images/generations                → Bild ueber ComfyUI (FLUX); das Sprachmodell wird dafuer entladen
//! Grafikspeicher gibt es nur einmal: Wechsel zwischen Sprachmodell und ComfyUI laufen nacheinander (GPU-Sperre).

use crate::comfy::{self, Auftrag};
use crate::kern::{Art, Befehl, Geteilt};
use crate::konfig::{self, Modell};
use crate::{litellm, plan};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::mpsc::{Sender, channel};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

/// immer nur ein Wechsel zwischen Sprachmodell und ComfyUI zur selben Zeit
static GPU_SPERRE: Mutex<()> = Mutex::new(());
/// Faehigkeiten je Modell-id aus der GGUF, einmal gelesen
static GELESEN: LazyLock<Mutex<HashMap<String, Faehigkeiten>>> = LazyLock::new(Default::default);

// ---------------------------------------------------------------- Modellliste

#[derive(Debug, Clone, Copy, Default)]
pub struct Faehigkeiten {
    pub werkzeuge: bool,
    pub denken: bool,
}

/// Faehigkeiten eines Modells: Angaben in modelle.json gehen vor dem Chat-Template der GGUF
pub fn faehigkeiten(m: &Modell) -> Faehigkeiten {
    let gemerkt = faehigkeiten_gguf(&m.id);
    let gguf = gemerkt.unwrap_or_else(|| match plan::analysieren(m) {
        Ok(a) => {
            let f = Faehigkeiten { werkzeuge: a.werkzeuge, denken: a.denken };
            GELESEN.lock().unwrap().insert(m.id.clone(), f);
            f
        }
        // nicht merken: nach dem Download neu lesen
        Err(_) => Faehigkeiten::default(),
    });
    Faehigkeiten { werkzeuge: m.werkzeuge.unwrap_or(gguf.werkzeuge), denken: m.denken.unwrap_or(gguf.denken) }
}

/// Was die GGUF sagt, nur aus dem Zwischenspeicher (fuer das Fenster)
pub fn faehigkeiten_gguf(id: &str) -> Option<Faehigkeiten> {
    GELESEN.lock().unwrap().get(id).copied()
}

pub fn faehigkeiten_vergessen() {
    GELESEN.lock().unwrap().clear();
}

fn modellliste() -> Value {
    let daten = konfig::modelle_laden();
    let mut liste: Vec<Value> = daten
        .modelle
        .iter()
        .filter(|m| std::path::Path::new(&m.datei).exists())
        .map(|m| {
            let f = faehigkeiten(m);
            json!({
                "id": m.id,
                "object": "model",
                "owned_by": "llama-control",
                "name": m.anzeige(),
                "context_length": m.kontext,
                "max_model_len": m.kontext,
                "capabilities": {
                    "tools": f.werkzeuge,
                    "reasoning": f.denken,
                    "vision": m.mmproj.is_some(),
                },
            })
        })
        .collect();
    for b in comfy::bilder_laden().bildmodelle {
        liste.push(json!({"id": b.id, "object": "model", "owned_by": "llama-control", "name": b.name, "mode": "image_generation"}));
    }
    json!({"object": "list", "data": liste})
}

// ---------------------------------------------------------------- Server

pub fn starten(port: u16, z: Geteilt, kern: Sender<Befehl>) -> Result<(), String> {
    let server = tiny_http::Server::http(("127.0.0.1", port)).map_err(|e| e.to_string())?;
    std::thread::Builder::new()
        .name("weiche".into())
        .spawn(move || {
            for anfrage in server.incoming_requests() {
                let z = z.clone();
                let kern = kern.clone();
                // jede Anfrage eigener Thread: Antworten koennen minutenlang streamen
                let _ = std::thread::Builder::new().name("weiche-anfrage".into()).spawn(move || {
                    behandeln(anfrage, &z, &kern);
                });
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}

fn json_antwort(anfrage: tiny_http::Request, code: u16, wert: Value) {
    let kopf = tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..]).unwrap();
    let r = tiny_http::Response::from_string(wert.to_string()).with_status_code(code).with_header(kopf);
    let _ = anfrage.respond(r);
}

fn fehler(anfrage: tiny_http::Request, code: u16, text: &str) {
    json_antwort(anfrage, code, json!({"error": {"message": text, "type": "llama_control", "code": code}}));
}

fn koerper_lesen(anfrage: &mut tiny_http::Request) -> (Vec<u8>, Value) {
    let mut koerper = Vec::new();
    let _ = anfrage.as_reader().read_to_end(&mut koerper);
    let wert = serde_json::from_slice(&koerper).unwrap_or(Value::Null);
    (koerper, wert)
}

fn behandeln(mut anfrage: tiny_http::Request, z: &Geteilt, kern: &Sender<Befehl>) {
    let url = anfrage.url().to_string();
    let pfad = url.split('?').next().unwrap_or("").trim_end_matches('/').to_string();
    let methode = anfrage.method().as_str().to_uppercase();
    match (methode.as_str(), pfad.as_str()) {
        ("GET", "" | "/health" | "/v1/health") => json_antwort(anfrage, 200, json!({"status": "ok"})),
        ("GET", "/v1/models" | "/models") => json_antwort(anfrage, 200, modellliste()),
        ("POST", "/v1/chat/completions" | "/v1/completions" | "/chat/completions" | "/completions") => {
            let (koerper, wert) = koerper_lesen(&mut anfrage);
            let Some(modell) = wert.get("model").and_then(|m| m.as_str()) else {
                return fehler(anfrage, 400, "Feld `model` fehlt.");
            };
            let modell = modell.rsplit('/').next().unwrap_or(modell).to_string();
            if let Err(e) = sprachmodell_bereit(&modell, z, kern) {
                return fehler(anfrage, 503, &e);
            }
            let ziel_pfad = if pfad.starts_with("/v1") { pfad.clone() } else { format!("/v1{pfad}") };
            weiterreichen(anfrage, z, &ziel_pfad, koerper);
        }
        ("POST", "/v1/images/generations" | "/images/generations") => {
            let (_, wert) = koerper_lesen(&mut anfrage);
            match bild_erzeugen(&wert, z, kern) {
                Ok(v) => json_antwort(anfrage, 200, v),
                Err(e) => fehler(anfrage, 500, &e),
            }
        }
        _ => fehler(anfrage, 404, "Unbekannter Pfad."),
    }
}

/// Wartet, bis `modell` im llama-server bereit ist; laedt es bei Bedarf.
fn sprachmodell_bereit(modell: &str, z: &Geteilt, kern: &Sender<Befehl>) -> Result<(), String> {
    let daten = konfig::modelle_laden();
    if !daten.modelle.iter().any(|m| m.id == modell) {
        return Err(format!("Unbekanntes Modell `{modell}`."));
    }
    let _sperre = GPU_SPERRE.lock().unwrap_or_else(|e| e.into_inner());
    let jetzt = z.lock().unwrap().clone();
    let gleiches = jetzt.modell_id.as_deref() == Some(modell);
    if gleiches && jetzt.laeuft && jetzt.bereit {
        return Ok(());
    }
    if !(gleiches && jetzt.laeuft) {
        if !konfig::einstellungen_laden().auto_wechsel {
            return Err(format!(
                "Modell `{modell}` ist nicht geladen (geladen: {}); automatischer Wechsel ist aus.",
                jetzt.modell_id.unwrap_or_else(|| "keins".into())
            ));
        }
        comfy::freigeben();
        z.lock().unwrap().log(format!("Weiche: lade {modell} für eine Anfrage"), Art::Info);
        let (tx, rx) = channel();
        kern.send(Befehl::Wechsel { modell: modell.to_string(), profil: None, antwort: Some(tx) })
            .map_err(|_| "Steuerung beendet.".to_string())?;
        match rx.recv_timeout(Duration::from_secs(120)) {
            Ok((true, _)) => {}
            Ok((false, m)) => return Err(format!("Laden von `{modell}` fehlgeschlagen: {m}")),
            Err(_) => return Err("Zeitüberschreitung beim Wechsel.".into()),
        }
    }
    let t = Instant::now();
    loop {
        let s = z.lock().unwrap().clone();
        if s.modell_id.as_deref() == Some(modell) && s.laeuft && s.bereit {
            return Ok(());
        }
        let anlauf = t.elapsed().as_secs() < 8;
        if !s.laeuft && !anlauf {
            return Err(format!("`{modell}` ist beim Laden beendet worden (siehe Protokoll)."));
        }
        if t.elapsed().as_secs() > 600 {
            return Err(format!("`{modell}` wurde in 10 Minuten nicht bereit."));
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// Reicht die Anfrage an den llama-server weiter und streamt die Antwort Stueck fuer Stueck zurueck.
fn weiterreichen(anfrage: tiny_http::Request, z: &Geteilt, pfad: &str, koerper: Vec<u8>) {
    let port = z.lock().unwrap().port;
    let agent: ureq::Agent =
        ureq::Agent::config_builder().http_status_as_error(false).timeout_connect(Some(Duration::from_secs(10))).build().into();
    let antwort = agent.post(&format!("http://127.0.0.1:{port}{pfad}")).header("Content-Type", "application/json").send(&koerper[..]);
    let antwort = match antwort {
        Ok(a) => a,
        Err(e) => return fehler(anfrage, 502, &format!("llama-server nicht erreichbar: {e}")),
    };
    let code = antwort.status().as_u16();
    let art = antwort.headers().get("content-type").and_then(|h| h.to_str().ok()).unwrap_or("application/json").to_string();
    let mut leser = antwort.into_body().into_reader();
    // eigener Ausgang statt tiny_http-Antwort: tiny_http puffert Chunks bis 8 KB, das bremst das Streaming
    let mut aus = anfrage.into_writer();
    let kopf = format!(
        "HTTP/1.1 {code} {}\r\nContent-Type: {art}\r\nCache-Control: no-cache\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n",
        if code < 400 { "OK" } else { "Error" }
    );
    if aus.write_all(kopf.as_bytes()).is_err() {
        return;
    }
    let mut puffer = vec![0u8; 16 * 1024];
    loop {
        match leser.read(&mut puffer) {
            Ok(0) => break,
            Ok(n) => {
                let stueck = format!("{n:x}\r\n");
                if aus.write_all(stueck.as_bytes()).is_err()
                    || aus.write_all(&puffer[..n]).is_err()
                    || aus.write_all(b"\r\n").is_err()
                    || aus.flush().is_err()
                {
                    return; // Gegenstelle hat abgebrochen
                }
            }
            Err(_) => break,
        }
    }
    let _ = aus.write_all(b"0\r\n\r\n");
    let _ = aus.flush();
}

// ---------------------------------------------------------------- Bilder

fn bild_erzeugen(anfrage: &Value, z: &Geteilt, kern: &Sender<Befehl>) -> Result<Value, String> {
    let b = comfy::bilder_laden();
    let id = anfrage.get("model").and_then(|m| m.as_str()).unwrap_or("");
    let id = id.rsplit('/').next().unwrap_or(id);
    let m = b
        .bildmodelle
        .iter()
        .find(|m| m.id == id || litellm::name_bild(m).rsplit('/').next() == Some(id))
        .or_else(|| if id.is_empty() { b.bildmodelle.first() } else { None })
        .ok_or_else(|| format!("Unbekanntes Bildmodell `{id}`."))?;
    let mut prompt = anfrage.get("prompt").and_then(|p| p.as_str()).unwrap_or("").trim().to_string();
    if prompt.is_empty() {
        return Err("Feld `prompt` fehlt.".into());
    }
    if !m.vorspann.is_empty() && !prompt.to_lowercase().contains(&m.vorspann.trim().trim_end_matches(',').to_lowercase()) {
        prompt = format!("{}{}", m.vorspann, prompt);
    }
    let (mut breite, mut hoehe) = (m.breite, m.hoehe);
    if let Some((bb, hh)) = anfrage.get("size").and_then(|s| s.as_str()).and_then(|s| s.split_once('x'))
        && let (Ok(bb), Ok(hh)) = (bb.trim().parse::<u32>(), hh.trim().parse::<u32>())
    {
        breite = (bb.clamp(256, 2048) / 16) * 16;
        hoehe = (hh.clamp(256, 2048) / 16) * 16;
    }
    let anzahl = anfrage.get("n").and_then(|n| n.as_u64()).unwrap_or(1).clamp(1, 4) as u32;
    let seed = anfrage.get("seed").and_then(|s| s.as_u64()).unwrap_or_else(|| {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1) % 1_000_000_000_000
    });
    let auftrag = Auftrag { prompt, breite, hoehe, anzahl, seed };

    let _sperre = GPU_SPERRE.lock().unwrap_or_else(|e| e.into_inner());
    // Grafikspeicher frei machen: Sprachmodell entladen
    if z.lock().unwrap().laeuft {
        z.lock().unwrap().log("Weiche: Sprachmodell wird für ein Bild entladen", Art::Info);
        let (tx, rx) = channel();
        kern.send(Befehl::Stopp { antwort: Some(tx) }).map_err(|_| "Steuerung beendet.".to_string())?;
        let _ = rx.recv_timeout(Duration::from_secs(60));
    }
    comfy::sicherstellen(&b, z)?;
    let daten = comfy::rechnen(&b, m, &auftrag, z)?;
    let jetzt = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    Ok(json!({"created": jetzt, "data": daten}))
}
