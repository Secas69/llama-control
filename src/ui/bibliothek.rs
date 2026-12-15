//! Neue GGUF-Dateien im Modellordner finden, anhaken und in die Liste aufnehmen.

use super::App;
use super::elemente::*;
use super::ordner::Zweck;
use crate::kern::Art;
use crate::{konfig, litellm, speicher};
use eframe::egui;
use std::path::PathBuf;

impl App {
    /// Im Modellordner nach neuen GGUF-Dateien suchen; beim ersten Mal sind alle angehakt
    pub(super) fn modelle_suchen(&mut self) {
        let neue = konfig::bibliothek_durchsuchen(&self.daten.modelle);
        let erste = self.daten.modelle.is_empty();
        self.bibliothek = Some(neue.into_iter().map(|p| (p, erste)).collect());
    }

    /// Die Auswahl als Karte ueber der Modellansicht, solange sie offen ist
    pub(super) fn neue_modelle_karte(&mut self, ui: &mut egui::Ui) {
        if self.bibliothek.is_some() {
            karte(ui, |ui| {
                titel(ui, "Neue Modelle");
                self.neue_modelle(ui);
            });
        }
    }

    /// Gefundene Dateien zum Anhaken, bis sie uebernommen oder verworfen sind
    pub(super) fn neue_modelle(&mut self, ui: &mut egui::Ui) {
        let Some(mut dateien) = self.bibliothek.take() else { return };
        ui.add_space(4.0);
        let ordner = konfig::modell_ordner();
        if dateien.is_empty() {
            ui.horizontal(|ui| {
                punkt(ui, Ton::Warnung);
                hinweis(ui, format!("Keine neuen GGUF-Dateien unter {}.", ordner.display()));
                if knopf(ui, self.ordner.frei(), Some(symbol::ORDNER), "Anderer Ordner").clicked() {
                    self.ordner.oeffnen(Zweck::Modelle);
                }
                if !knopf(ui, true, None, "Schließen").clicked() {
                    self.bibliothek = Some(dateien);
                }
            });
            return;
        }
        let anzahl = dateien.iter().filter(|(_, an)| *an).count();
        hinweis(ui, format!("{} neue Dateien unter {}", dateien.len(), ordner.display()));
        egui::ScrollArea::vertical().id_salt("neue_modelle").max_height(280.0).show(ui, |ui| {
            ui.set_width(ui.available_width());
            for (pfad, an) in &mut dateien {
                ui.horizontal(|ui| {
                    ui.checkbox(an, pfad.strip_prefix(&ordner).unwrap_or(pfad).display().to_string());
                    hinweis(ui, format!("{} GB", speicher::gb(speicher::von_datei(pfad))));
                });
            }
        });
        ui.horizontal(|ui| {
            if hauptknopf(ui, anzahl > 0, symbol::PLUS, &format!("{anzahl} übernehmen")).clicked() {
                self.aufnehmen(dateien.into_iter().filter(|(_, an)| *an).map(|(pfad, _)| pfad));
            } else if !knopf(ui, true, None, "Abbrechen").clicked() {
                self.bibliothek = Some(dateien);
            }
        });
    }

    fn aufnehmen(&mut self, dateien: impl Iterator<Item = PathBuf>) {
        let vorher = self.daten.modelle.len();
        for pfad in dateien {
            let m = konfig::modell_aus_datei(&pfad, &self.daten.modelle);
            self.daten.modelle.push(m);
        }
        if let Err(e) = konfig::modelle_speichern(&self.daten) {
            return self.melden(format!("modelle.json nicht geschrieben: {e}"));
        }
        self.z.log(format!("{} Modelle aufgenommen", self.daten.modelle.len() - vorher), Art::Ok);
        if vorher == 0 {
            self.modell_waehlen(0);
        }
        // LiteLLM soll die neuen Modelle auch anbieten
        litellm::aktualisieren_im_hintergrund(&self.z);
    }
}
