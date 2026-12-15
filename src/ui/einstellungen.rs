//! Reiter „Einstellungen“: alles, was fuer alle Modelle gilt, und llama.cpp selbst.

use super::App;
use super::elemente::*;
use super::hilfe;
use super::ordner::Zweck;
use crate::{comfy, konfig, system, weiche};
use eframe::egui;

impl App {
    pub(super) fn einstellungen(&mut self, ui: &mut egui::Ui) {
        karte(ui, |ui| self.chat(ui));
        karte(ui, |ui| self.modelle_verwalten(ui));
        self.llamacpp.zeigen(ui);
    }

    /// Was das Modell im Chat darf
    fn chat(&mut self, ui: &mut egui::Ui) {
        titel_einfach(ui, "Chat im Browser");
        ui.horizontal(|ui| {
            let mut an = self.einst.websuche;
            if schalter(ui, &mut an, "Websuche im Chat").changed() {
                self.einstellen(|e| e.websuche = an);
            }
            hilfe::info(ui, "Websuche im Chat");
        });
        self.bilder_im_chat(ui);
        ui.horizontal(|ui| {
            let mut an = self.einst.agent;
            if schalter(ui, &mut an, "Agent-Modus").changed() {
                self.einstellen(|e| {
                    e.agent = an;
                    // das Verlassen gilt nie stillschweigend weiter
                    e.agent_verlassen = false;
                });
            }
            hilfe::info(ui, "Agent-Modus");
        });
        if !self.einst.agent {
            return;
        }
        let ordner = konfig::arbeitsordner(&self.einst);
        zeile(ui, "Arbeitsordner", |ui| {
            pfadtext(ui, &ordner, 170.0);
            if knopf(ui, self.ordner.frei(), Some(symbol::ORDNER), "Ändern").clicked() {
                self.ordner.oeffnen(Zweck::Arbeitsordner);
            }
            if symbolknopf(ui, true, symbol::ORDNER_OEFFNEN, "Arbeitsordner im Explorer öffnen").clicked() {
                system::im_explorer(&ordner);
            }
        });
        let mut hinaus = self.einst.agent_verlassen;
        if !hinaus {
            hinweis(ui, "Der Agent liest und schreibt nur in diesem Ordner und verlässt ihn nicht. Befehle ausführen kann er nicht.");
        }
        if ui.checkbox(&mut hinaus, "Darf den Arbeitsordner verlassen und Befehle ausführen").changed() {
            self.einstellen(|e| e.agent_verlassen = hinaus);
        }
        if hinaus {
            let text =
                "Der Agent kann jetzt überall auf dem PC Dateien lesen, ändern und mit Befehlen auch löschen. Lies jede Nachfrage im Chat.";
            ui.add(egui::Label::new(egui::RichText::new(text).color(Ton::Warnung.farbe(&farben(ui)))).wrap());
        }
        if self.einst.websuche {
            hinweis(ui, "Mit der Websuche zusammen könnten Inhalte gelesener Dateien nach außen gelangen.");
        }
        hinweis(ui, "Der Chat fragt vor jedem Zugriff. Änderungen gelten ab dem nächsten Start des Modells.");
    }

    fn bilder_im_chat(&mut self, ui: &mut egui::Ui) {
        let da = comfy::eingerichtet();
        ui.horizontal(|ui| {
            let mut an = self.einst.bilder_chat && da;
            ui.add_enabled_ui(da, |ui| {
                if schalter(ui, &mut an, "Bilder im Chat").changed() {
                    self.einstellen(|e| e.bilder_chat = an);
                }
            });
            hilfe::info(ui, "Bilder im Chat");
            if !da {
                hinweis(ui, "braucht ComfyUI");
            }
        });
        if !da || !self.einst.bilder_chat {
            return;
        }
        let modelle = comfy::einstellungen_laden().bildmodelle;
        let wahl = self.einst.bilder_chat_modell.clone();
        let Some(jetzt) = modelle.iter().find(|m| m.id == wahl).or(modelle.first()) else { return };
        let (mut id, anzeige) = (jetzt.id.clone(), jetzt.name.clone());
        zeile(ui, "Bildmodell", |ui| {
            if klappliste(ui, "bilder_chat_modell", 320.0, &mut id, &anzeige, modelle.iter().map(|m| (m.id.clone(), m.name.clone()))) {
                self.einstellen(|e| e.bilder_chat_modell = id);
            }
        });
    }

    fn modelle_verwalten(&mut self, ui: &mut egui::Ui) {
        titel_einfach(ui, "Laden und Entladen");
        ui.horizontal(|ui| {
            let mut auto = weiche::auto_laden();
            if schalter(ui, &mut auto, "Bei Anfragen laden").changed() {
                weiche::auto_laden_setzen(auto, &self.z);
            }
            hilfe::info(ui, "Bei Anfragen laden");
        });
        if let Some(min) = entladezeit(ui, "Textmodell entladen nach", self.einst.entladen_nach_min) {
            self.einstellen(|e| e.entladen_nach_min = min);
        }
        if let Some(min) = entladezeit(ui, "ComfyUI entladen nach", self.einst.comfy_entladen_nach_min) {
            self.einstellen(|e| e.comfy_entladen_nach_min = min);
        }
    }
}

/// Auswahl der Ruhezeit in Minuten; Some, wenn eine andere gewaehlt wurde
fn entladezeit(ui: &mut egui::Ui, name: &str, mut min: u32) -> Option<u32> {
    let wahl = [(0, "nie"), (5, "5 Minuten"), (10, "10 Minuten"), (30, "30 Minuten"), (60, "1 Stunde"), (180, "3 Stunden")];
    let anzeige = wahl.iter().find(|w| w.0 == min).map_or_else(|| format!("{min} Minuten"), |w| w.1.to_string());
    let eintraege = wahl.map(|(w, text)| (w, text.to_string()));
    zeile(ui, name, |ui| klappliste(ui, name, 150.0, &mut min, &anzeige, eintraege)).then_some(min)
}
