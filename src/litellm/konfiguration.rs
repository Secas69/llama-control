//! Die config.yaml fuer LiteLLM: lokale Modelle und Bildmodelle ueber die Weiche, dazu die Cloud-Anbieter.

use super::anbieter::{self, Anbieter, ausgabe_begrenzen, modelle_abfragen};
use super::umgebung;
use crate::analyse::faehigkeiten;
use crate::comfy::{self, BildModell};
use crate::konfig::{self, Modell};
use serde_json::{Value, json};
use std::collections::BTreeSet;

/// Sekunden, die eine Antwort dauern darf
const GRENZE: u32 = 1800;

/// Erzeugt die Konfiguration (JSON ist gueltiges YAML) und eine Liste von Hinweisen
pub fn konfiguration(weiche_port: u16) -> (Value, Vec<String>) {
    let weiche = format!("http://127.0.0.1:{weiche_port}/v1");
    let lokale = konfig::modelle_laden().modelle;
    let angeboten = lokale.iter().filter(|m| m.vorhanden() && m.litellm != Some(false));
    let mut modelle: Vec<Value> = angeboten.map(|m| lokales_modell(m, &weiche)).collect();
    modelle.extend(comfy::angebotene_modelle().iter().map(|b| bildmodell(b, &weiche)));

    let mut hinweise = Vec::new();
    let env = umgebung();
    for a in anbieter::anbieter_laden().anbieter {
        if a.modelle_holen
            && let Err(e) = modelle_abfragen(&a, &env)
        {
            hinweise.push(format!("{}: Modellliste nicht abrufbar ({e}); die zuletzt bekannte gilt weiter", a.name));
        }
        modelle.extend(anbieter_modelle(&a));
    }
    let einstellungen = json!({
        "drop_params": true, "num_retries": 0, "request_timeout": GRENZE,
        // meldet nach jeder Anfrage die Tokenzahlen an die Weiche (siehe nutzung), ohne die Texte
        "callbacks": ["generic_api"], "turn_off_message_logging": true,
    });
    (json!({"model_list": modelle, "litellm_settings": einstellungen}), hinweise)
}

fn lokales_modell(m: &Modell, weiche: &str) -> Value {
    let f = faehigkeiten(m);
    let kontext = konfig::kontext_beim_start(m);
    json!({
        "model_name": anbieter::name_lokal(m),
        "litellm_params": {"model": format!("hosted_vllm/{}", m.id), "api_base": weiche, "api_key": "lokal",
                            "timeout": GRENZE, "stream_timeout": GRENZE},
        "model_info": {"mode": "chat", "max_input_tokens": kontext, "max_output_tokens": (kontext / 4).min(8192),
                       "supports_function_calling": f.werkzeuge, "supports_tool_choice": f.werkzeuge,
                       "supports_vision": m.mmproj.is_some(), "supports_reasoning": f.denken,
                       "input_cost_per_token": 0, "output_cost_per_token": 0,
                       "description": m.anzeige()},
    })
}

fn bildmodell(b: &BildModell, weiche: &str) -> Value {
    json!({
        "model_name": anbieter::name_bild(b),
        "litellm_params": {"model": format!("openai/{}", b.id), "api_base": weiche, "api_key": "lokal", "timeout": GRENZE},
        "model_info": {"mode": "image_generation", "description": b.name},
    })
}

/// Eingetragene und (wenn gewuenscht) gemeldete Modelle eines Anbieters, ohne die ausgeschalteten
fn anbieter_modelle(a: &Anbieter) -> Vec<Value> {
    let gemeldet = if a.modelle_holen { anbieter::gemeldete(&a.name) } else { Vec::new() };
    let ids: BTreeSet<String> = a.modelle.keys().cloned().chain(gemeldet).collect();
    let mut ids: Vec<String> = ids.into_iter().collect();
    ids.sort_by_key(|s| s.to_lowercase());
    // ohne Schluessel irgendeinen Wert mitgeben: LiteLLM sucht sonst nach OPENAI_API_KEY
    let schluessel = if a.schluessel_env.is_empty() { "ohne".into() } else { format!("os.environ/{}", a.schluessel_env) };
    let modell = |id: &String| {
        let mut info = anbieter::modell_info(a, id);
        if info.remove("aus") == Some(json!(true)) {
            return None;
        }
        info.remove("litellm_name");
        ausgabe_begrenzen(&mut info);
        info.entry("description").or_insert(json!(format!("{id} ({})", a.name)));
        Some(json!({
            "model_name": anbieter::name_anbieter(a, id),
            "litellm_params": {"model": format!("openai/{id}"), "api_base": a.base_url, "api_key": schluessel, "timeout": GRENZE},
            "model_info": info,
        }))
    };
    ids.iter().filter_map(modell).collect()
}
