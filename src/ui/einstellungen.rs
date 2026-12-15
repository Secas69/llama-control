//! Reiter „Einstellungen“: alles, was fuer alle Modelle gilt, und llama.cpp selbst.

use super::App;
use super::elemente::*;
use super::hilfe;
use super::ordner::Zweck;
use crate::{konfig, system, weiche};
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
        zeile(ui, "Agent-Modus", |ui| {
            let mut stufe = self.einst.dateien.clone();
            segmente(
                ui,
                &mut stufe,
                &[("aus", "Aus"), ("ordner", "Nur Arbeitsordner"), ("lesen", "Überall lesen"), ("alles", "Darf alles")],
            );
            if stufe != self.einst.dateien {
                self.einstellen(|e| e.dateien = stufe);
            }
        });
        let stufe = self.einst.dateien.as_str();
        if !matches!(stufe, "ordner" | "lesen" | "alles") {
            return;
        }
        let (ton, text) = match stufe {
            "ordner" => (Ton::Gut, "Der Agent verlässt diesen Ordner nicht. Er liest und schreibt nur dort."),
            "lesen" => (Ton::Warnung, "Der Agent beginnt hier, kann aber überall auf dem PC lesen. Ändern kann er nichts."),
            _ => (Ton::Warnung, "Der Agent beginnt hier, kann den Ordner aber verlassen, überall Dateien ändern und Befehle ausführen."),
        };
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
        ui.horizontal(|ui| {
            punkt(ui, ton);
            ui.add(egui::Label::new(text).wrap());
        });
        if self.einst.websuche {
            hinweis(ui, "Mit der Websuche zusammen könnten Inhalte gelesener Dateien nach außen gelangen.");
        }
        hinweis(ui, "Der Chat fragt vor jedem Zugriff. Änderungen gelten ab dem nächsten Start des Modells.");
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
        zeile(ui, "Entladen nach", |ui| {
            let wahl = [(0, "nie"), (10, "10 Minuten"), (30, "30 Minuten"), (60, "1 Stunde"), (180, "3 Stunden")];
            let mut min = self.einst.entladen_nach_min;
            let anzeige = wahl.iter().find(|w| w.0 == min).map_or_else(|| format!("{min} Minuten"), |w| w.1.to_string());
            if klappliste(ui, "entladen", 150.0, &mut min, &anzeige, wahl.map(|(w, text)| (w, text.to_string()))) {
                self.einstellen(|e| e.entladen_nach_min = min);
            }
        });
    }
}
