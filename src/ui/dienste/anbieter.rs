//! Reiter „Anbieter“ von LiteLLM: je Cloud-Anbieter eine Karte.

use super::Dienste;
use crate::litellm::{self, Anbieter};
use crate::system;
use crate::ui::elemente::*;
use eframe::egui;
use serde_json::{Value, json};

impl Dienste {
    pub(super) fn anbieter(&mut self, ui: &mut egui::Ui) {
        hinweis(
            ui,
            "Cloud-Anbieter mit OpenAI-kompatibler Schnittstelle. Ihre Modelllisten holt Llama Control beim Start und alle 6 Stunden.",
        );
        ui.add_space(4.0);
        let schluessel = schluessel_namen();
        let mut weg = None;
        let (datei, geaendert) = self.entwuerfe.anbieter.bearbeiten();
        for (i, a) in datei.anbieter.iter_mut().enumerate() {
            karte(ui, |ui| {
                ui.horizontal(|ui| {
                    titel(ui, if a.name.is_empty() { "Neuer Anbieter" } else { &a.name });
                    rechts(ui, |ui| {
                        if symbolknopf(ui, true, symbol::PAPIERKORB, "Anbieter entfernen").clicked() {
                            weg = Some(i);
                        }
                    });
                });
                *geaendert |= formular(ui, i, a, &schluessel);
            });
        }
        if let Some(i) = weg {
            datei.anbieter.remove(i);
            *geaendert = true;
        }
        if knopf(ui, true, Some(symbol::PLUS), "Anbieter hinzufügen").clicked() {
            let standard = ["supports_function_calling", "supports_tool_choice"].map(|k| (k.to_string(), json!(true)));
            datei.anbieter.push(Anbieter { name: "neu".into(), modelle_holen: true, standard: standard.into(), ..Default::default() });
            *geaendert = true;
        }
    }
}

/// Alles, was ein Schluessel sein kann: Eintraege der .env und passende Windows-Variablen
fn schluessel_namen() -> Vec<String> {
    let mut namen: Vec<String> = litellm::env_datei().into_keys().chain(system::schluessel_variablen()).collect();
    namen.retain(|k| k != litellm::MASTER_KEY);
    namen.sort();
    namen.dedup();
    namen
}

/// true nach einer Aenderung
fn formular(ui: &mut egui::Ui, nr: usize, a: &mut Anbieter, schluessel: &[String]) -> bool {
    const KEINER: &str = "keiner";
    let mut geaendert = false;
    zeile(ui, "Name", |ui| {
        let feld = textfeld(ui, &mut a.name, 420.0, "").on_hover_text("wird Teil der Modellnamen, z. B. anbieter/modell");
        geaendert |= feld.changed();
    });
    zeile(ui, "Adresse", |ui| geaendert |= textfeld(ui, &mut a.base_url, 420.0, "https://…/v1").changed());
    zeile(ui, "Schlüssel", |ui| {
        let anzeige = if a.schluessel_env.is_empty() { KEINER.to_string() } else { a.schluessel_env.clone() };
        let namen = schluessel.iter().map(|n| (n.clone(), n.clone()));
        let wahl = std::iter::once((String::new(), KEINER.to_string())).chain(namen);
        geaendert |= klappliste(ui, ("anbieter_env", nr), 260.0, &mut a.schluessel_env, &anzeige, wahl);
        if !a.schluessel_env.is_empty() {
            let da = litellm::umgebung().contains_key(&a.schluessel_env);
            punkt(ui, if da { Ton::Gut } else { Ton::Fehler });
            hinweis(ui, if da { "vorhanden" } else { "fehlt, im Reiter „Schlüssel“ eintragen" });
        }
    });
    zeile(ui, "Modelle", |ui| {
        geaendert |= schalter(ui, &mut a.modelle_holen, "automatisch holen").changed();
        let anzahl = litellm::gemeldete(&a.name).len();
        if anzahl > 0 {
            hinweis(ui, format!("zuletzt {anzahl} gemeldet"));
        }
    });
    zeile(ui, "Chat-Modelle können", |ui| {
        for (k, text) in [("supports_function_calling", "Werkzeuge"), ("supports_reasoning", "Denken"), ("supports_vision", "Bilder")] {
            let mut an = a.standard.get(k).and_then(Value::as_bool).unwrap_or(false);
            let haken = ui.checkbox(&mut an, text).on_hover_text("Vorgabe, solange im Reiter „Modelle“ nichts anderes steht");
            if haken.changed() {
                a.standard.insert(k.into(), json!(an));
                if k == "supports_function_calling" {
                    a.standard.insert("supports_tool_choice".into(), json!(an));
                }
                geaendert = true;
            }
            ui.add_space(8.0);
        }
    });
    geaendert
}
