//! Dialogfenster: neues Profil, Profil loeschen.

use super::App;
use super::elemente::*;
use crate::konfig;
use eframe::egui;

impl App {
    pub(super) fn dialoge(&mut self, ctx: &egui::Context) {
        // Modell passt nicht: erklaeren, bevor der PC lahmt
        if let Some((befehl, kontext)) = self.startfrage.take() {
            let rahmen = egui::Frame::popup(&ctx.global_style()).inner_margin(20).corner_radius(12);
            let mut entschieden = false;
            let mut starten = false;
            let antwort = egui::Modal::new(egui::Id::unique("startfrage")).frame(rahmen).show(ctx, |ui| {
                ui.set_max_width(460.0);
                titel_einfach(ui, "Das Modell passt nicht in den freien Grafikspeicher");
                ui.label("Es startet dann meistens gar nicht, oder es wird sehr langsam und bremst den ganzen PC. Das kannst du tun:");
                if kontext >= 2048 {
                    ui.label(format!("• Den Kontext auf höchstens {}K stellen", kontext / 1024));
                }
                ui.label("• Spiele und andere Programme schließen, die die Grafikkarte benutzen");
                ui.label("• Ein kleineres Modell nehmen, oder dasselbe in einer kleineren Fassung (Q4 statt Q6)");
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if kontext >= 2048 && hauptknopf(ui, true, symbol::HAKEN, &format!("Kontext auf {}K stellen", kontext / 1024)).clicked()
                    {
                        self.profil.kontext = kontext;
                        entschieden = true;
                    }
                    starten = knopf(ui, true, None, "Trotzdem starten").clicked();
                    entschieden |= knopf(ui, true, None, "Abbrechen").clicked();
                });
            });
            if starten {
                let _ = self.kern.send(befehl);
            } else if !entschieden && !antwort.should_close() {
                self.startfrage = Some((befehl, kontext));
            }
        }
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
    }
}
