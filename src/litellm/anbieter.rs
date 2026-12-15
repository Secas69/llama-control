//! Cloud-Anbieter (anbieter.json), was sie ueber ihre Modelle melden, und die Namen aller Modelle in LiteLLM.

use super::ordner;
use crate::comfy::BildModell;
use crate::konfig::{self, Modell};
use crate::{felder, netz, threads};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

/// Felder von `model_info` in LiteLLM, z. B. max_input_tokens
pub type Angaben = BTreeMap<String, Value>;

/// Ein Anbieter mit OpenAI-kompatibler Schnittstelle
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Anbieter {
    pub name: String,
    pub base_url: String,
    /// Name der Umgebungsvariable mit dem Schluessel (Wert steht in .env)
    pub schluessel_env: String,
    /// Modelle beim Erzeugen der Konfiguration von <base_url>/models holen
    pub modelle_holen: bool,
    /// Vorgaben fuer alle Modelle dieses Anbieters
    pub standard: Angaben,
    /// je Modell-id: zusaetzliche oder abweichende Felder; {"aus": true} laesst es weg
    pub modelle: BTreeMap<String, Angaben>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct AnbieterDatei {
    pub anbieter: Vec<Anbieter>,
}

fn anbieter_pfad() -> PathBuf {
    ordner().join("anbieter.json")
}

pub fn anbieter_laden() -> AnbieterDatei {
    konfig::json_laden(&anbieter_pfad()).unwrap_or_default()
}

pub fn anbieter_speichern(d: &AnbieterDatei) -> Result<(), String> {
    konfig::json_speichern(&anbieter_pfad(), d)
}

// ---------------------------------------------------------------- Gemeldete Modelle

type Gemeldet = BTreeMap<String, BTreeMap<String, Angaben>>;
/// zuletzt gemeldete Modelle: Anbieter -> Modell-id -> Angaben. Liegt auch auf der Platte, damit die
/// Modelle nicht verschwinden, wenn ein Anbieter beim Start gerade nicht antwortet.
static GEMELDET: LazyLock<Mutex<Gemeldet>> = LazyLock::new(|| Mutex::new(konfig::json_laden(&gemeldet_pfad()).unwrap_or_default()));

fn gemeldet_pfad() -> PathBuf {
    ordner().join("gemeldet.json")
}

/// ids der zuletzt gemeldeten Modelle eines Anbieters
pub fn gemeldete(anbieter: &str) -> Vec<String> {
    threads::sperren(&GEMELDET).get(anbieter).map(|m| m.keys().cloned().collect()).unwrap_or_default()
}

/// Was der Anbieter ueber dieses Modell gemeldet hat
pub fn angaben(anbieter: &str, id: &str) -> Angaben {
    threads::sperren(&GEMELDET).get(anbieter).and_then(|m| m.get(id)).cloned().unwrap_or_default()
}

/// Modellliste des Anbieters holen und merken
pub(super) fn modelle_abfragen(a: &Anbieter, env: &BTreeMap<String, String>) -> Result<(), String> {
    let mut anfrage = netz::agent(Duration::from_secs(15)).get(&format!("{}/models", a.base_url.trim_end_matches('/')));
    if let Some(k) = env.get(&a.schluessel_env) {
        anfrage = anfrage.header("Authorization", &format!("Bearer {k}"));
    }
    let neu = modelle_lesen(&netz::json(anfrage.call())?);
    let mut alle = threads::sperren(&GEMELDET);
    if alle.get(&a.name) != Some(&neu) {
        alle.insert(a.name.clone(), neu);
        let _ = konfig::json_speichern(&gemeldet_pfad(), &*alle);
    }
    Ok(())
}

/// Modelle aus einer /models-Antwort, mit Kontext und Art, soweit genannt
fn modelle_lesen(antwort: &Value) -> BTreeMap<String, Angaben> {
    let modell = |m: &Value| {
        let zahl = |namen: &[&str]| namen.iter().find_map(|f| felder::zahl(m, f)).filter(|z| *z > 0);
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
        let art = felder::text(m, "mode");
        if ARTEN.iter().any(|(bekannt, _)| *bekannt == art) {
            a.insert("mode".into(), json!(art));
        }
        Some((m.get("id")?.as_str()?.to_string(), a))
    };
    felder::liste(antwort, "data").iter().filter_map(modell).collect()
}

// ---------------------------------------------------------------- Wirksame Angaben

/// Arten, die LiteLLM kennt (model_info.mode) und ihre Anzeige
pub const ARTEN: &[(&str, &str)] = &[("chat", "Chat"), ("embedding", "Embedding"), ("image_generation", "Bild")];

/// Art am Namen erraten, solange niemand sie festgelegt hat
pub fn art_raten(id: &str) -> &'static str {
    let n = id.to_lowercase();
    let nennt = |woerter: &[&str]| woerter.iter().any(|w| n.contains(w));
    if nennt(&["embed", "bge-", "/bge", "e5-", "gte-", "sentence-transformers", "mpnet", "minilm"]) {
        "embedding"
    } else if nennt(&["image", "flux", "sdxl", "stable-diffusion", "dall-e", "imagen"]) {
        "image_generation"
    } else {
        "chat"
    }
}

/// Wirksame model_info eines Anbieter-Modells: Vorgaben, dann Angaben des Anbieters, dann eigene Werte
pub fn modell_info(a: &Anbieter, id: &str) -> Map<String, Value> {
    info_mischen(a, id, angaben(&a.name, id))
}

fn info_mischen(a: &Anbieter, id: &str, gemeldet: Angaben) -> Map<String, Value> {
    let eigene = a.modelle.get(id).cloned().unwrap_or_default();
    let mut info: Map<String, Value> = a.standard.clone().into_iter().chain(gemeldet).chain(eigene).collect();
    info.entry("mode").or_insert(json!(art_raten(id)));
    if info["mode"] != "chat" {
        // Werkzeuge/Denken gelten nur fuer Chat-Modelle
        for k in ["supports_function_calling", "supports_tool_choice", "supports_reasoning"] {
            info.remove(k);
        }
    }
    info
}

/// Chat-Modelle ohne brauchbare Ausgabegrenze bekommen ein Viertel des Kontexts, hoechstens 32K.
/// LiteLLM setzt sonst den ganzen Kontext ein, und Programme wie OpenCode ziehen das vom Platz fuer die Eingabe ab.
pub(super) fn ausgabe_begrenzen(info: &mut Map<String, Value>) {
    let kontext = info.get("max_input_tokens").and_then(Value::as_u64);
    if info["mode"] == "chat"
        && let Some(k) = kontext
    {
        info.entry("max_output_tokens").or_insert(json!((k / 4).min(32_768)));
    }
}

// ---------------------------------------------------------------- Namen in LiteLLM/OpenCode

/// Kleinbuchstaben, Ziffern, Punkt; alles andere wird zu „-“
fn kurzname(s: &str) -> String {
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

/// Der eigene Name, falls einer eingetragen ist
fn oder_vorgabe(eigener: Option<&str>, vorgabe: String) -> String {
    eigener.filter(|n| !n.trim().is_empty()).map_or(vorgabe, str::to_string)
}

/// Vorgabe ohne eigenen Namen
pub fn vorgabe_lokal(m: &Modell) -> String {
    format!("lokal/{}", kurzname(m.anzeige()))
}

pub fn name_lokal(m: &Modell) -> String {
    oder_vorgabe(m.litellm_name.as_deref(), vorgabe_lokal(m))
}

pub fn name_anbieter(a: &Anbieter, id: &str) -> String {
    let eigener = a.modelle.get(id).and_then(|m| m.get("litellm_name")?.as_str());
    oder_vorgabe(eigener, format!("{}/{}", kurzname(&a.name), kurzname(id.rsplit('/').next().unwrap_or(id))))
}

pub fn name_bild(b: &BildModell) -> String {
    oder_vorgabe(Some(&b.litellm_name), format!("bild/{}", kurzname(&b.id)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn namen_und_arten() {
        assert_eq!(kurzname("Qwen4 35B-A3B (IQ4_XS)"), "qwen4-35b-a3b-iq4-xs");
        assert_eq!(kurzname("DeepSeek-V4.1"), "deepseek-v4.1");
        assert_eq!(art_raten("BAAI/bge-m3"), "embedding");
        assert_eq!(art_raten("nomic-embed-text"), "embedding");
        assert_eq!(art_raten("z-image-turbo"), "image_generation");
        assert_eq!(art_raten("glm-5.2"), "chat");
        let mut a = Anbieter { name: "Mein Anbieter".into(), ..Default::default() };
        assert_eq!(name_anbieter(&a, "org/Modell_X"), "mein-anbieter/modell-x");
        a.modelle.insert("org/Modell_X".into(), [("litellm_name".to_string(), json!("x"))].into());
        assert_eq!(name_anbieter(&a, "org/Modell_X"), "x");
        let mut m = Modell { id: "a b".into(), litellm_name: Some(" ".into()), ..Default::default() };
        assert_eq!(name_lokal(&m), "lokal/a-b");
        m.litellm_name = Some("eigen".into());
        assert_eq!(name_lokal(&m), "eigen");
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
            let mut info = info_mischen(&Anbieter::default(), id, m[id].clone());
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
        assert_eq!(info_mischen(&anbieter, "a", m["a"].clone())["max_input_tokens"], 65536);
        assert_eq!(info_mischen(&anbieter, "b", m["b"].clone())["max_input_tokens"], 32768);
    }
}
