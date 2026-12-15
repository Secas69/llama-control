//! LiteLLM als gemeinsamer Eingang fuer OpenCode & Co. Hier: seine Dateien, die Schluessel und der Dienst selbst.
//! Daneben `anbieter` (Cloud-Anbieter und Modellnamen), `konfiguration` (die erzeugte config.yaml) und
//! `installation` (Python, Version, Update).

mod anbieter;
mod installation;
mod konfiguration;

pub use anbieter::*;
pub use installation::*;
pub use konfiguration::konfiguration;

use crate::kern::{Art, Geteilt};
use crate::prozess::{Anlauf, Dienstprozess};
use crate::{konfig, system, threads, weiche};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

static PROZESS: Dienstprozess = Dienstprozess::neu();
/// von Hand gestoppt: Neu einlesen startet LiteLLM dann nicht wieder
static MANUELL_AUS: AtomicBool = AtomicBool::new(false);
/// Name des Schluessels, mit dem sich Programme bei LiteLLM anmelden
pub const MASTER_KEY: &str = "LITELLM_MASTER_KEY";

// ---------------------------------------------------------------- Dateien

/// Ordner von LiteLLM (venv, config.yaml, anbieter.json, .env)
pub fn ordner() -> PathBuf {
    konfig::litellm_ordner()
}

pub fn config_pfad() -> PathBuf {
    ordner().join("config.yaml")
}

pub fn env_pfad() -> PathBuf {
    ordner().join(".env")
}

pub fn log_pfad() -> PathBuf {
    konfig::log_pfad("litellm.log")
}

/// Schluessel fuer LiteLLM: KEY=WERT-Zeilen aus .env, darueber die aktuellen Windows-Benutzervariablen
/// (aus der Registry gelesen, damit ein neu eingetragener Schluessel ohne Neuanmeldung gilt)
pub fn umgebung() -> BTreeMap<String, String> {
    let mut env = env_datei();
    let namen = anbieter_laden().anbieter.into_iter().map(|a| a.schluessel_env);
    for n in namen.chain([MASTER_KEY.to_string()]) {
        if let Some(w) = system::benutzer_variable(&n) {
            env.insert(n, w);
        }
    }
    env
}

/// nur die .env-Datei
pub fn env_datei() -> BTreeMap<String, String> {
    std::fs::read_to_string(env_pfad())
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|z| !z.is_empty() && !z.starts_with('#'))
        .filter_map(|z| z.split_once('='))
        .map(|(k, v)| (k.trim().to_string(), v.trim().trim_matches('"').to_string()))
        .collect()
}

// ---------------------------------------------------------------- Dienst

/// PID des laufenden LiteLLM
pub fn pid() -> Option<u32> {
    PROZESS.pid()
}

/// Konfiguration schreiben und LiteLLM (neu) starten, wenn sie sich geaendert hat oder es nicht laeuft
pub fn aktualisieren(z: &Geteilt) {
    starten(z, false);
}

/// Wie `aktualisieren`, ohne darauf zu warten
pub fn aktualisieren_im_hintergrund(z: &Geteilt) {
    let z = z.clone();
    std::thread::spawn(move || aktualisieren(&z));
}

/// Von Hand starten oder neu starten (auch ohne Aenderung)
pub fn neu_starten(z: &Geteilt) {
    MANUELL_AUS.store(false, Ordering::Relaxed);
    starten(z, true);
}

/// Von Hand anhalten: bleibt aus, bis jemand startet
pub fn anhalten(z: &Geteilt) {
    MANUELL_AUS.store(true, Ordering::Relaxed);
    stoppen();
    z.log("LiteLLM angehalten", Art::Info);
}

pub fn stoppen() {
    PROZESS.beenden();
}

fn starten(z: &Geteilt, erzwingen: bool) {
    /// nur ein Neustart zur selben Zeit
    static STARTET: Mutex<()> = Mutex::new(());
    let _sperre = threads::sperren(&STARTET);
    let e = konfig::einstellungen_laden();
    if !erzwingen && !e.litellm && pid().is_none() {
        return;
    }
    if !eingerichtet() {
        return z.log(format!("LiteLLM fehlt in {}", ordner().display()), Art::Warn);
    }
    let (konf, hinweise) = konfiguration(e.weiche_port);
    for h in hinweise {
        z.log(format!("LiteLLM: {h}"), Art::Warn);
    }
    let neu = format!("{konf:#}");
    let geaendert = std::fs::read_to_string(config_pfad()).unwrap_or_default() != neu;
    if geaendert && let Err(f) = konfig::text_speichern(&config_pfad(), &neu) {
        return z.log(format!("LiteLLM-Konfiguration nicht geschrieben: {f}"), Art::Fehler);
    }
    let soll_laufen = !MANUELL_AUS.load(Ordering::Relaxed) && (geaendert || pid().is_none());
    if !erzwingen && !soll_laufen {
        return;
    }
    stoppen();
    if let Some(wer) = port_belegt(e.litellm_port) {
        return z.log(format!("LiteLLM startet nicht: Port {} ist von {wer} belegt.", e.litellm_port), Art::Fehler);
    }
    let mut befehl = programm();
    befehl
        .arg("--config")
        .arg(config_pfad())
        .args(["--host", "127.0.0.1", "--port", &e.litellm_port.to_string()])
        .current_dir(ordner())
        .env("LITELLM_LOG", "WARNING")
        .env("GENERIC_LOGGER_ENDPOINT", format!("http://127.0.0.1:{}/nutzung", e.weiche_port))
        .env("GENERIC_LOGGER_HEADERS", format!("{}={}", weiche::MELDE_KOPF, *weiche::MELDE_SCHLUESSEL))
        .envs(umgebung());
    match PROZESS.starten(&mut befehl, &log_pfad(), "LiteLLM-Start") {
        Ok(pid) => anlauf_melden(z, pid, e.litellm_port, konf["model_list"].as_array().map_or(0, Vec::len)),
        Err(f) => z.log(format!("LiteLLM startet nicht: {f}"), Art::Fehler),
    }
}

/// Sagt im Protokoll, ob der Start geklappt hat, sobald es feststeht
fn anlauf_melden(z: &Geteilt, pid: u32, port: u16, modelle: usize) {
    let z = z.clone();
    std::thread::spawn(move || {
        let anlauf = PROZESS.abwarten(pid, Duration::from_secs(120), || system::port_pid(port).is_some());
        let (text, art) = match anlauf {
            Anlauf::Bereit => (format!("LiteLLM läuft auf Port {port} ({modelle} Modelle)"), Art::Info),
            Anlauf::Beendet(ende) => {
                let code = ende.code().unwrap_or(-1);
                (format!("LiteLLM hat sich beim Start beendet (Code {code}). Grund siehe Reiter LiteLLM, „Protokoll“."), Art::Fehler)
            }
            Anlauf::Zeitablauf => (format!("LiteLLM antwortet nach zwei Minuten noch nicht auf Port {port}."), Art::Warn),
            Anlauf::Ueberholt => return,
        };
        z.log(text, art);
    });
}

/// Wer den Port nach kurzer Wartezeit noch belegt (ein eben beendetes LiteLLM braucht einen Moment)
fn port_belegt(port: u16) -> Option<String> {
    for _ in 0..6 {
        system::port_pid(port)?;
        std::thread::sleep(Duration::from_millis(500));
    }
    let pid = system::port_pid(port)?;
    Some(format!("{} (PID {pid})", system::prozess_name(pid).unwrap_or_else(|| "einem anderen Programm".into())))
}
