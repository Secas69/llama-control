//! Reiter „Bildmodelle“ von ComfyUI: je Modell ein Formular mit Auswahl der Dateien.

use super::Dienste;
use crate::comfy::{self, BildEinstellungen, BildModell};
use crate::ui::elemente::*;
use crate::{litellm, system};
use eframe::egui;
use std::path::{Path, PathBuf};

/// Dateien zur Auswahl, so benannt, wie ComfyUI sie nennt
#[derive(Clone, Default)]
pub struct Modelldateien {
    unet: Vec<String>,
    clip: Vec<String>,
    vae: Vec<String>,
    loras: Vec<String>,
}

impl Modelldateien {
    /// Durchsucht den Modellordner und die Ordner aus extra_model_paths.yaml
    fn suchen(b: &BildEinstellungen) -> Modelldateien {
        let yaml = Path::new(&b.comfy_ordner).join("ComfyUI").join("extra_model_paths.yaml");
        let yaml = std::fs::read_to_string(yaml).unwrap_or_default();
        let weitere = yaml.lines().filter_map(|z| z.trim().strip_prefix("base_path:"));
        let mut wurzeln = vec![b.modelle_pfad()];
        wurzeln.extend(weitere.map(|p| PathBuf::from(p.trim().trim_matches('"'))));
        let unter = |ordner: &[&str]| {
            let alle = wurzeln.iter().flat_map(|w| ordner.iter().flat_map(|o| modelldateien(&w.join(o))));
            let mut namen: Vec<String> = alle.collect();
            namen.sort_by_key(|s| s.to_lowercase());
            namen.dedup();
            namen
        };
        Modelldateien {
            unet: unter(&["unet", "diffusion_models"]),
            clip: unter(&["clip", "text_encoders"]),
            vae: unter(&["vae"]),
            loras: unter(&["loras"]),
        }
    }
}

/// Modelldateien unter einem Ordner, relativ mit „\“
fn modelldateien(ordner: &Path) -> Vec<String> {
    const ENDUNGEN: [&str; 6] = ["safetensors", "gguf", "ckpt", "pt", "pth", "sft"];
    let mut dateien = system::dateien_unter(ordner);
    dateien.retain(|p| p.extension().is_some_and(|e| ENDUNGEN.contains(&e.to_string_lossy().to_lowercase().as_str())));
    dateien.iter().filter_map(|p| Some(p.strip_prefix(ordner).ok()?.to_string_lossy().into_owned())).collect()
}

impl Dienste {
    pub(super) fn bildmodelle(&mut self, ui: &mut egui::Ui) {
        let dateien = self.comfy.dateien.get_or_insert_with(|| Modelldateien::suchen(&comfy::einstellungen_laden()));
        let (b, geaendert) = self.entwuerfe.comfy.bearbeiten();
        let anzahl = b.bildmodelle.len();
        let mut weg = None;
        let mut neu_suchen = false;
        for (i, m) in b.bildmodelle.iter_mut().enumerate() {
            karte(ui, |ui| {
                ui.horizontal(|ui| {
                    titel(ui, if m.name.is_empty() { &m.id } else { &m.name });
                    rechts(ui, |ui| {
                        if symbolknopf(ui, anzahl > 1, symbol::PAPIERKORB, "Bildmodell entfernen").clicked() {
                            weg = Some(i);
                        }
                        neu_suchen |= symbolknopf(ui, true, symbol::NEU_LADEN, "ComfyUI-Ordner neu nach Dateien durchsuchen").clicked();
                    });
                });
                *geaendert |= formular(ui, i, m, dateien);
            });
        }
        if let Some(i) = weg {
            b.bildmodelle.remove(i);
            *geaendert = true;
        }
        if knopf(ui, true, Some(symbol::PLUS), "Bildmodell hinzufügen").clicked() {
            let vorlage = b.bildmodelle.first().cloned().unwrap_or_default();
            let id = format!("{}-neu", if vorlage.id.is_empty() { "bild" } else { &vorlage.id });
            b.bildmodelle.push(BildModell { id, name: String::new(), litellm_name: String::new(), ..vorlage });
            *geaendert = true;
        }
        if neu_suchen {
            self.comfy.dateien_vergessen();
        }
    }
}

/// true nach einer Aenderung
fn formular(ui: &mut egui::Ui, nr: usize, m: &mut BildModell, dateien: &Modelldateien) -> bool {
    let mut geaendert = false;
    zeile(ui, "Anzeigename", |ui| geaendert |= textfeld(ui, &mut m.name, 320.0, "").changed());
    zeile(ui, "Name in OpenCode", |ui| {
        let mut name = litellm::name_bild(m);
        if textfeld(ui, &mut name, 320.0, "").changed() {
            m.litellm_name = name;
            geaendert = true;
        }
    });
    zeile(ui, "Kennung", |ui| geaendert |= textfeld(ui, &mut m.id, 320.0, "").changed());
    ui.add_space(8.0);
    zeile(ui, "Modell", |ui| geaendert |= datei_wahl(ui, ("unet", nr), &mut m.unet, &dateien.unet, false));
    zeile(ui, "Text-Encoder", |ui| {
        geaendert |= datei_wahl(ui, ("clip", nr), &mut m.clip, &dateien.clip, false);
        hinweis(ui, "Typ");
        geaendert |= textfeld(ui, &mut m.clip_typ, 90.0, "").changed();
    });
    zeile(ui, "VAE", |ui| geaendert |= datei_wahl(ui, ("vae", nr), &mut m.vae, &dateien.vae, false));
    zeile(ui, "LoRA", |ui| {
        geaendert |= datei_wahl(ui, ("lora", nr), &mut m.lora, &dateien.loras, true);
        if !m.lora.is_empty() {
            hinweis(ui, "Stärke");
            ui.spacing_mut().slider_width = 110.0;
            geaendert |= ui.add(egui::Slider::new(&mut m.lora_staerke, 0.0..=1.5).step_by(0.05)).changed();
        }
    });
    zeile(ui, "Vor jeden Prompt", |ui| {
        let breite = ui.available_width().min(560.0);
        geaendert |= textfeld(ui, &mut m.vorspann, breite, "z. B. das Auslösewort des LoRA").changed();
    });
    ui.add_space(8.0);
    feldgruppe(ui, |ui| {
        geaendert |= zahl_feld(ui, "Breite", &mut m.breite, 256, 2048, 16.0).changed();
        geaendert |= zahl_feld(ui, "Höhe", &mut m.hoehe, 256, 2048, 16.0).changed();
        geaendert |= zahl_feld(ui, "Schritte", &mut m.schritte, 1, 100, 0.2).changed();
        geaendert |= zahl_feld(ui, "CFG", &mut m.cfg, 0.0, 20.0, 0.1).changed();
        for (name, wert) in [("Sampler", &mut m.sampler), ("Scheduler", &mut m.scheduler)] {
            geaendert |= feldblock(ui, name, |ui, breite| textfeld(ui, wert, breite, "").changed());
        }
    });
    geaendert
}

/// true nach einer Aenderung. `leer_erlaubt`: „keins“ steht mit zur Wahl
fn datei_wahl(ui: &mut egui::Ui, id: (&str, usize), wert: &mut String, dateien: &[String], leer_erlaubt: bool) -> bool {
    const KEINS: &str = "keins";
    let anzeige = if wert.is_empty() { KEINS.to_string() } else { wert.clone() };
    let keins = leer_erlaubt.then(|| (String::new(), KEINS.to_string()));
    let wahl = keins.into_iter().chain(dateien.iter().map(|d| (d.clone(), d.clone())));
    let geaendert = klappliste(ui, id, 420.0, wert, &anzeige, wahl);
    if !wert.is_empty() && !dateien.contains(wert) {
        meldung(ui, Ton::Fehler, "Datei nicht gefunden");
    }
    geaendert
}
