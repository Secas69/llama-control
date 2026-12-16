//! Weiche: OpenAI-kompatibler Eingang (Standard http://127.0.0.1:8098/v1) fuer LiteLLM und andere Programme.
//!   GET  /health, /v1/models
//!   POST /v1/chat/completions, /v1/completions  → laedt das verlangte Modell bei Bedarf, reicht an llama-server weiter
//!   POST /v1/images/generations                → Bild ueber ComfyUI (FLUX); das Sprachmodell wird dafuer entladen
//!   POST /v1/embeddings, /v1/rerank           → Hilfsmodelle auf der CPU, neben dem Sprachmodell
//!   POST /nutzung                              → Verbrauchsmeldungen von LiteLLM
//! Grafikspeicher gibt es nur einmal: Wechsel zwischen Sprachmodellen und ComfyUI laufen nacheinander (GPU-Sperre)
//! und warten, bis laufende Antworten fertig sind. Automatisches Laden laesst sich abschalten.

use crate::comfy::{self, Auftrag, BildModell};
use crate::hilfsmodelle::{self, Aufgabe};
use crate::kern::{Art, Befehl, Geteilt, Steuerung};
use crate::speicher::{self, Speicher};
use crate::threads::sperren;
use crate::{analyse, felder, konfig, litellm, netz, nutzung, startbefehl, system, zeit};
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// immer nur ein Wechsel zwischen Sprachmodell und ComfyUI zur selben Zeit
static GPU_SPERRE: Mutex<()> = Mutex::new(());
/// Ende des letzten Bildes, egal wer es angefordert hat; None, wenn ComfyUI seinen Grafikspeicher schon abgegeben hat
static LETZTES_BILD: Mutex<Option<Instant>> = Mutex::new(None);
/// Bildmodell des laufenden oder letzten Auftrags, und ob ComfyUI gerade rechnet
static COMFY_MODELL: Mutex<Option<(String, bool)>> = Mutex::new(None);
/// Kopfzeile, mit der LiteLLM seine Verbrauchsmeldungen ausweist; der Schluessel gilt bis zum Programmende
pub const MELDE_KOPF: &str = "x-llama-control";
pub static MELDE_SCHLUESSEL: LazyLock<String> = LazyLock::new(|| system::zufall_hex(16));
/// Antworten, die der llama-server gerade ueber die Weiche schreibt
static ANTWORTEN: Laufende = Laufende::neu();
/// so lange wartet ein Wechsel hoechstens auf laufende Antworten
const WARTEN_AUF_ANTWORTEN: Duration = Duration::from_secs(20 * 60);
static AUTO_LADEN: LazyLock<AtomicBool> = LazyLock::new(|| AtomicBool::new(konfig::einstellungen_laden().auto_wechsel));

/// Warum eine Anfrage nicht geht: HTTP-Code und Meldung
type Absage = (u16, String);

// ---------------------------------------------------------------- Automatisches Laden

/// Duerfen Anfragen Modelle laden, wechseln und Bilder rechnen?
pub fn auto_laden() -> bool {
    AUTO_LADEN.load(Ordering::Relaxed)
}

pub fn auto_laden_setzen(an: bool, z: &Geteilt) {
    AUTO_LADEN.store(an, Ordering::Relaxed);
    konfig::einstellungen_aendern(|e| e.auto_wechsel = an);
    let text = if an { "Automatisches Laden ist an" } else { "Automatisches Laden ist aus: Anfragen laden kein Modell mehr" };
    z.log(text, Art::Info);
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
        *sperren(&self.zahl)
    }

    fn beginnen(&self) -> Laufend<'_> {
        *sperren(&self.zahl) += 1;
        Laufend(self)
    }

    /// true, sobald nichts mehr laeuft; false nach Ablauf der Frist
    fn abwarten(&self, frist: Duration) -> bool {
        let warten = self.fertig.wait_timeout_while(sperren(&self.zahl), frist, |n| *n > 0);
        let (zahl, _) = warten.unwrap_or_else(PoisonError::into_inner);
        *zahl == 0
    }
}

impl Drop for Laufend<'_> {
    fn drop(&mut self) {
        *sperren(&self.0.zahl) -= 1;
        self.0.fertig.notify_all();
    }
}

/// Haelt die Weiche an, wenn gerade keine Antwort laeuft und nichts gewechselt wird
pub fn ruhe() -> Option<MutexGuard<'static, ()>> {
    let sperre = GPU_SPERRE.try_lock().ok()?;
    (ANTWORTEN.zahl() == 0).then_some(sperre)
}

/// Auch Bilder mitzaehlen, die jemand in ComfyUI selbst rechnet. true, solange es rechnet.
pub fn comfy_beobachten() -> bool {
    /// Nummer des letzten bekannten Auftrags
    static GESEHEN: Mutex<Option<String>> = Mutex::new(None);
    let Some(jetzt) = comfy::auftraege() else {
        // ohne Auskunft lieber annehmen, dass es noch Modelle haelt
        sperren(&LETZTES_BILD).get_or_insert_with(Instant::now);
        return false;
    };
    let mut gesehen = sperren(&GESEHEN);
    if jetzt.rechnet || (jetzt.letzter.is_some() && *gesehen != jetzt.letzter) {
        *sperren(&LETZTES_BILD) = Some(Instant::now());
        *gesehen = jetzt.letzter;
    }
    *sperren(&COMFY_MODELL) = jetzt.modell.map(|name| (name, jetzt.rechnet));
    jetzt.rechnet
}

/// Bildmodell, das ComfyUI gerade geladen hat, und ob es rechnet
pub fn comfy_modell(speicher: &Speicher) -> Option<(String, bool)> {
    /// So viel belegt Windows selbst hoechstens (MiB). Ist nicht mehr belegt, wurde das Modell anderswo entladen,
    /// etwa in ComfyUI; das meldet es nicht.
    const OHNE_MODELL_MIB: f64 = 2_000.0;
    let (name, rechnet) = sperren(&COMFY_MODELL).clone()?;
    let leer = speicher.gpu_gesamt > 0.0 && speicher.gpu_belegt < OHNE_MODELL_MIB;
    (rechnet || (comfy_haelt_speicher() && !leer)).then_some((name, rechnet))
}

/// Auf Knopfdruck: ComfyUI gibt seinen Grafikspeicher ab
pub fn comfy_entladen() {
    comfy_beobachten();
    *sperren(&LETZTES_BILD) = None;
    comfy::freigeben();
}

/// Vor dem Start eines Sprachmodells: ComfyUI soll Platz machen, ausser es rechnet gerade
pub fn comfy_raeumen(z: &Geteilt) {
    if comfy_beobachten() || sperren(&LETZTES_BILD).take().is_none() {
        return;
    }
    comfy::freigeben();
    z.log("ComfyUI gibt für das Sprachmodell den Grafikspeicher frei", Art::Info);
}

/// Haelt ComfyUI noch Modelle, die ein Start wegraeumen wuerde?
pub fn comfy_haelt_speicher() -> bool {
    sperren(&LETZTES_BILD).is_some()
}

/// Nach der Ruhezeit den Grafikspeicher zurueckholen, den ComfyUI seit dem letzten Bild haelt
fn comfy_ruhezeit(z: &Geteilt) {
    if comfy_beobachten() {
        return;
    }
    let minuten = konfig::einstellungen_laden().comfy_entladen_nach_min as u64;
    let faellig = sperren(&LETZTES_BILD).is_some_and(|t| minuten > 0 && t.elapsed().as_secs() >= minuten * 60);
    if !faellig {
        return;
    }
    let Some(_ruhe) = ruhe() else { return };
    *sperren(&LETZTES_BILD) = None;
    comfy::freigeben();
    z.log(format!("ComfyUI gibt den Grafikspeicher frei ({minuten} min ohne Bild)"), Art::Info);
}

/// Vor jedem Wechsel (mit gehaltener GPU-Sperre): erlaubt? Dann laufende Antworten zu Ende schreiben lassen.
fn wechsel_vorbereiten(wofuer: &str, z: &Geteilt) -> Result<(), Absage> {
    let erlaubt = || {
        if auto_laden() {
            return Ok(());
        }
        // 400 statt 503: Programme versuchen es sonst immer wieder
        Err((400, format!("{wofuer}: automatisches Laden ist in Llama Control ausgeschaltet.")))
    };
    erlaubt()?;
    let n = ANTWORTEN.zahl();
    if n == 0 {
        return Ok(());
    }
    z.log(format!("Weiche: {wofuer} wartet auf {n} laufende Antwort(en)"), Art::Info);
    if !ANTWORTEN.abwarten(WARTEN_AUF_ANTWORTEN) {
        return Err((503, format!("{wofuer}: das geladene Modell ist seit 20 Minuten beschäftigt.")));
    }
    erlaubt() // kann inzwischen ausgeschaltet worden sein
}

// ---------------------------------------------------------------- Server

pub fn starten(port: u16, z: Geteilt, kern: Steuerung) -> Result<(), String> {
    let zr = z.clone();
    netz::server("weiche", port, move |anfrage| {
        let (z, kern) = (z.clone(), kern.clone());
        // jede Anfrage eigener Thread: Antworten koennen minutenlang streamen
        let thread = std::thread::Builder::new().name("weiche-anfrage".into());
        let _ = thread.spawn(move || behandeln(anfrage, &z, &kern));
    })?;
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_secs(30));
            comfy_ruhezeit(&zr);
        }
    });
    Ok(())
}

fn behandeln(mut anfrage: tiny_http::Request, z: &Geteilt, kern: &Steuerung) {
    let pfad = anfrage.url().split('?').next().unwrap_or("").trim_end_matches('/').to_string();
    let ohne_v1 = pfad.strip_prefix("/v1").unwrap_or(&pfad);
    let antwort = match (anfrage.method().as_str(), ohne_v1) {
        ("GET", "" | "/health") => Ok(json!({"status": "ok"})),
        ("GET", "/models") => Ok(modellliste()),
        ("POST", "/chat/completions" | "/completions") => {
            let (rumpf, wert) = netz::rumpf(&mut anfrage);
            match sprachmodell_bereit(&wert, z, kern) {
                // `_laufend` haelt das Modell geladen, bis die Antwort ganz durchgereicht ist
                Ok(_laufend) => return weiterreichen(anfrage, z.lesen().port, &format!("/v1{ohne_v1}"), &rumpf),
                Err(absage) => Err(absage),
            }
        }
        ("POST", "/embeddings") => return hilfsmodell(anfrage, Aufgabe::Embedding, z),
        ("POST", "/rerank" | "/reranking") => return hilfsmodell(anfrage, Aufgabe::Reranker, z),
        ("POST", "/images/generations") => bild_erzeugen(&netz::rumpf(&mut anfrage).1, z, kern),
        ("POST", "/nutzung") => verbrauch_eintragen(&mut anfrage),
        _ => Err((404, "Unbekannter Pfad.".into())),
    };
    match antwort {
        Ok(wert) => netz::antworten(anfrage, 200, wert.to_string()),
        Err((code, text)) => fehler(anfrage, code, &text),
    }
}

/// Laeuft auf der CPU und braucht deshalb keine Ruecksicht auf das Sprachmodell zu nehmen
fn hilfsmodell(mut anfrage: tiny_http::Request, aufgabe: Aufgabe, z: &Geteilt) {
    let (rumpf, wert) = netz::rumpf(&mut anfrage);
    match hilfsmodelle::sicherstellen(aufgabe, ohne_vorsatz(felder::text(&wert, "model")), z) {
        Ok(port) => weiterreichen(anfrage, port, aufgabe.pfad(), &rumpf),
        Err((code, text)) => fehler(anfrage, code, &text),
    }
}

fn fehler(anfrage: tiny_http::Request, code: u16, text: &str) {
    netz::antworten(anfrage, code, json!({"error": {"message": text, "type": "llama_control", "code": code}}).to_string());
}

fn verbrauch_eintragen(anfrage: &mut tiny_http::Request) -> Result<Value, Absage> {
    let erlaubt = anfrage.headers().iter().any(|h| h.field.equiv(MELDE_KOPF) && h.value.as_str() == MELDE_SCHLUESSEL.as_str());
    if !erlaubt {
        return Err((403, "Nur für LiteLLM.".into()));
    }
    nutzung::eintragen(&netz::rumpf(anfrage).1);
    Ok(json!({"ok": true}))
}

fn modellliste() -> Value {
    let lokale = konfig::modelle_laden().modelle;
    let sprachmodelle = lokale.iter().filter(|m| m.vorhanden()).map(|m| {
        let f = analyse::faehigkeiten(m);
        let kontext = konfig::kontext_beim_start(m);
        json!({
            "id": m.id, "object": "model", "owned_by": "llama-control", "name": m.anzeige(),
            "context_length": kontext, "max_model_len": kontext,
            "capabilities": {"tools": f.werkzeuge, "reasoning": f.denken, "vision": m.mmproj.is_some()},
        })
    });
    let bilder = comfy::angebotene_modelle();
    let bildmodelle = bilder
        .iter()
        .map(|b| json!({"id": b.id, "object": "model", "owned_by": "llama-control", "name": b.name, "mode": "image_generation"}));
    let hilfsmodelle = hilfsmodelle::alle();
    let hilfsmodelle = hilfsmodelle.iter().map(|m| {
        let art = if m.aufgabe == Aufgabe::Embedding { "embedding" } else { "rerank" };
        json!({"id": m.id, "object": "model", "owned_by": "llama-control", "name": m.id, "mode": art})
    });
    json!({"object": "list", "data": sprachmodelle.chain(bildmodelle).chain(hilfsmodelle).collect::<Vec<_>>()})
}

/// „lokal/qwen4“ und „qwen4“ meinen dasselbe
fn ohne_vorsatz(name: &str) -> &str {
    name.rsplit('/').next().unwrap_or(name)
}

// ---------------------------------------------------------------- Sprachmodelle

/// Wartet, bis das verlangte Modell im llama-server bereit ist; laedt es bei Bedarf.
/// Die Antwort gilt ab hier als laufend, noch bevor die GPU-Sperre frei wird: kein Wechsel kommt dazwischen.
fn sprachmodell_bereit(anfrage: &Value, z: &Geteilt, kern: &Steuerung) -> Result<Laufend<'static>, Absage> {
    let Some(name) = anfrage.get("model").and_then(Value::as_str) else {
        return Err((400, "Feld `model` fehlt.".into()));
    };
    let id = ohne_vorsatz(name);
    let modell = konfig::modell_finden(id).map_err(|_| (404, format!("Unbekanntes Modell `{id}`.")))?;
    let _sperre = sperren(&GPU_SPERRE);
    let jetzt = z.lesen();
    if !(jetzt.laeuft && jetzt.modell_id.as_deref() == Some(id)) {
        wechsel_vorbereiten(&format!("Laden von {}", modell.anzeige()), z)?;
        z.log(format!("Weiche: lade {id} für eine Anfrage"), Art::Info);
        let wechsel = Befehl::Wechsel { modell: id.to_string(), profil: None };
        kern.ausfuehren(wechsel, Duration::from_secs(120)).map_err(|m| (503, format!("Laden von `{id}` fehlgeschlagen: {m}")))?;
    }
    let beginn = Instant::now();
    while beginn.elapsed() < Duration::from_secs(600) {
        let jetzt = z.lesen();
        if jetzt.laeuft && jetzt.bereit && jetzt.modell_id.as_deref() == Some(id) {
            return Ok(ANTWORTEN.beginnen());
        }
        if !jetzt.laeuft {
            return Err((503, format!("`{id}` ist beim Laden beendet worden (siehe Protokoll).")));
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    Err((503, format!("`{id}` wurde in 10 Minuten nicht bereit.")))
}

/// Reicht die Anfrage an den llama-server weiter und streamt die Antwort Stueck fuer Stueck zurueck.
fn weiterreichen(anfrage: tiny_http::Request, port: u16, pfad: &str, rumpf: &[u8]) {
    // ohne Gesamtgrenze: lange Antworten brauchen ihre Zeit
    let agent: ureq::Agent =
        ureq::Agent::config_builder().http_status_as_error(false).timeout_connect(Some(Duration::from_secs(10))).build().into();
    let antwort = match agent.post(&format!("http://127.0.0.1:{port}{pfad}")).header("Content-Type", "application/json").send(rumpf) {
        Ok(a) => a,
        Err(e) => return fehler(anfrage, 502, &format!("llama-server nicht erreichbar: {e}")),
    };
    let code = antwort.status().as_u16();
    let art = antwort.headers().get("content-type").and_then(|h| h.to_str().ok()).unwrap_or("application/json");
    let kopf = format!(
        "HTTP/1.1 {code} {}\r\nContent-Type: {art}\r\nCache-Control: no-cache\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n",
        if code < 400 { "OK" } else { "Error" }
    );
    // eigener Ausgang statt tiny_http-Antwort: tiny_http puffert Chunks bis 8 KB, das bremst das Streaming.
    // Ein Fehler heisst, dass die Gegenstelle abgebrochen hat.
    let _ = durchreichen(antwort.into_body().into_reader(), anfrage.into_writer(), &kopf);
}

/// Schreibt alles Gelesene sofort weiter, in Stuecken nach „Transfer-Encoding: chunked“
fn durchreichen(mut leser: impl Read, mut aus: impl Write, kopf: &str) -> std::io::Result<()> {
    aus.write_all(kopf.as_bytes())?;
    let mut puffer = vec![0u8; 16 * 1024];
    while let Ok(n @ 1..) = leser.read(&mut puffer) {
        write!(aus, "{n:x}\r\n")?;
        aus.write_all(&puffer[..n])?;
        aus.write_all(b"\r\n")?;
        aus.flush()?;
    }
    aus.write_all(b"0\r\n\r\n")?;
    aus.flush()
}

// ---------------------------------------------------------------- Bilder

fn bild_erzeugen(anfrage: &Value, z: &Geteilt, kern: &Steuerung) -> Result<Value, Absage> {
    let b = comfy::einstellungen_laden();
    let id = ohne_vorsatz(felder::text(anfrage, "model"));
    // Das Bildwerkzeug laeuft in llama-server selbst: den darf hier niemand beenden
    let im_chat = felder::ja(anfrage, "im_chat");
    let wahl = konfig::einstellungen_laden().bilder_chat_modell;
    let id = if im_chat && b.bildmodelle.iter().any(|m| m.id == wahl) { wahl.as_str() } else { id };
    let passt = |m: &&BildModell| id.is_empty() || m.id == id || ohne_vorsatz(&litellm::name_bild(m)) == id;
    let m = b.bildmodelle.iter().find(passt).ok_or_else(|| (404, format!("Unbekanntes Bildmodell `{id}`.")))?;
    let auftrag = auftrag_lesen(anfrage, m)?;

    let _sperre = sperren(&GPU_SPERRE);
    if im_chat {
        platz_abwarten(z)?;
    } else {
        wechsel_vorbereiten(&format!("Bild mit {}", m.name), z)?;
    }
    if z.lesen().laeuft && !im_chat {
        z.log("Weiche: Sprachmodell wird für ein Bild entladen", Art::Info);
        let entladen = kern.ausfuehren(Befehl::Stopp, Duration::from_secs(60));
        entladen.map_err(|m| (503, format!("Sprachmodell lässt sich nicht entladen: {m}")))?;
    }
    *sperren(&LETZTES_BILD) = Some(Instant::now());
    let daten = comfy::sicherstellen(&b, z).and_then(|()| comfy::rechnen(&b, m, &auftrag, z)).map_err(|e| (500, e));
    if im_chat {
        comfy_raeumen(z); // das Sprachmodell will gleich weiterreden
    } else {
        *sperren(&LETZTES_BILD) = Some(Instant::now());
    }
    let daten = daten?;
    Ok(json!({"created": zeit::unixzeit().as_secs(), "data": daten}))
}

/// So viel Grafikspeicher braucht ein Bildmodell mit Text-Encoder und Rechenpuffer etwa
pub const BILD_PLATZ_MIB: f64 = 10_000.0;

/// Wartet, bis neben dem Chat genug Grafikspeicher frei ist: Das Sprachmodell schlaeft nach einer Pause von selbst ein.
/// Andere Programme werden nie verdraengt.
fn platz_abwarten(z: &Geteilt) -> Result<(), Absage> {
    let beginn = Instant::now();
    loop {
        let s = Speicher::jetzt();
        if s.gpu_gesamt == 0.0 || s.gpu_frei >= BILD_PLATZ_MIB {
            return Ok(());
        }
        if beginn.elapsed() > Duration::from_secs(startbefehl::SCHLAF_NACH_S + 45) {
            let text = "Auf der Grafikkarte sind nur {} GB frei, für ein Bild braucht es etwa {}. Benutzt gerade ein anderes Programm die Grafikkarte?";
            let text = text.replacen("{}", &speicher::gb(s.gpu_frei), 1).replacen("{}", &speicher::gb(BILD_PLATZ_MIB), 1);
            z.log(format!("Bild im Chat: {text}"), Art::Warn);
            return Err((503, text));
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

/// Prompt, Groesse, Anzahl und Seed aus der Anfrage; was fehlt, kommt vom Bildmodell
fn auftrag_lesen(anfrage: &Value, m: &BildModell) -> Result<Auftrag, Absage> {
    let mut prompt = felder::text(anfrage, "prompt").trim().to_string();
    if prompt.is_empty() {
        return Err((400, "Feld `prompt` fehlt.".into()));
    }
    let schon_drin = prompt.to_lowercase().contains(&m.vorspann.trim().trim_end_matches(',').to_lowercase());
    if !schon_drin {
        prompt = format!("{}{prompt}", m.vorspann);
    }
    let pixel = |t: &str| t.trim().parse::<u32>().ok().map(|p| p.clamp(256, 2048) / 16 * 16);
    let groesse = felder::text(anfrage, "size").split_once('x').and_then(|(b, h)| Some((pixel(b)?, pixel(h)?)));
    let (breite, hoehe) = groesse.unwrap_or((m.breite, m.hoehe));
    let zufall = || zeit::unixzeit().as_nanos() as u64 % 1_000_000_000_000;
    Ok(Auftrag {
        prompt,
        breite,
        hoehe,
        anzahl: felder::zahl(anfrage, "n").unwrap_or(1).clamp(1, 4) as u32,
        seed: felder::zahl(anfrage, "seed").unwrap_or_else(zufall),
    })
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

    #[test]
    fn bildauftrag_aus_der_anfrage() {
        let m = BildModell { breite: 1024, hoehe: 768, vorspann: "stil, ".into(), ..Default::default() };
        let a = auftrag_lesen(&json!({"prompt": " Katze ", "size": "777 x 9999", "n": 9, "seed": 7}), &m).unwrap();
        assert_eq!((a.prompt.as_str(), a.breite, a.hoehe, a.anzahl, a.seed), ("stil, Katze", 768, 2048, 4, 7));
        let a = auftrag_lesen(&json!({"prompt": "Katze im STIL", "size": "gross"}), &m).unwrap();
        assert_eq!((a.prompt.as_str(), a.breite, a.hoehe, a.anzahl), ("Katze im STIL", 1024, 768, 1));
        assert!(auftrag_lesen(&json!({"prompt": " "}), &m).is_err());
        let ohne = BildModell::default();
        assert_eq!(auftrag_lesen(&json!({"prompt": "x"}), &ohne).unwrap().prompt, "x");
    }

    #[test]
    fn antwort_in_stuecken() {
        let mut aus = Vec::new();
        durchreichen(&b"hallo"[..], &mut aus, "KOPF\r\n\r\n").unwrap();
        assert_eq!(aus, b"KOPF\r\n\r\n5\r\nhallo\r\n0\r\n\r\n");
    }
}
