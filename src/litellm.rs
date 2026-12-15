//! LiteLLM als gemeinsamer Eingang fuer OpenCode & Co.:
//! schreibt litellm\config.yaml im Datenordner (lokale Modelle ueber die Weiche, Bildmodelle, weitere Anbieter aus
//! anbieter.json) und startet/stoppt den LiteLLM-Proxy; sichtbar gesteuert in der Ansicht „Dienste“.

use crate::comfy::{self, BildModell};
use crate::kern::{Art, Geteilt};
use crate::prozess::{self, Dienstprozess};
use crate::vorgang::Vorgang;
use crate::{konfig, laden, netz, system, weiche};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

static PROZESS: Dienstprozess = Dienstprozess::neu();
pub const MASTER_KEY: &str = "LITELLM_MASTER_KEY";
/// Was ein Anbieter ueber ein Modell meldet (model_info-Felder von LiteLLM)
pub type Angaben = BTreeMap<String, Value>;
type Gemeldet = BTreeMap<String, BTreeMap<String, Angaben>>;
/// zuletzt gemeldete Modelle: Anbieter -> Modell-id -> Angaben. Liegt auch auf der Platte, damit die
/// Modelle nicht verschwinden, wenn ein Anbieter beim Start gerade nicht antwortet.
static GEMELDET: LazyLock<Mutex<Gemeldet>> = LazyLock::new(|| Mutex::new(konfig::json_laden(&gemeldet_pfad()).unwrap_or_default()));
/// von Hand gestoppt: Neu einlesen startet LiteLLM dann nicht wieder
static MANUELL_AUS: AtomicBool = AtomicBool::new(false);
/// nur ein Neustart zur selben Zeit
static AKTUALISIEREN: Mutex<()> = Mutex::new(());
/// Diese .pth-Dateien bringen setuptools und pywin32 mit; jede andere ist verdaechtig
/// (die verseuchten LiteLLM-Versionen vom Maerz 2026 legten eine .pth ab, die bei jedem Python-Start lief)
const PTH_ERLAUBT: &[&str] = &["distutils-precedence.pth", "pywin32.pth"];

/// Weitere Anbieter hinter LiteLLM (anbieter.json im LiteLLM-Ordner)
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Anbieter {
    pub name: String,
    pub base_url: String,
    /// Name der Umgebungsvariable mit dem Schluessel (Wert steht in .env)
    pub schluessel_env: String,
    /// Modelle beim Erzeugen der Konfiguration von <base_url>/models holen
    pub modelle_holen: bool,
    /// Vorgaben fuer alle Modelle dieses Anbieters (model_info-Felder von LiteLLM)
    pub standard: BTreeMap<String, Value>,
    /// je Modell-id: zusaetzliche/abweichende model_info-Felder; {"aus": true} laesst es weg
    pub modelle: BTreeMap<String, BTreeMap<String, Value>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct AnbieterDatei {
    pub anbieter: Vec<Anbieter>,
}

/// Ordner von LiteLLM (venv, config.yaml, anbieter.json, .env)
pub fn ordner() -> PathBuf {
    konfig::litellm_ordner()
}

pub fn log_pfad() -> PathBuf {
    konfig::log_pfad("litellm.log")
}

/// Schluessel fuer LiteLLM: KEY=WERT-Zeilen aus .env, darueber die aktuellen Windows-Benutzervariablen
/// (aus der Registry gelesen, damit ein neu eingetragener Schluessel ohne Neuanmeldung gilt)
pub fn umgebung() -> BTreeMap<String, String> {
    let mut env = env_datei();
    let mut namen: Vec<String> = anbieter_laden().anbieter.iter().map(|a| a.schluessel_env.clone()).collect();
    namen.push(MASTER_KEY.into());
    for n in namen {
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

/// Arten, die LiteLLM kennt (model_info.mode) und ihre Anzeige
pub const ARTEN: &[(&str, &str)] = &[("chat", "Chat"), ("embedding", "Embedding"), ("image_generation", "Bild")];

/// Art am Namen erraten, solange niemand sie festgelegt hat
pub fn art_raten(id: &str) -> &'static str {
    let n = id.to_lowercase();
    if ["embed", "bge-", "/bge", "e5-", "gte-", "sentence-transformers", "mpnet", "minilm", "nomic-embed"].iter().any(|s| n.contains(s)) {
        "embedding"
    } else if ["image", "flux", "sdxl", "stable-diffusion", "dall-e", "imagen"].iter().any(|s| n.contains(s)) {
        "image_generation"
    } else {
        "chat"
    }
}

/// Wirksame model_info eines Anbieter-Modells: Vorgaben, dann Angaben des Anbieters, dann eigene Werte
pub fn modell_info(a: &Anbieter, id: &str) -> serde_json::Map<String, Value> {
    info_mischen(a, id, &angaben(&a.name, id))
}

fn info_mischen(a: &Anbieter, id: &str, gemeldet: &Angaben) -> serde_json::Map<String, Value> {
    let mut info: serde_json::Map<String, Value> = a.standard.clone().into_iter().collect();
    info.extend(gemeldet.clone());
    if let Some(eigen) = a.modelle.get(id) {
        info.extend(eigen.clone());
    }
    info.entry("mode").or_insert(json!(art_raten(id)));
    if info.get("mode").and_then(|m| m.as_str()) != Some("chat") {
        // Werkzeuge/Denken gelten nur fuer Chat-Modelle
        for k in ["supports_function_calling", "supports_tool_choice", "supports_reasoning"] {
            info.remove(k);
        }
    }
    info
}

/// Chat-Modelle ohne brauchbare Ausgabegrenze bekommen ein Viertel des Kontexts, hoechstens 32K.
/// LiteLLM setzt sonst den ganzen Kontext ein, und Programme wie OpenCode ziehen das vom Platz fuer die Eingabe ab.
fn ausgabe_begrenzen(info: &mut serde_json::Map<String, Value>) {
    if info.get("mode").and_then(|m| m.as_str()) == Some("chat")
        && !info.contains_key("max_output_tokens")
        && let Some(kontext) = info.get("max_input_tokens").and_then(|k| k.as_u64())
    {
        info.insert("max_output_tokens".into(), json!((kontext / 4).min(32_768)));
    }
}

/// Kleinbuchstaben, Ziffern, Punkt; alles andere wird zu „-“
pub fn kurzname(s: &str) -> String {
    let mut aus = String::new();
    for c in s.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() || c == '.' {
            aus.push(c);
        } else if !aus.ends_with('-') && !aus.is_empty() {
            aus.push('-');
        }
    }
    aus.trim_matches('-').to_string()
}

/// Name, unter dem ein lokales Modell in LiteLLM/OpenCode erscheint
pub fn name_lokal(m: &konfig::Modell) -> String {
    m.litellm_name.clone().filter(|n| !n.trim().is_empty()).unwrap_or_else(|| format!("lokal/{}", kurzname(m.anzeige())))
}

/// Name eines Anbieter-Modells in LiteLLM/OpenCode
pub fn name_anbieter(a: &Anbieter, id: &str) -> String {
    a.modelle
        .get(id)
        .and_then(|m| m.get("litellm_name"))
        .and_then(|v| v.as_str())
        .filter(|n| !n.trim().is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format!("{}/{}", kurzname(&a.name), kurzname(id.rsplit('/').next().unwrap_or(id))))
}

/// Name eines Bildmodells in LiteLLM/OpenCode
pub fn name_bild(b: &BildModell) -> String {
    if b.litellm_name.trim().is_empty() { format!("bild/{}", kurzname(&b.id)) } else { b.litellm_name.clone() }
}

/// ids der zuletzt gemeldeten Modelle eines Anbieters
pub fn gemeldete(name: &str) -> Vec<String> {
    GEMELDET.lock().unwrap().get(name).map(|m| m.keys().cloned().collect()).unwrap_or_default()
}

/// Was der Anbieter ueber dieses Modell gemeldet hat
pub fn angaben(name: &str, id: &str) -> Angaben {
    GEMELDET.lock().unwrap().get(name).and_then(|m| m.get(id)).cloned().unwrap_or_default()
}

pub fn anbieter_speichern(d: &AnbieterDatei) -> Result<(), String> {
    konfig::json_speichern(&anbieter_pfad(), d)
}

pub fn anbieter_laden() -> AnbieterDatei {
    konfig::json_laden(&anbieter_pfad()).unwrap_or_default()
}

fn modelle_holen(a: &Anbieter, env: &BTreeMap<String, String>) -> Result<BTreeMap<String, Angaben>, String> {
    let mut anfrage = netz::agent(Duration::from_secs(15)).get(&format!("{}/models", a.base_url.trim_end_matches('/')));
    if let Some(k) = env.get(&a.schluessel_env) {
        anfrage = anfrage.header("Authorization", &format!("Bearer {k}"));
    }
    let text = anfrage.call().map_err(|e| e.to_string())?.into_body().read_to_string().map_err(|e| e.to_string())?;
    let v: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    Ok(modelle_lesen(&v))
}

/// Modelle aus einer /models-Antwort, mit Kontext und Art, soweit genannt
fn modelle_lesen(antwort: &Value) -> BTreeMap<String, Angaben> {
    let liste = antwort.get("data").and_then(|d| d.as_array()).map_or(&[][..], Vec::as_slice);
    liste
        .iter()
        .filter_map(|m| {
            let zahl = |felder: &[&str]| felder.iter().find_map(|f| m.get(*f)?.as_u64()).filter(|z| *z > 0);
            let mut a = Angaben::new();
            // LiteLLM, vLLM, OpenRouter, Groq, LM Studio nennen dasselbe verschieden
            let kontext = zahl(&["max_input_tokens", "max_model_len", "context_length", "context_window", "max_context_length"]);
            if let Some(k) = kontext {
                a.insert("max_input_tokens".into(), json!(k));
            }
            // Viele melden hier den ganzen Kontext; das ist keine brauchbare Grenze (siehe ausgabe_begrenzen)
            if let Some(aus) = zahl(&["max_output_tokens"]).filter(|aus| kontext.is_some_and(|k| *aus < k)) {
                a.insert("max_output_tokens".into(), json!(aus));
            }
            if let Some(art) = m.get("mode").and_then(|x| x.as_str()).filter(|x| ARTEN.iter().any(|(art, _)| art == x)) {
                a.insert("mode".into(), json!(art));
            }
            Some((m.get("id")?.as_str()?.to_string(), a))
        })
        .collect()
}

/// Erzeugt die LiteLLM-Konfiguration (JSON ist gueltiges YAML) und eine Liste von Hinweisen.
pub fn konfiguration(weiche_port: u16) -> (Value, Vec<String>) {
    let mut hinweise = Vec::new();
    let weiche = format!("http://127.0.0.1:{weiche_port}/v1");
    let mut liste = Vec::new();
    for m in konfig::modelle_laden().modelle {
        if !Path::new(&m.datei).exists() || m.litellm == Some(false) {
            continue;
        }
        let f = weiche::faehigkeiten(&m);
        let kontext = konfig::kontext_beim_start(&m);
        liste.push(json!({
            "model_name": name_lokal(&m),
            "litellm_params": {"model": format!("hosted_vllm/{}", m.id), "api_base": weiche, "api_key": "lokal",
                                "timeout": 1800, "stream_timeout": 1800},
            "model_info": {"mode": "chat", "max_input_tokens": kontext, "max_output_tokens": (kontext / 4).min(8192),
                           "supports_function_calling": f.werkzeuge, "supports_tool_choice": f.werkzeuge,
                           "supports_vision": m.mmproj.is_some(), "supports_reasoning": f.denken,
                           "input_cost_per_token": 0, "output_cost_per_token": 0,
                           "description": m.anzeige()},
        }));
    }
    for b in comfy::angebotene_modelle() {
        liste.push(json!({
            "model_name": name_bild(&b),
            "litellm_params": {"model": format!("openai/{}", b.id), "api_base": weiche, "api_key": "lokal", "timeout": 1800},
            "model_info": {"mode": "image_generation", "description": b.name},
        }));
    }
    let env = umgebung();
    for a in anbieter_laden().anbieter {
        let mut ids: Vec<String> = a.modelle.keys().cloned().collect();
        if a.modelle_holen {
            match modelle_holen(&a, &env) {
                Ok(neu) => {
                    let mut alle = GEMELDET.lock().unwrap();
                    if alle.get(&a.name) != Some(&neu) {
                        alle.insert(a.name.clone(), neu);
                        let _ = konfig::json_speichern(&gemeldet_pfad(), &*alle);
                    }
                }
                Err(e) => hinweise.push(format!("{}: Modellliste nicht abrufbar ({e}); die zuletzt bekannte gilt weiter", a.name)),
            }
            ids.extend(gemeldete(&a.name).into_iter().filter(|id| !a.modelle.contains_key(id)));
        }
        ids.sort_by_key(|s| s.to_lowercase());
        for id in ids {
            let mut info = modell_info(&a, &id);
            if info.remove("aus").and_then(|v| v.as_bool()) == Some(true) {
                continue;
            }
            info.remove("litellm_name");
            ausgabe_begrenzen(&mut info);
            info.entry("description").or_insert(json!(format!("{id} ({})", a.name)));
            // ohne Schluessel irgendeinen Wert mitgeben: LiteLLM sucht sonst nach OPENAI_API_KEY
            let schluessel = if a.schluessel_env.is_empty() { "ohne".into() } else { format!("os.environ/{}", a.schluessel_env) };
            liste.push(json!({
                "model_name": name_anbieter(&a, &id),
                "litellm_params": {"model": format!("openai/{id}"), "api_base": a.base_url, "api_key": schluessel, "timeout": 1800},
                "model_info": info,
            }));
        }
    }
    (
        json!({
            "model_list": liste,
            "litellm_settings": {
                "drop_params": true, "num_retries": 0, "request_timeout": 1800,
                // meldet nach jeder Anfrage die Tokenzahlen an die Weiche (siehe nutzung), ohne die Texte
                "callbacks": ["generic_api"], "turn_off_message_logging": true,
            },
        }),
        hinweise,
    )
}

/// Konfiguration schreiben und LiteLLM (neu) starten, wenn sie sich geaendert hat oder es nicht laeuft.
pub fn aktualisieren(z: &Geteilt) {
    aktualisieren_mit(z, false);
}

/// Von Hand starten oder neu starten (auch ohne Aenderung)
pub fn neu_starten(z: &Geteilt) {
    MANUELL_AUS.store(false, Ordering::Relaxed);
    aktualisieren_mit(z, true);
}

/// Von Hand anhalten: bleibt aus, bis jemand startet
pub fn anhalten(z: &Geteilt) {
    MANUELL_AUS.store(true, Ordering::Relaxed);
    stoppen();
    z.lock().unwrap().log("LiteLLM angehalten", Art::Info);
}

/// PID des laufenden LiteLLM
pub fn pid() -> Option<u32> {
    PROZESS.pid()
}

pub fn stoppen() {
    PROZESS.beenden();
}

pub fn config_pfad() -> PathBuf {
    ordner().join("config.yaml")
}

fn anbieter_pfad() -> PathBuf {
    ordner().join("anbieter.json")
}

fn gemeldet_pfad() -> PathBuf {
    ordner().join("gemeldet.json")
}

pub fn env_pfad() -> PathBuf {
    ordner().join(".env")
}

fn venv_programm(name: &str) -> PathBuf {
    ordner().join("venv").join("Scripts").join(name)
}

/// Ruft LiteLLM ueber das Python des venv auf. litellm.exe geht nicht: darin steht der Pfad von der
/// Installation fest, nach dem Verschieben des Ordners startet sie nicht mehr.
const STARTER: &str = "import sys; from importlib.metadata import entry_points; sys.argv[0] = 'litellm'; \
     sys.exit(next(iter(entry_points(group='console_scripts', name='litellm'))).load()())";

/// Python des venv. Hat Llama Control es installiert, liegt das eigentliche Python mit im LiteLLM-Ordner, und
/// Scripts\python.exe kennt nur dessen alten Pfad. Deshalb wird es direkt aufgerufen; welches venv gilt,
/// sagt ihm `__PYVENV_LAUNCHER__`, wie es auch der Starter macht.
fn venv_python(ordner: &Path) -> Command {
    let starter = ordner.join("venv").join("Scripts").join("python.exe");
    let cfg = ordner.join("venv").join("pyvenv.cfg");
    let text = std::fs::read_to_string(&cfg).unwrap_or_default();
    let home = text.lines().find_map(|z| z.strip_prefix("home = ")).unwrap_or("").trim();
    if home.is_empty() {
        return system::befehl(starter);
    }
    if Path::new(home).join("python.exe").is_file() {
        let mitgeliefert = Path::new(home).starts_with(ordner.join("python"));
        return if mitgeliefert { mit_launcher(Path::new(home), &starter) } else { system::befehl(starter) };
    }
    let eigene = std::fs::read_dir(ordner.join("python")).into_iter().flatten().flatten().map(|e| e.path());
    let Some(neu) = eigene.filter(|p| p.join("python.exe").is_file()).max() else {
        return system::befehl(starter);
    };
    // die Standardbibliothek sucht Python ueber diese Zeile
    let _ = konfig::text_speichern(&cfg, &text.replace(home, &neu.to_string_lossy()));
    mit_launcher(&neu, &starter)
}

fn mit_launcher(python: &Path, starter: &Path) -> Command {
    let mut b = system::befehl(python.join("python.exe"));
    b.env("__PYVENV_LAUNCHER__", starter);
    b
}

/// Wartet, bis LiteLLM antwortet, und meldet es, wenn es sich stattdessen beendet
fn start_ueberwachen(z: &Geteilt, gestartet: u32, port: u16, anzahl: usize) {
    let z = z.clone();
    std::thread::spawn(move || {
        for _ in 0..240 {
            std::thread::sleep(Duration::from_millis(500));
            if let Some(ende) = PROZESS.ende() {
                let code = ende.code().unwrap_or(-1);
                let text = format!("LiteLLM hat sich beim Start beendet (Code {code}). Grund siehe Reiter LiteLLM, „Protokoll“.");
                return z.lock().unwrap().log(text, Art::Fehler);
            }
            // gestoppt oder neu gestartet
            if pid() != Some(gestartet) {
                return;
            }
            if system::port_pid(port).is_some() {
                return z.lock().unwrap().log(format!("LiteLLM läuft auf Port {port} ({anzahl} Modelle)"), Art::Info);
            }
        }
        z.lock().unwrap().log(format!("LiteLLM antwortet nach zwei Minuten noch nicht auf Port {port}."), Art::Warn);
    });
}

fn aktualisieren_mit(z: &Geteilt, erzwingen: bool) {
    let _sperre = AKTUALISIEREN.lock().unwrap_or_else(|e| e.into_inner());
    let log = |text: String, art: Art| z.lock().unwrap().log(text, art);
    let e = konfig::einstellungen_laden();
    if !e.litellm && !erzwingen {
        return;
    }
    if !eingerichtet() {
        return log(format!("LiteLLM fehlt in {}", ordner().display()), Art::Warn);
    }
    let (konf, hinweise) = konfiguration(e.weiche_port);
    for h in hinweise {
        log(format!("LiteLLM: {h}"), Art::Warn);
    }
    let pfad = config_pfad();
    let neu = serde_json::to_string_pretty(&konf).unwrap_or_default();
    let geaendert = std::fs::read_to_string(&pfad).unwrap_or_default() != neu;
    if geaendert && let Err(f) = konfig::text_speichern(&pfad, &neu) {
        return log(format!("LiteLLM-Konfiguration nicht geschrieben: {f}"), Art::Fehler);
    }
    if !erzwingen && (MANUELL_AUS.load(Ordering::Relaxed) || (pid().is_some() && !geaendert)) {
        return;
    }
    stoppen();
    if let Some(wer) = port_belegt(e.litellm_port) {
        return log(format!("LiteLLM startet nicht: Port {} ist von {wer} belegt.", e.litellm_port), Art::Fehler);
    }
    let mut befehl = venv_python(&ordner());
    befehl
        .args(["-s", "-P", "-c", STARTER])
        .arg("--config")
        .arg(&pfad)
        .args(["--host", "127.0.0.1", "--port", &e.litellm_port.to_string()])
        .current_dir(ordner())
        .env("LITELLM_LOG", "WARNING")
        .env("GENERIC_LOGGER_ENDPOINT", format!("http://127.0.0.1:{}/nutzung", e.weiche_port))
        .env("GENERIC_LOGGER_HEADERS", format!("{}={}", weiche::MELDE_KOPF, *weiche::MELDE_SCHLUESSEL))
        .envs(umgebung());
    match PROZESS.starten(&mut befehl, &log_pfad(), "LiteLLM-Start") {
        Ok(pid) => start_ueberwachen(z, pid, e.litellm_port, konf["model_list"].as_array().map_or(0, Vec::len)),
        Err(f) => log(format!("LiteLLM startet nicht: {f}"), Art::Fehler),
    }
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

// ---------------------------------------------------------------- Version und Update

/// Ist LiteLLM in unserem venv installiert?
pub fn eingerichtet() -> bool {
    venv_programm("litellm.exe").exists()
}

/// Erstinstallation: eigenes Python und venv im LiteLLM-Ordner, empfohlene Version, Zugangsschluessel, Start.
/// Braucht kein Python auf dem PC; uv (astral-sh) laedt ein passendes und prueft es selbst.
pub fn einrichten(v: &Vorgang, z: &Geteilt) -> Result<String, String> {
    std::fs::create_dir_all(ordner()).map_err(|e| e.to_string())?;
    let uv = uv_bereitstellen(v)?;
    v.schritt("Python wird eingerichtet …");
    let aus = system::befehl(uv)
        .args(["venv", "--clear", "--seed", "--managed-python", "--python", "3.12"])
        .arg(ordner().join("venv"))
        .env("UV_PYTHON_INSTALL_DIR", ordner().join("python"))
        .env("UV_CACHE_DIR", ordner().join("uv").join("cache"))
        .env("UV_NO_PROGRESS", "1")
        .current_dir(ordner())
        .output()
        .map_err(|e| format!("uv startet nicht: {e}"))?;
    ausgabe_protokollieren("Python einrichten", &aus);
    if !aus.status.success() {
        return Err(format!("Python ließ sich nicht einrichten: {}", letzte_zeilen(&aus.stderr)));
    }
    let version = empfohlen(&versionen()?).ok_or("Keine empfohlene LiteLLM-Version gefunden.")?.nummer.clone();
    if !umgebung().contains_key(MASTER_KEY) {
        let alt = std::fs::read_to_string(env_pfad()).unwrap_or_default();
        konfig::text_speichern(&env_pfad(), &format!("{alt}{MASTER_KEY}=sk-{}\n", system::zufall_hex(24)))?;
    }
    v.schritt(format!("LiteLLM {version} wird installiert, das dauert einige Minuten …"));
    installieren(&version, z)?;
    if !eingerichtet() {
        return Err("LiteLLM ist nach der Installation nicht zu finden, siehe Protokoll.".into());
    }
    Ok(format!("LiteLLM {version} ist installiert. Der Zugangsschlüssel steht im Reiter „Schlüssel“."))
}

/// uv vom PC nehmen oder von GitHub laden
fn uv_bereitstellen(v: &Vorgang) -> Result<PathBuf, String> {
    let eigenes = ordner().join("uv").join("uv.exe");
    let pfade = std::env::var_os("PATH").unwrap_or_default();
    let vorhanden = std::env::split_paths(&pfade).map(|p| p.join("uv.exe")).chain([eigenes.clone()]).find(|p| p.is_file());
    if let Some(p) = vorhanden {
        return Ok(p);
    }
    v.schritt("uv wird geladen …");
    let release = laden::github("astral-sh/uv", "releases/latest")?;
    let name = "uv-x86_64-pc-windows-msvc.zip";
    let paket = laden::pakete(&release).into_iter().find(|p| p.name == name).ok_or("uv: kein Paket für Windows gefunden.")?;
    let ziel = ordner().join("uv");
    let zip = laden::holen(&paket, &ziel, &|g, t| v.fortschritt(g, t))?;
    laden::zip_entpacken(&zip, &ziel)?;
    let _ = std::fs::remove_file(zip);
    if eigenes.is_file() { Ok(eigenes) } else { Err("uv.exe fehlt im Paket.".into()) }
}

fn ausgabe_protokollieren(titel: &str, aus: &std::process::Output) {
    use std::io::Write;
    if let Ok(mut log) = prozess::log_oeffnen(&log_pfad()) {
        let _ = writeln!(log, "\n===== {} {titel} =====", system::uhrzeit());
        let _ = log.write_all(&aus.stdout);
        let _ = log.write_all(&aus.stderr);
    }
}

fn letzte_zeilen(ausgabe: &[u8]) -> String {
    let text = String::from_utf8_lossy(ausgabe);
    let zeilen: Vec<&str> = text.lines().filter(|z| !z.trim().is_empty()).collect();
    zeilen[zeilen.len().saturating_sub(3)..].join(" / ")
}

/// Python des venv, abgeschottet von Benutzerpaketen und Umgebungsvariablen
fn python(argumente: &[&str]) -> std::io::Result<std::process::Output> {
    venv_python(&ordner()).arg("-I").args(argumente).output()
}

pub fn version_installiert() -> Option<String> {
    let aus = python(&["-c", "import importlib.metadata as m; print(m.version('litellm'))"]).ok()?;
    let v = String::from_utf8_lossy(&aus.stdout).trim().to_string();
    (!v.is_empty()).then_some(v)
}

/// Eine Version auf PyPI
#[derive(Debug, Clone)]
pub struct Version {
    pub nummer: String,
    /// JJJJ-MM-TT
    pub datum: String,
    pub alter_tage: i64,
}

/// so lange muss eine Version auf PyPI liegen, bevor sie empfohlen wird
pub const MINDESTALTER_TAGE: i64 = 7;

/// Hoechste Version, die alt genug ist. Nicht die juengste: Nachbesserungen alter Reihen erscheinen oft spaeter.
pub fn empfohlen(liste: &[Version]) -> Option<&Version> {
    liste.iter().filter(|v| v.alter_tage >= MINDESTALTER_TAGE).max_by_key(|v| versions_schluessel(&v.nummer))
}

pub fn ist_neuer(a: &str, als: &str) -> bool {
    versions_schluessel(a) > versions_schluessel(als)
}

/// Stabile Versionen von PyPI, neueste zuerst
pub fn versionen() -> Result<Vec<Version>, String> {
    let text = netz::agent(Duration::from_secs(30))
        .get("https://pypi.org/pypi/litellm/json")
        .call()
        .map_err(|e| e.to_string())?
        .into_body()
        .with_config()
        .limit(64 * 1024 * 1024)
        .read_to_string()
        .map_err(|e| e.to_string())?;
    let v: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let heute = system::tage_seit_1970(&system::heute());
    let mut liste: Vec<Version> = v
        .get("releases")
        .and_then(|r| r.as_object())
        .map(|r| {
            r.iter()
                .filter(|(ver, _)| ver.chars().all(|c| c.is_ascii_digit() || c == '.'))
                .filter_map(|(ver, dateien)| {
                    let l = dateien.as_array()?;
                    if l.is_empty() || l.iter().all(|d| d.get("yanked").and_then(|y| y.as_bool()) == Some(true)) {
                        return None;
                    }
                    let datum = l.iter().filter_map(|d| d.get("upload_time").and_then(|u| u.as_str())).min()?.get(..10)?.to_string();
                    Some(Version { nummer: ver.clone(), alter_tage: heute - system::tage_seit_1970(&datum), datum })
                })
                .collect()
        })
        .unwrap_or_default();
    liste.sort_by_cached_key(|v| std::cmp::Reverse((v.datum.clone(), versions_schluessel(&v.nummer))));
    liste.truncate(40);
    Ok(liste)
}

fn versions_schluessel(v: &str) -> Vec<u64> {
    v.split('.').map(|t| t.parse().unwrap_or(0)).collect()
}

/// .pth-Dateien im venv, die nicht in der Erlaubnisliste stehen
pub fn verdaechtige_pth() -> Vec<String> {
    let sp = ordner().join("venv").join("Lib").join("site-packages");
    // legt uv in jedem venv an; nur mit genau diesem Inhalt harmlos
    let von_uv = |p: &Path| std::fs::read_to_string(p).is_ok_and(|t| t.trim() == "import _virtualenv");
    let pfade = std::fs::read_dir(sp).into_iter().flatten().flatten().map(|e| e.path());
    pfade
        .filter_map(|p| Some((p.file_name()?.to_string_lossy().into_owned(), p)))
        .filter(|(n, _)| n.to_lowercase().ends_with(".pth") && !PTH_ERLAUBT.contains(&n.as_str()))
        .filter(|(n, p)| !(n == "_virtualenv.pth" && von_uv(p)))
        .map(|(n, _)| n)
        .collect()
}

/// Installiert genau diese Version (pip im venv), prueft danach auf fremde .pth-Dateien und startet neu.
pub fn installieren(version: &str, z: &Geteilt) -> Result<String, String> {
    if !version.chars().all(|c| c.is_ascii_digit() || c == '.') {
        return Err("Ungültige Versionsnummer.".into());
    }
    let war_an = pid().is_some();
    stoppen();
    z.lock().unwrap().log(format!("LiteLLM {version} wird installiert …"), Art::Info);
    let paket = format!("litellm[proxy]=={version}");
    let aus = python(&["-m", "pip", "install", "--disable-pip-version-check", "--no-input", &paket]).map_err(|e| e.to_string())?;
    ausgabe_protokollieren(&format!("pip install {paket}"), &aus);
    if !aus.status.success() {
        return Err(format!("pip ist gescheitert: {}", letzte_zeilen(&aus.stderr)));
    }
    let fremd = verdaechtige_pth();
    if !fremd.is_empty() {
        MANUELL_AUS.store(true, Ordering::Relaxed);
        let m = format!("Unbekannte .pth-Datei(en) im venv: {} – LiteLLM bleibt aus. Bitte prüfen!", fremd.join(", "));
        z.lock().unwrap().log(&m, Art::Fehler);
        return Err(m);
    }
    let neu = version_installiert().unwrap_or_default();
    if war_an || !MANUELL_AUS.load(Ordering::Relaxed) {
        neu_starten(z);
    }
    z.lock().unwrap().log(format!("LiteLLM {neu} installiert"), Art::Ok);
    Ok(format!("LiteLLM {neu} installiert, keine fremden .pth-Dateien."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn namen_und_arten() {
        assert_eq!(kurzname("Qwen4 35B-A3B (IQ4_XS)"), "qwen4-35b-a3b-iq4-xs");
        assert_eq!(kurzname("DeepSeek-V4.1"), "deepseek-v4.1");
        assert_eq!(art_raten("BAAI/bge-m3"), "embedding");
        assert_eq!(art_raten("z-image-turbo"), "image_generation");
        assert_eq!(art_raten("glm-5.2"), "chat");
        let a = Anbieter { name: "Mein Anbieter".into(), ..Default::default() };
        assert_eq!(name_anbieter(&a, "org/Modell_X"), "mein-anbieter/modell-x");
    }

    #[test]
    fn nur_chat_behaelt_werkzeuge() {
        let standard = [("supports_function_calling".to_string(), json!(true))].into_iter().collect();
        let a = Anbieter { standard, ..Default::default() };
        assert_eq!(modell_info(&a, "glm-5.2")["supports_function_calling"], json!(true));
        assert!(!modell_info(&a, "bge-m3").contains_key("supports_function_calling"));
    }

    #[test]
    fn angaben_aus_modellliste() {
        let m = modelle_lesen(&json!({"data": [
            {"id": "a", "max_input_tokens": 262144, "max_output_tokens": 262144},
            {"id": "b", "max_model_len": 32768},
            {"id": "c", "context_length": 128000, "max_output_tokens": 16384, "mode": "chat"},
            {"id": "d", "mode": "embedding", "max_input_tokens": 8192},
            {"id": "e", "mode": "responses"},
        ]}));
        assert_eq!(m["a"]["max_input_tokens"], 262144);
        assert!(!m["a"].contains_key("max_output_tokens"), "liesse keinen Platz fuer die Eingabe");
        assert_eq!(m["b"]["max_input_tokens"], 32768);
        assert_eq!(m["c"]["max_output_tokens"], 16384);
        assert_eq!(m["d"]["mode"], "embedding");
        assert!(m["e"].is_empty(), "unbekannte Art wird geraten");
        assert!(modelle_lesen(&json!({"error": "x"})).is_empty());

        let begrenzt = |id: &str| {
            let mut info = info_mischen(&Anbieter::default(), id, &m[id]);
            ausgabe_begrenzen(&mut info);
            info.get("max_output_tokens").cloned()
        };
        assert_eq!(begrenzt("a"), Some(json!(32768)));
        assert_eq!(begrenzt("b"), Some(json!(8192)));
        assert_eq!(begrenzt("c"), Some(json!(16384)), "Angabe des Anbieters bleibt");
        assert_eq!(begrenzt("d"), None, "nur fuer Chat-Modelle");

        // eigene Werte gehen vor, der Rest kommt vom Anbieter
        let eigen = [("a".to_string(), [("max_input_tokens".to_string(), json!(65536))].into())].into();
        let anbieter = Anbieter { modelle: eigen, ..Default::default() };
        assert_eq!(info_mischen(&anbieter, "a", &m["a"])["max_input_tokens"], 65536);
        assert_eq!(info_mischen(&anbieter, "b", &m["b"])["max_input_tokens"], 32768);
    }

    #[test]
    fn empfohlene_version() {
        let v = |nummer: &str, alter_tage| Version { nummer: nummer.into(), datum: String::new(), alter_tage };
        let liste = [v("1.120.0", 2), v("1.99.9", 8), v("1.112.3", 9), v("1.112.1", 30)];
        assert_eq!(empfohlen(&liste).unwrap().nummer, "1.112.3");
        assert!(ist_neuer("1.112.3", "1.99.9"));
        assert!(!ist_neuer("1.112.3", "1.112.3"));
    }
}
