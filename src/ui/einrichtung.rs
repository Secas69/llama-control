//! Erster Start: llama.cpp, Modelle, LiteLLM und ComfyUI in vier Schritten.

use super::elemente::*;
use super::ordner::Zweck;
use super::{Ansicht, App};
use crate::speicher::Speicher;
use crate::{comfy, konfig, litellm, llamacpp, system};
use eframe::egui;

impl App {
    pub(super) fn einrichtung(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().id_salt("einrichtung").auto_shrink([false, false]).show(ui, |ui| {
            ui.heading("Willkommen bei Llama Control");
            ui.label("Damit laufen Sprachmodelle wie ChatGPT auf deinem eigenen PC, ohne Konto und ohne dass etwas ins Internet geht.");
            hinweis(ui, "Zwei Schritte sind nötig, die beiden anderen kannst du jederzeit später nachholen.");
            ui.add_space(8.0);

            let llama = self.llamacpp.installiert();
            let text = "Der Motor: Dieses kostenlose Programm führt die Sprachmodelle aus. „Installieren“ holt die passende Fassung für deine Grafikkarte.";
            schritt(ui, "1", llama, "llama.cpp", text, |ui| self.llamacpp.einrichten(ui));

            let modelle = !self.daten.modelle.is_empty();
            let text = "Das Wissen: Ein Modell ist eine große Datei mit der Endung .gguf. Leg sie in den Ordner unten und klick auf „Modelle suchen“, oder lade unten ein kleines zum Ausprobieren.";
            schritt(ui, "2", modelle, "Modelle", text, |ui| self.modelle_einrichten(ui, llama && !modelle));

            let text = "Freiwillig: verbindet andere Programme wie OpenCode mit deinen Modellen. Zum Chatten im Browser brauchst du es nicht.";
            schritt(ui, "3", litellm::eingerichtet(), "LiteLLM", text, |ui| self.dienste.litellm_einrichten(ui, false));
            let text = "Freiwillig: erzeugt Bilder aus Text. Braucht etwa 14 GB Platz, die Bildmodelle kommen noch dazu.";
            schritt(ui, "4", comfy::eingerichtet(), "ComfyUI", text, |ui| self.dienste.comfy_einrichten(ui, false));

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let los = hauptknopf(ui, modelle, symbol::START, "Los geht’s");
                if los.on_disabled_hover_text("Wähle zuerst mindestens ein Modell aus").clicked() {
                    self.einrichtung_offen = false;
                    self.neu_einlesen();
                }
                if !llama && modelle {
                    hinweis(ui, "Zum Starten eines Modells fehlt noch llama.cpp.");
                }
            });
            ui.add_space(12.0);
        });
    }

    /// `dran`: Das ist der naechste noetige Schritt
    fn modelle_einrichten(&mut self, ui: &mut egui::Ui, dran: bool) {
        let anzahl = self.daten.modelle.len();
        if anzahl > 0 {
            hinweis(ui, format!("{anzahl} in der Liste"));
        }
        let ordner = konfig::modell_ordner();
        ui.horizontal(|ui| {
            if haupt_oder_knopf(ui, dran, true, symbol::SUCHEN, "Modelle suchen").clicked() {
                self.modelle_suchen();
            }
            if knopf(ui, self.ordner.frei(), Some(symbol::ORDNER), "Anderer Ordner …").clicked() {
                self.ordner.oeffnen(Zweck::Modelle);
            }
            if symbolknopf(ui, true, symbol::ORDNER_OEFFNEN, "Ordner im Explorer öffnen").clicked() {
                system::im_explorer(&ordner);
            }
            ui.hyperlink_to("GGUF-Modelle bei Hugging Face", "https://huggingface.co/models?library=gguf&sort=trending");
        });
        hinweis(ui, format!("Ordner: {}", ordner.display()));
        if self.einst.hilfe && anzahl == 0 {
            groessenhilfe(ui);
        }
        self.neue_modelle(ui);
        self.startmodelle(ui);
    }

    /// Hinweis ueber der Modellansicht, solange llama.cpp fehlt
    pub(super) fn llama_fehlt(&mut self, ui: &mut egui::Ui) {
        if llamacpp::server_finden().is_some() {
            return;
        }
        karte(ui, |ui| {
            ui.horizontal(|ui| {
                punkt(ui, Ton::Warnung);
                ui.label("llama.cpp ist nicht installiert, ohne es startet kein Modell.");
                rechts(ui, |ui| {
                    if knopf(ui, true, Some(symbol::HERUNTERLADEN), "Zur Installation").clicked() {
                        self.ansicht = Ansicht::Einstellungen;
                    }
                });
            });
        });
    }
}

/// Welche Modellgroesse passt zu dieser Grafikkarte? Faustregel: Datei etwa 3 GB kleiner als der Grafikspeicher
fn groessenhilfe(ui: &mut egui::Ui) {
    let gpu = Speicher::jetzt().gpu_gesamt / 1024.0;
    let text = if gpu > 0.0 {
        let datei = (gpu - 3.0).max(2.0);
        format!("Deine Grafikkarte hat {gpu:.0} GB. Such eine Datei mit höchstens etwa {datei:.0} GB, am besten mit „Q4_K_M“ im Namen.")
    } else {
        "Es wurde keine NVIDIA-Grafikkarte gefunden. Nimm für den Anfang ein kleines Modell mit höchstens 4 GB.".into()
    };
    ui.horizontal(|ui| {
        info_symbol(ui, 15.0);
        ui.add(egui::Label::new(text).wrap());
    });
}

/// Karte mit Nummer (oder Haken), Titel und Inhalt
fn schritt(ui: &mut egui::Ui, nr: &str, fertig: bool, name: &str, text: &str, inhalt: impl FnOnce(&mut egui::Ui)) {
    karte(ui, |ui| {
        ui.horizontal(|ui| {
            nummer(ui, nr, fertig);
            ui.add_space(4.0);
            titel_einfach(ui, name);
        });
        ui.horizontal(|ui| {
            ui.add_space(36.0);
            ui.vertical(|ui| {
                hinweis(ui, text);
                inhalt(ui);
            });
        });
    });
}
