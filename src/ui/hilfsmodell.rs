//! Hilfsmodelle (Embedding, Reranker): unter den Sprachmodellen in der Liste, rechts ihre eigene kleine Ansicht.

use super::App;
use super::elemente::*;
use super::liste::{Eintrag, eintrag};
use crate::hilfsmodelle::{self, Aufgabe, Hilfsmodell};
use crate::speicher;
use eframe::egui;

const EMBEDDING: &str = "Macht aus Text Zahlenreihen. Programme finden damit Stellen, die zu einer Frage passen, auch wenn andere Wörter \
                         darin stehen. Antworten schreiben kann es nicht.";
const RERANKER: &str = "Sortiert gefundene Textstellen danach, wie gut sie zur Frage passen. Die besten stehen danach oben. \
                        Antworten schreiben kann es nicht.";
const CPU: &str = "Läuft immer auf dem Prozessor. Die Grafikkarte bleibt frei für dein Sprachmodell.";

fn erklaerung(aufgabe: Aufgabe) -> &'static str {
    match aufgabe {
        Aufgabe::Embedding => EMBEDDING,
        Aufgabe::Reranker => RERANKER,
    }
}

/// Punkt in der Liste: None, wenn es nicht laeuft
fn ton(m: &Hilfsmodell) -> Option<Ton> {
    let (laufendes, bereit) = hilfsmodelle::laufendes(m.aufgabe)?;
    (laufendes == *m).then_some(if bereit { Ton::Gut } else { Ton::Warnung })
}

impl App {
    /// Fest am unteren Rand der Liste, damit man sie auch bei vielen Sprachmodellen sieht; ohne solche Dateien nichts
    pub(super) fn hilfsmodell_liste(&mut self, ui: &mut egui::Ui) {
        let alle = hilfsmodelle::bekannte().unwrap_or_default();
        if alle.is_empty() {
            return;
        }
        let rahmen = egui::Frame::new().inner_margin(egui::Margin { top: 8, ..Default::default() });
        egui::Panel::bottom("hilfsmodelle").show_separator_line(false).frame(rahmen).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.horizontal(|ui| {
                ui.add_space(14.0);
                titel(ui, "Hilfsmodelle");
            });
            for m in &alle {
                let aufgabe = (m.aufgabe.name(), erklaerung(m.aufgabe));
                let gewaehlt = self.hilfsmodell.as_ref() == Some(&m.id);
                if eintrag(ui, &m.id, &m.id, Eintrag::Hilfsmodell(aufgabe, ton(m)), gewaehlt).clicked() {
                    self.hilfsmodell = Some(m.id.clone());
                }
            }
        });
    }

    /// false, wenn gerade kein Hilfsmodell gewaehlt ist
    pub(super) fn hilfsmodell_ansicht(&mut self, ui: &mut egui::Ui) -> bool {
        let Some(id) = &self.hilfsmodell else { return false };
        let alle = hilfsmodelle::bekannte().unwrap_or_default();
        let Some(m) = alle.into_iter().find(|m| m.id == *id) else {
            self.hilfsmodell = None; // die Datei ist weg
            return false;
        };
        let (ton, stand) = match ton(&m) {
            Some(Ton::Gut) => (Ton::Gut, "läuft auf der CPU"),
            Some(t) => (t, "startet …"),
            None => (Ton::Aus, "gestoppt · startet bei der ersten Anfrage von selbst"),
        };
        kopfzeile(ui, &m.id, ton, stand, |ui| {
            if ton != Ton::Aus {
                if knopf(ui, true, Some(symbol::STOPP), "Stopp").clicked() {
                    let aufgabe = m.aufgabe;
                    std::thread::spawn(move || hilfsmodelle::beenden(aufgabe));
                }
            } else if hauptknopf(ui, true, symbol::START, "Starten").clicked() {
                let (z, m) = (self.z.clone(), m.clone());
                // was dabei schiefgeht, steht im Protokoll unten
                std::thread::spawn(move || hilfsmodelle::sicherstellen(m.aufgabe, &m.id, &z));
            }
        });
        ui.label(erklaerung(m.aufgabe));
        hinweis(ui, CPU);
        karte(ui, |ui| {
            zeile(ui, "Adresse für Programme", |ui| {
                let adresse = format!("http://127.0.0.1:{}{}", self.einst.weiche_port, m.aufgabe.pfad());
                ui.label(fest(&adresse));
                if knopf(ui, true, None, "Kopieren").clicked() {
                    ui.ctx().copy_text(adresse);
                }
            });
            zeile(ui, "Modellname", |ui| ui.label(fest(&m.id)));
            zeile(ui, "Größe", |ui| {
                ui.label(format!("{} GB, so viel Arbeitsspeicher braucht es auch", speicher::gb(speicher::von_datei(&m.datei))))
            });
            zeile(ui, "Datei", |ui| pfadtext(ui, &m.datei, 40.0));
        });
        true
    }
}
