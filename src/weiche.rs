//! Weiche: OpenAI-kompatibler Eingang (Standard http://127.0.0.1:8098/v1) fuer LiteLLM und andere Programme.
//!   GET  /health, /v1/models
//!   POST /v1/chat/completions, /v1/completions  → laedt das verlangte Modell bei Bedarf, reicht an llama-server weiter
//!   POST /v1/images/generations                → Bild ueber ComfyUI (FLUX); das Sprachmodell wird dafuer entladen
//! Grafikspeicher gibt es nur einmal: Wechsel zwischen Sprachmodellen und ComfyUI laufen nacheinander (GPU-Sperre)
//! und warten, bis laufende Antworten fertig sind. Automatisches Laden laesst sich abschalten.

use crate::comfy::{self, Auftrag};
use crate::kern::{Art, Befehl, Geteilt};
use crate::konfig::{self, Modell};
use crate::{litellm, nutzung, plan};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Condvar, LazyLock, Mutex};
use std::time::{Duration, Instant};

/// immer nur ein Wechsel zwischen Sprachmodell und ComfyUI zur selben Zeit
static GPU_SPERRE: Mutex<()> = Mutex::new(());
/// Ende des letzten Bildes; danach gibt ComfyUI seinen Grafikspeicher nach der Ruhezeit frei
static LETZTES_BILD: Mutex<Option<Instant>> = Mutex::new(None);
/// Kopfzeile, mit der LiteLLM seine Verbrauchsmeldungen ausweist; der Schluessel gilt bis zum Programmende
pub const MELDE_KOPF: &str = "x-llama-control";
pub static MELDE_SCHLUESSEL: LazyLock<String> = LazyLock::new(|| {
    use std::hash::{BuildHasher, Hasher};
    let zufall = || std::collections::hash_map::RandomState::new().build_hasher().finish();
    format!("{:016x}{:016x}", zufall(), zufall())
});
/// Antworten, die der llama-server gerade ueber die Weiche schreibt
static ANTWORTEN: Laufende = Laufende::neu();
/// so lange wartet ein Wechsel hoechstens auf laufende Antworten
const WARTEN_AUF_ANTWORTEN: Duration = Duration::from_secs(20 * 60);
static AUTO_LADEN: LazyLock<AtomicBool> = LazyLock::new(|| AtomicBool::new(konfig::einstellungen_laden().auto_wechsel));
/// Faehigkeiten je Modell-id aus der GGUF, einmal gelesen
static GELESEN: LazyLock<Mutex<HashMap<String, Faehigkeiten>>> = LazyLock::new(Default::default);

// ---------------------------------------------------------------- Automatisches Laden

/// Duerfen Anfragen Modelle laden, wechseln und Bilder rechnen?
pub fn auto_laden() -> bool {
    AUTO_LADEN.load(Ordering::Relaxed)
}

pub fn auto_laden_setzen(an: bool, z: &Geteilt) {
    AUTO_LADEN.store(an, Ordering::Relaxed);
    konfig::einstellungen_aendern(|e| e.auto_wechsel = an);
    let text = if an { "Automatisches Laden ist an" } else { "Automatisches Laden ist aus: Anfragen laden kein Modell mehr" };
    z.lock().unwrap().log(text, Art::Info);
}

/// Zaehlt laufende Antworten; ein Wechsel wartet, bis keine mehr laeuft
struct Laufende {
    zahl: Mutex<usize>,
    fertig: Condvar,
}

/// Solange dieser Wert lebt, gilt die Antwort als laufend (auch bei Abbruch der Gegenstelle wird er frei)
struct Laufend<'a>(&'a Laufende);

impl Laufende {
    const fn neu() -> Laufende {
        Laufende { zahl: Mutex::new(0), fertig: Condvar::new() }
    }

    fn zahl(&self) -> usize {
        *self.zahl.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn beginnen(&self) -> Laufend<'_> {
        *self.zahl.lock().unwrap_or_else(|e| e.into_inner()) += 1;
        Laufend(self)
    }

    /// true, sobald nichts mehr laeuft; false nach Ablauf der Frist
    fn abwarten(&self, frist: Duration) -> bool {
        let zahl = self.zahl.lock().unwrap_or_else(|e| e.into_inner());
        let (zahl, _) = self.fertig.wait_timeout_while(zahl, frist, |n| *n > 0).unwrap_or_else(|e| e.into_inner());
        *zahl == 0
    }
}

impl Drop for Laufend<'_> {
    fn drop(&mut self) {
        *self.0.zahl.lock().unwrap_or_else(|e| e.into_inner()) -= 1;
        self.0.fertig.notify_all();
    }
}

/// Haelt die Weiche an, wenn gerade keine Antwort laeuft und nichts gewechselt wird
pub fn ruhe() -> Option<std::sync::MutexGuard<'static, ()>> {
    let sperre = GPU_SPERRE.try_lock().ok()?;
    (ANTWORTEN.zahl() == 0).then_some(sperre)
}

/// Nach der Ruhezeit den Grafikspeicher zurueckholen, den ComfyUI seit dem letzten Bild der Weiche haelt
fn comfy_ruhezeit(z: &Geteilt) {
    let minuten = konfig::einstellungen_laden().entladen_nach_min as u64;
    let faellig = LETZTES_BILD.lock().unwrap().is_some_and(|t| minuten > 0 && t.elapsed().as_secs() >= minuten * 60);
    if !faellig {
        return;
    }
    let Some(_ruhe) = ruhe() else { return };
    // Bilder, die jemand in ComfyUI selbst rechnet, nicht stoeren
    if comfy::beschaeftigt() {
        return;
    }
    *LETZTES_BILD.lock().unwrap() = None;
    comfy::freigeben();
    z.lock().unwrap().log(format!("ComfyUI gibt nach {minuten} Minuten ohne Bild den Grafikspeicher frei"), Art::Info);
}

/// HTTP-Code und Meldung
type Absage = (u16, String);

/// Vor jedem Wechsel (mit gehaltener GPU-Sperre): erlaubt? Dann laufende Antworten zu Ende schreiben lassen.
fn wechsel_vorbereiten(wofuer: &str, z: &Geteilt) -> Result<(), Absage> {
    // 400 statt 503: Programme versuchen es sonst immer wieder
    let erlaubt = || {
        let text = || (400, format!("{wofuer}: automatisches Laden ist in Llama Control ausgeschaltet."));
        auto_laden().then_some(()).ok_or_else(text)
    };
    erlaubt()?;
    let n = ANTWORTEN.zahl();
    if n > 0 {
        z.lock().unwrap().log(format!("Weiche: {wofuer} wartet auf {n} laufende Antwort(en)"), Art::Info);
        if !ANTWORTEN.abwarten(WARTEN_AUF_ANTWORTEN) {
            return Err((503, format!("{wofuer}: das geladene Modell ist seit 20 Minuten beschäftigt.")));
        }
        erlaubt()?; // kann inzwischen ausgeschaltet worden sein
    }
    Ok(())
}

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
            let kontext = konfig::kontext_beim_start(m);
            json!({
                "id": m.id,
                "object": "model",
                "owned_by": "llama-control",
                "name": m.anzeige(),
                "context_length": kontext,
                "max_model_len": kontext,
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
    let zr = z.clone();
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_secs(30));
            comfy_ruhezeit(&zr);
        }
    });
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
            let _laufend = match sprachmodell_bereit(&modell, z, kern) {
                Ok(l) => l,
                Err((code, e)) => return fehler(anfrage, code, &e),
            };
            let ziel_pfad = if pfad.starts_with("/v1") { pfad.clone() } else { format!("/v1{pfad}") };
            weiterreichen(anfrage, z, &ziel_pfad, koerper);
        }
        ("POST", "/v1/images/generations" | "/images/generations") => {
            let (_, wert) = koerper_lesen(&mut anfrage);
            match bild_erzeugen(&wert, z, kern) {
                Ok(v) => json_antwort(anfrage, 200, v),
                Err((code, e)) => fehler(anfrage, code, &e),
            }
        }
        ("POST", "/nutzung") => {
            let erlaubt = anfrage.headers().iter().any(|h| h.field.equiv(MELDE_KOPF) && h.value.as_str() == MELDE_SCHLUESSEL.as_str());
            if !erlaubt {
                return fehler(anfrage, 403, "Nur für LiteLLM.");
            }
            let (_, wert) = koerper_lesen(&mut anfrage);
            nutzung::eintragen(&wert);
            json_antwort(anfrage, 200, json!({"ok": true}));
        }
        _ => fehler(anfrage, 404, "Unbekannter Pfad."),
    }
}

/// Wartet, bis `modell` im llama-server bereit ist; laedt es bei Bedarf.
/// Die Antwort gilt ab hier als laufend, noch bevor die GPU-Sperre frei wird: kein Wechsel kommt dazwischen.
fn sprachmodell_bereit(modell: &str, z: &Geteilt, kern: &Sender<Befehl>) -> Result<Laufend<'static>, Absage> {
    let daten = konfig::modelle_laden();
    let Some(eintrag) = daten.modelle.iter().find(|m| m.id == modell) else {
        return Err((404, format!("Unbekanntes Modell `{modell}`.")));
    };
    let _sperre = GPU_SPERRE.lock().unwrap_or_else(|e| e.into_inner());
    let jetzt = z.lock().unwrap().clone();
    let gleiches = jetzt.modell_id.as_deref() == Some(modell);
    if gleiches && jetzt.laeuft && jetzt.bereit {
        return Ok(ANTWORTEN.beginnen());
    }
    if !(gleiches && jetzt.laeuft) {
        wechsel_vorbereiten(&format!("Laden von {}", eintrag.anzeige()), z)?;
        comfy::freigeben();
        z.lock().unwrap().log(format!("Weiche: lade {modell} für eine Anfrage"), Art::Info);
        let (tx, rx) = channel();
        kern.send(Befehl::Wechsel { modell: modell.to_string(), profil: None, antwort: Some(tx) })
            .map_err(|_| (503, "Steuerung beendet.".to_string()))?;
        match rx.recv_timeout(Duration::from_secs(120)) {
            Ok((true, _)) => {}
            Ok((false, m)) => return Err((503, format!("Laden von `{modell}` fehlgeschlagen: {m}"))),
            Err(_) => return Err((503, "Zeitüberschreitung beim Wechsel.".into())),
        }
    }
    let t = Instant::now();
    loop {
        let s = z.lock().unwrap().clone();
        if s.modell_id.as_deref() == Some(modell) && s.laeuft && s.bereit {
            return Ok(ANTWORTEN.beginnen());
        }
        let anlauf = t.elapsed().as_secs() < 8;
        if !s.laeuft && !anlauf {
            return Err((503, format!("`{modell}` ist beim Laden beendet worden (siehe Protokoll).")));
        }
        if t.elapsed().as_secs() > 600 {
            return Err((503, format!("`{modell}` wurde in 10 Minuten nicht bereit.")));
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

fn bild_erzeugen(anfrage: &Value, z: &Geteilt, kern: &Sender<Befehl>) -> Result<Value, Absage> {
    let b = comfy::bilder_laden();
    let id = anfrage.get("model").and_then(|m| m.as_str()).unwrap_or("");
    let id = id.rsplit('/').next().unwrap_or(id);
    let m = b
        .bildmodelle
        .iter()
        .find(|m| m.id == id || litellm::name_bild(m).rsplit('/').next() == Some(id))
        .or_else(|| if id.is_empty() { b.bildmodelle.first() } else { None })
        .ok_or_else(|| (404, format!("Unbekanntes Bildmodell `{id}`.")))?;
    let mut prompt = anfrage.get("prompt").and_then(|p| p.as_str()).unwrap_or("").trim().to_string();
    if prompt.is_empty() {
        return Err((400, "Feld `prompt` fehlt.".into()));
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
    wechsel_vorbereiten(&format!("Bild mit {}", m.name), z)?;
    // Grafikspeicher frei machen: Sprachmodell entladen
    if z.lock().unwrap().laeuft {
        z.lock().unwrap().log("Weiche: Sprachmodell wird für ein Bild entladen", Art::Info);
        let (tx, rx) = channel();
        kern.send(Befehl::Stopp { antwort: Some(tx) }).map_err(|_| (503, "Steuerung beendet.".to_string()))?;
        if let Ok((false, m)) = rx.recv_timeout(Duration::from_secs(60)) {
            return Err((503, format!("Sprachmodell lässt sich nicht entladen: {m}")));
        }
    }
    *LETZTES_BILD.lock().unwrap() = Some(Instant::now());
    let daten = comfy::sicherstellen(&b, z).and_then(|()| comfy::rechnen(&b, m, &auftrag, z)).map_err(|e| (500, e))?;
    *LETZTES_BILD.lock().unwrap() = Some(Instant::now());
    let jetzt = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    Ok(json!({"created": jetzt, "data": daten}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wechsel_wartet_auf_antworten() {
        let l = Laufende::neu();
        assert!(l.abwarten(Duration::ZERO));
        let (a, b) = (l.beginnen(), l.beginnen());
        drop(a);
        assert!(!l.abwarten(Duration::from_millis(20)), "eine Antwort laeuft noch");
        std::thread::scope(|s| {
            s.spawn(move || {
                std::thread::sleep(Duration::from_millis(50));
                drop(b);
            });
            assert!(l.abwarten(Duration::from_secs(10)));
        });
        assert_eq!(l.zahl(), 0);
    }
}
