//! Reiter „Für andere Programme“ von ComfyUI: je Modell ein Formular mit Auswahl der Dateien.

use super::Dienste;
use crate::comfy::{self, BildModell, Familie, Modelldateien};
use crate::litellm;
use crate::ui::elemente::*;
use eframe::egui;

impl Dienste {
    pub(super) fn bildmodelle(&mut self, ui: &mut egui::Ui) {
        let dateien = self.comfy.dateien.get_or_insert_with(|| comfy::dateien_suchen(&comfy::einstellungen_laden()));
        let (b, geaendert) = self.entwuerfe.comfy.bearbeiten();
        hinweis(
            ui,
            "Diese Bildmodelle können OpenCode und andere Programme anfordern. Im Browser brauchst du die Liste nicht: \
             ComfyUI startet ohne Modell, du wählst es dort in den Nodes.",
        );
        ui.add_space(4.0);
        let mut suchen = false;
        ui.horizontal(|ui| {
            let hilfe = "Sieht im Modellordner von ComfyUI nach und trägt ein, was vollständig ist";
            suchen = hauptknopf(ui, true, symbol::SUCHEN, "Bildmodelle suchen").on_hover_text(hilfe).clicked();
            if knopf(ui, true, Some(symbol::PLUS), "Bildmodell hinzufügen").clicked() {
                let vorlage = b.bildmodelle.first().cloned().unwrap_or_default();
                let id = format!("{}-neu", if vorlage.id.is_empty() { "bild" } else { &vorlage.id });
                b.bildmodelle.push(BildModell { id, name: String::new(), litellm_name: String::new(), ..vorlage });
                *geaendert = true;
            }
        });
        ui.add_space(8.0);
        let anzahl = b.bildmodelle.len();
        let mut weg = None;
        for (i, m) in b.bildmodelle.iter_mut().enumerate() {
            let name = if m.name.is_empty() { m.id.clone() } else { m.name.clone() };
            // ein neues ist offen, sonst bleibt die Liste kurz
            let offen = anzahl == 1 || m.name.is_empty();
            klappkarte_mit_id(ui, ("bildmodell", i), &name, m.art.name(), offen, |ui| {
                *geaendert |= formular(ui, i, m, dateien);
                ui.add_space(8.0);
                if knopf(ui, anzahl > 1, Some(symbol::PAPIERKORB), "Aus der Liste entfernen").clicked() {
                    weg = Some(i);
                }
            });
        }
        if let Some(i) = weg {
            b.bildmodelle.remove(i);
            *geaendert = true;
        }
        if suchen {
            let fund = comfy::neue_bildmodelle(b, &b.bildmodelle);
            *geaendert |= !fund.neu.is_empty();
            let mut text = match fund.neu.len() {
                0 => "Keine neuen Bildmodelle gefunden.".to_string(),
                n => format!("{n} Bildmodelle gefunden. „Speichern“ übernimmt sie."),
            };
            for (datei, fehlt) in &fund.unvollstaendig {
                text += &format!("\n{datei}: Es fehlt {fehlt}.");
            }
            b.bildmodelle.extend(fund.neu);
            self.comfy.dateien_vergessen();
            self.comfy.vorgang.melden(Ok(text));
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
    let modelle = if m.art == Familie::Sdxl { &dateien.checkpoints } else { &dateien.unet };
    zeile(ui, "Modell", |ui| geaendert |= datei_wahl(ui, ("unet", nr), &mut m.unet, modelle, false));
    // ein SDXL-Checkpoint bringt Text-Encoder und VAE mit
    if m.art != Familie::Sdxl {
        zeile(ui, "Text-Encoder", |ui| {
            geaendert |= datei_wahl(ui, ("clip", nr), &mut m.clip, &dateien.clip, false);
            if m.art == Familie::Flux3 {
                hinweis(ui, "Typ");
                geaendert |= textfeld(ui, &mut m.clip_typ, 90.0, "").changed();
            }
        });
        if m.art == Familie::Flux1 {
            zeile(ui, "Zweiter Encoder", |ui| geaendert |= datei_wahl(ui, ("clip2", nr), &mut m.clip2, &dateien.clip, false));
        }
        zeile(ui, "VAE", |ui| geaendert |= datei_wahl(ui, ("vae", nr), &mut m.vae, &dateien.vae, false));
    }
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
