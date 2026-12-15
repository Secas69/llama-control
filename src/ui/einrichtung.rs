//! Erster Start: llama.cpp, Modelle, LiteLLM und ComfyUI in vier Schritten. Dazu die Auswahl gefundener Modelle,
//! die auch spaeter „Modelle suchen“ benutzt.

use super::elemente::*;
use super::ordner::Zweck;
use super::{Ansicht, App};
use crate::konfig::{self, Modell};
use crate::{comfy, litellm, system};
use eframe::egui::{self, RichText};

impl App {
    pub(super) fn einrichtung(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().id_salt("einrichtung").auto_shrink([false, false]).show(ui, |ui| {
            ui.heading("Willkommen bei Llama Control");
            ui.label("Damit laufen Sprachmodelle wie ChatGPT auf deinem eigenen PC, ohne Konto und ohne dass etwas ins Internet geht.");
            hinweis(ui, "Zwei Schritte sind nötig, die beiden anderen kannst du jederzeit später nachholen.");
            ui.add_space(8.0);

            let llama = self.llamacpp.installiert();
            schritt(ui, "1", llama, "llama.cpp", "Der Motor: Dieses kostenlose Programm führt die Sprachmodelle aus. „Installieren“ holt die passende Fassung für deine Grafikkarte.", |ui| {
                if llama {
                    hinweis(ui, format!("{} in {}", self.llamacpp.version(), konfig::llama_ordner().display()));
                    return;
                }
                let frei = self.llamacpp.vorgang.frei() && self.ordner.frei();
                let w = installzeile(ui, frei, true, &konfig::llama_ordner(), &self.llamacpp.angebot().unwrap_or_default());
                if w.installieren {
                    self.llamacpp.installieren();
                }
                if w.anderer_ordner {
                    self.ordner.oeffnen(Zweck::LlamaCpp);
                }
                vorgang_zeile(ui, &self.llamacpp.vorgang);
            });

            let modelle = !self.daten.modelle.is_empty();
            schritt(ui, "2", modelle, "Modelle", "Das Wissen: Ein Modell ist eine große Datei mit der Endung .gguf. Leg sie in den Ordner unten und klick auf „Modelle suchen“.", |ui| {
                if modelle {
                    hinweis(ui, format!("{} in der Liste", self.daten.modelle.len()));
                }
                let pfad = konfig::modell_ordner();
                ui.horizontal(|ui| {
                    let suchen = if modelle || !llama {
                        knopf(ui, true, Some(symbol::SUCHEN), "Modelle suchen")
                    } else {
                        hauptknopf(ui, true, symbol::SUCHEN, "Modelle suchen")
                    };
                    if suchen.clicked() {
                        self.modelle_suchen();
                    }
                    if knopf(ui, self.ordner.frei(), Some(symbol::ORDNER), "Anderer Ordner …").clicked() {
                        self.ordner.oeffnen(Zweck::Modelle);
                    }
                    if symbolknopf(ui, true, symbol::ORDNER_OEFFNEN, "Ordner im Explorer öffnen").clicked() {
                        let _ = std::fs::create_dir_all(&pfad);
                        let _ = std::process::Command::new("explorer").arg(&pfad).spawn();
                    }
                    ui.hyperlink_to("GGUF-Modelle bei Hugging Face", "https://huggingface.co/models?library=gguf&sort=trending");
                });
                hinweis(ui, format!("Ordner: {}", pfad.display()));
                if self.einst.hilfe && !modelle {
                    modell_hilfe(ui);
                }
                self.funde(ui);
            });

            let (proxy, bilder) = (litellm::eingerichtet(), comfy::eingerichtet());
            let text = "Freiwillig: verbindet andere Programme wie OpenCode mit deinen Modellen. Zum Chatten im Browser brauchst du es nicht.";
            schritt(ui, "3", proxy, "LiteLLM", text, |ui| self.dienste.litellm_einrichten(ui, &self.z, &mut self.ordner, false));
            let text = "Freiwillig: erzeugt Bilder aus Text. Braucht etwa 14 GB Platz, die Bildmodelle kommen noch dazu.";
            schritt(ui, "4", bilder, "ComfyUI", text, |ui| self.dienste.comfy_einrichten(ui, &self.z, &mut self.ordner, false));

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if hauptknopf(ui, modelle, symbol::START, "Los geht’s")
                    .on_disabled_hover_text("Wähle zuerst mindestens ein Modell aus")
                    .clicked()
                {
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

    /// Hinweis ueber der Modellansicht, solange llama.cpp fehlt
    pub(super) fn llama_fehlt(&mut self, ui: &mut egui::Ui) {
        if system::llama_server_finden().is_some() {
            return;
        }
        karte(ui, |ui| {
            ui.horizontal(|ui| {
                punkt(ui, Ton::Warnung);
                ui.label("llama.cpp ist nicht installiert, ohne es startet kein Modell.");
                rechts(ui, |ui| {
                    if knopf(ui, true, Some(symbol::HERUNTERLADEN), "Zur Installation").clicked() {
                        self.ansicht = Ansicht::LlamaCpp;
                    }
                });
            });
        });
    }

    /// Im Modellordner nach neuen GGUF-Dateien suchen; beim ersten Mal sind alle angehakt
    pub(super) fn modelle_suchen(&mut self) {
        let funde = konfig::bibliothek_durchsuchen(&self.daten.modelle);
        let erste = self.daten.modelle.is_empty();
        self.bibliothek = Some(funde.into_iter().map(|p| (p, erste)).collect());
    }

    /// Gefundene Dateien zum Anhaken, bis sie uebernommen oder verworfen sind
    pub(super) fn funde(&mut self, ui: &mut egui::Ui) {
        let Some(mut funde) = self.bibliothek.take() else { return };
        ui.add_space(4.0);
        let ordner = konfig::modell_ordner();
        if funde.is_empty() {
            ui.horizontal(|ui| {
                punkt(ui, Ton::Warnung);
                hinweis(ui, format!("Keine neuen GGUF-Dateien unter {}.", ordner.display()));
                if knopf(ui, self.ordner.frei(), Some(symbol::ORDNER), "Anderer Ordner").clicked() {
                    self.ordner.oeffnen(Zweck::Modelle);
                }
                if knopf(ui, true, None, "Schließen").clicked() {
                    return;
                }
                self.bibliothek = Some(Vec::new());
            });
            return;
        }
        let anzahl = funde.iter().filter(|f| f.1).count();
        hinweis(ui, format!("{} neue Dateien unter {}", funde.len(), ordner.display()));
        egui::ScrollArea::vertical().id_salt("funde").max_height(280.0).show(ui, |ui| {
            ui.set_width(ui.available_width());
            for (p, an) in funde.iter_mut() {
                let kurz = p.strip_prefix(&ordner).unwrap_or(p).display().to_string();
                let gb = std::fs::metadata(&*p).map_or(0.0, |m| m.len() as f64 / 1_048_576.0);
                ui.horizontal(|ui| {
                    ui.checkbox(an, RichText::new(kurz));
                    hinweis(ui, format!("{} GB", system::gb(gb)));
                });
            }
        });
        ui.horizontal(|ui| {
            if hauptknopf(ui, anzahl > 0, symbol::PLUS, &format!("{anzahl} übernehmen")).clicked() {
                self.funde_uebernehmen(&funde);
                return;
            }
            if knopf(ui, true, None, "Abbrechen").clicked() {
                return;
            }
            self.bibliothek = Some(funde);
        });
    }

    fn funde_uebernehmen(&mut self, funde: &[(std::path::PathBuf, bool)]) {
        let erste = self.daten.modelle.is_empty();
        let neu: Vec<Modell> = funde.iter().filter(|(_, an)| *an).map(|(p, _)| konfig::modell_aus_datei(p, &self.daten.modelle)).collect();
        let n = neu.len();
        self.daten.modelle.extend(neu);
        match konfig::modelle_speichern(&self.daten) {
            Ok(()) => self.melden(format!("{n} Modelle aufgenommen.")),
            Err(e) => self.melden(format!("modelle.json nicht geschrieben: {e}")),
        }
        if erste {
            self.modell_waehlen(0);
        }
        // LiteLLM soll die neuen Modelle auch anbieten
        self.kontext_weitergeben();
    }

    /// Antwort des Ordnerdialogs umsetzen
    pub(super) fn ordner_gewaehlt(&mut self, zweck: Zweck, pfad: std::path::PathBuf) {
        let text = pfad.to_string_lossy().into_owned();
        match zweck {
            Zweck::Modelle => {
                self.einst = konfig::ordner_setzen(|e| e.modell_ordner = text);
                self.modelle_suchen();
            }
            Zweck::LlamaCpp => {
                self.einst = konfig::ordner_setzen(|e| e.llama_ordner = text);
                let l = self.llamacpp.clone();
                std::thread::spawn(move || {
                    l.lokal_lesen();
                    // welche Pakete noetig sind, haengt vom Ordner ab
                    l.pruefen();
                    if !l.installiert() {
                        l.vorgang.melden(Ok("Dort liegt noch kein llama.cpp, „Installieren“ legt es dort an.".into()));
                    }
                });
            }
            Zweck::LiteLLM => {
                self.einst = konfig::ordner_setzen(|e| e.litellm_ordner = text);
                self.dienste.litellm_ordner_gewaehlt(&self.z);
            }
            Zweck::ComfyUI => self.dienste.comfy_ordner_gewaehlt(&self.z, pfad),
            Zweck::ComfyModelle => self.dienste.comfy_modelle_gewaehlt(&pfad),
        }
    }
}

/// Welche Modellgroesse passt zu dieser Grafikkarte? Faustregel: Datei etwa 3 GB kleiner als der Grafikspeicher
fn modell_hilfe(ui: &mut egui::Ui) {
    let gb = system::gpu().map(|g| g.gesamt / 1024.0);
    let text = match gb {
        Some(gb) => format!(
            "Deine Grafikkarte hat {gb:.0} GB. Such eine Datei mit höchstens etwa {:.0} GB, am besten mit „Q4_K_M“ im Namen.",
            (gb - 3.0).max(2.0)
        ),
        None => "Es wurde keine NVIDIA-Grafikkarte gefunden. Nimm für den Anfang ein kleines Modell mit höchstens 4 GB.".into(),
    };
    ui.horizontal(|ui| {
        let farbe = farben(ui).akzent;
        ui.label(icon(symbol::INFO).size(15.0).color(farbe));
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
