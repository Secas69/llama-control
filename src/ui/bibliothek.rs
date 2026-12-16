//! Neue GGUF-Dateien im Modellordner finden, anhaken und in die Liste aufnehmen.

use super::App;
use super::elemente::*;
use super::ordner::Zweck;
use crate::kern::Art;
use crate::konfig::Modell;
use crate::threads::sperren;
use crate::{hilfsmodelle, konfig, litellm, speicher, startmodelle};
use eframe::egui::{self, RichText};
use std::path::PathBuf;

impl App {
    /// Im Modellordner nach neuen GGUF-Dateien suchen; beim ersten Mal sind alle angehakt
    pub(super) fn modelle_suchen(&mut self) {
        self.modelldateien_suchen();
        std::thread::spawn(hilfsmodelle::neu_suchen);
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
                self.startmodelle(ui);
            });
        }
    }

    /// Kleine Modelle zum Herunterladen, solange sie noch nicht in der Liste stehen
    pub(super) fn startmodelle(&mut self, ui: &mut egui::Ui) {
        let mut offen = startmodelle::ALLE.iter().enumerate().filter(|(_, m)| !m.in_der_liste(&self.daten.modelle)).peekable();
        if offen.peek().is_none() {
            return;
        }
        ui.add_space(8.0);
        ui.label(fett("Kleine Modelle zum Loslegen"));
        hinweis(ui, "Freiwillig und kostenlos. Beide sind sehr klein: prima zum Kennenlernen, aber lange nicht so klug wie große Modelle.");
        for (nr, m) in offen {
            ui.horizontal(|ui| {
                let text = format!("{} ({})", m.name, m.groesse_gb());
                if knopf(ui, self.startmodelle.frei(), Some(symbol::HERUNTERLADEN), &text).clicked() {
                    let ziel = self.geladen.clone();
                    self.startmodelle.starten(&format!("{} wird geladen …", m.name), move |v| {
                        let pfad = m.holen(v)?;
                        *sperren(&ziel) = Some((nr, pfad));
                        Ok(format!("{} ist geladen und steht in der Liste.", m.name))
                    });
                }
                ui.add(egui::Label::new(RichText::new(m.erklaerung).small().weak()).wrap());
            });
        }
        vorgang_zeile(ui, &self.startmodelle);
    }

    /// Ein fertig geladenes Startmodell in die Liste nehmen
    pub(super) fn startmodell_aufnehmen(&mut self) {
        let Some((nr, pfad)) = sperren(&self.geladen).take() else { return };
        let m = &startmodelle::ALLE[nr];
        if !m.in_der_liste(&self.daten.modelle) {
            self.in_die_liste(vec![m.eintrag(&pfad, &self.daten.modelle)]);
        }
        // die Datei steht sonst noch als Fund zur Auswahl
        if let Some(gefunden) = &mut self.bibliothek {
            gefunden.retain(|(p, _)| *p != pfad);
        }
    }

    /// Gefundene Dateien zum Anhaken, bis sie uebernommen oder verworfen sind
    pub(super) fn neue_modelle(&mut self, ui: &mut egui::Ui) {
        let Some(mut dateien) = self.bibliothek.take() else { return };
        ui.add_space(4.0);
        let ordner = konfig::modell_ordner();
        if dateien.is_empty() {
            hinweis(ui, format!("Keine neuen Sprachmodelle unter {}.", ordner.display()));
            hilfsmodelle_hinweis(ui);
            ui.horizontal(|ui| {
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
        hilfsmodelle_hinweis(ui);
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
        let mut neue: Vec<Modell> = Vec::new();
        for pfad in dateien {
            let vorhandene = [&self.daten.modelle[..], &neue].concat();
            neue.push(konfig::modell_aus_datei(&pfad, &vorhandene));
        }
        self.in_die_liste(neue);
    }

    fn in_die_liste(&mut self, neue: Vec<Modell>) {
        let vorher = self.daten.modelle.len();
        self.daten.modelle.extend(neue);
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

/// Warum Embedding und Reranker hier nicht zur Auswahl stehen
fn hilfsmodelle_hinweis(ui: &mut egui::Ui) {
    let alle = hilfsmodelle::bekannte().unwrap_or_default();
    if !alle.is_empty() {
        let namen: Vec<&str> = alle.iter().map(|m| m.id.as_str()).collect();
        hinweis(ui, format!("Zum Suchen, nicht zum Chatten: {}. Diese stehen in der Liste unter „Hilfsmodelle“.", namen.join(", ")));
    }
}
