//! Dialogfenster: neues Profil, Profil loeschen, Bibliothek.

use super::App;
use crate::konfig::{self, Modell};
use eframe::egui;

impl App {
    pub(super) fn dialoge(&mut self, ctx: &egui::Context) {
        // Neues Profil
        if let Some(mut name) = self.neu_name.take() {
            let mut offen = true;
            let mut fertig = false;
            egui::Window::new("Neues Profil").collapsible(false).resizable(false).open(&mut offen).show(ctx, |ui| {
                ui.label("Name (übernimmt die aktuellen Werte):");
                let r = ui.text_edit_singleline(&mut name);
                r.request_focus();
                if ui.button("Anlegen").clicked() || ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    fertig = true;
                }
            });
            if fertig && konfig::profilname_gueltig(&name) {
                if let Some(m) = self.modell().cloned() {
                    self.profil.name = name.trim().to_string();
                    if konfig::profil_speichern(&m, &self.profil).is_ok() {
                        self.profil_gespeichert = self.profil.clone();
                        self.profile = konfig::profile_liste(&m);
                        self.profil_merken(&m.id, Some(self.profil.name.clone()));
                        self.melden(format!("Profil „{}“ angelegt.", self.profil.name));
                    }
                }
            } else if offen && !fertig {
                self.neu_name = Some(name);
            }
        }
        // Profil loeschen
        if self.loeschen_frage {
            let mut offen = true;
            let mut ja = false;
            egui::Window::new("Profil löschen").collapsible(false).resizable(false).open(&mut offen).show(ctx, |ui| {
                ui.label(format!("Profil „{}“ wirklich löschen?", self.profil.name));
                ui.horizontal(|ui| {
                    if ui.button("Löschen").clicked() {
                        ja = true;
                    }
                });
            });
            if ja {
                if let Some(m) = self.modell().cloned() {
                    let _ = konfig::profil_loeschen(&m, &self.profil.name);
                    let i = self.gewaehlt;
                    self.profil_merken(&m.id, None);
                    self.modell_waehlen(i);
                }
                self.loeschen_frage = false;
            } else {
                self.loeschen_frage = offen;
            }
        }
        // Bibliothek
        if let Some(mut funde) = self.bibliothek.take() {
            let mut offen = true;
            let mut uebernehmen = false;
            egui::Window::new("Bibliothek").collapsible(false).default_width(640.0).open(&mut offen).show(ctx, |ui| {
                if funde.is_empty() {
                    ui.label(format!("Keine neuen GGUF-Dateien unter {}.", konfig::modell_ordner().display()));
                    return;
                }
                ui.label("Neue GGUF-Dateien – anhaken, was in die Liste soll:");
                egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                    for (p, an) in funde.iter_mut() {
                        ui.checkbox(an, p.to_string_lossy());
                    }
                });
                if ui.button("Übernehmen").clicked() {
                    uebernehmen = true;
                }
            });
            if uebernehmen {
                let neu: Vec<Modell> = funde.iter().filter(|(_, an)| *an).map(|(p, _)| konfig::modell_aus_datei(p)).collect();
                let n = neu.len();
                self.daten.modelle.extend(neu);
                match konfig::modelle_speichern(&self.daten) {
                    Ok(()) => self.melden(format!("{n} Modell(e) in modelle.json übernommen.")),
                    Err(e) => self.melden(format!("modelle.json nicht geschrieben: {e}")),
                }
            } else if offen {
                self.bibliothek = Some(funde);
            }
        }
    }
}
