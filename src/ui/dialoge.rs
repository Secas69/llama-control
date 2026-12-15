//! Rueckfragen, die das Fenster solange blockieren. Escape und ein Klick daneben brechen ab.

use super::App;
use super::elemente::*;
use crate::konfig;
use eframe::egui;

pub enum Dialog {
    /// Das Modell passt nicht; mit diesem Kontext wuerde es passen
    PasstNicht {
        kontext: u32,
    },
    /// mit dem Namen, der gerade getippt wird
    NeuesProfil(String),
    ProfilLoeschen,
}

impl App {
    pub(super) fn dialog_zeigen(&mut self, ctx: &egui::Context) {
        let Some(dialog) = self.dialog.take() else { return };
        let rahmen = egui::Frame::popup(&ctx.global_style()).inner_margin(20).corner_radius(12);
        let antwort = egui::Modal::new(egui::Id::unique("dialog")).frame(rahmen).show(ctx, |ui| {
            ui.set_max_width(460.0);
            // jeder gibt sich selbst zurueck, solange er offen bleiben soll
            match dialog {
                Dialog::PasstNicht { kontext } => self.passt_nicht(ui, kontext),
                Dialog::NeuesProfil(name) => self.neues_profil(ui, name),
                Dialog::ProfilLoeschen => self.profil_loeschen(ui),
            }
        });
        if !antwort.should_close() {
            self.dialog = antwort.inner;
        }
    }

    /// Erklaeren, bevor der PC lahmt
    fn passt_nicht(&mut self, ui: &mut egui::Ui, kontext: u32) -> Option<Dialog> {
        titel_einfach(ui, "Das Modell passt nicht in den freien Grafikspeicher");
        ui.label("Es startet dann meistens gar nicht, oder es wird sehr langsam und bremst den ganzen PC. Das kannst du tun:");
        let kuerzen = kontext >= 2048;
        if kuerzen {
            ui.label(format!("• Den Kontext auf höchstens {}K stellen", kontext / 1024));
        }
        ui.label("• Spiele und andere Programme schließen, die die Grafikkarte benutzen");
        ui.label("• Ein kleineres Modell nehmen, oder dasselbe in einer kleineren Fassung (Q4 statt Q6)");
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if kuerzen && hauptknopf(ui, true, symbol::HAKEN, &format!("Kontext auf {}K stellen", kontext / 1024)).clicked() {
                self.profil.kontext = kontext;
                return None;
            }
            if knopf(ui, true, None, "Trotzdem starten").clicked() {
                self.starten(&self.z.lesen());
                return None;
            }
            let abbrechen = knopf(ui, true, None, "Abbrechen").clicked();
            (!abbrechen).then_some(Dialog::PasstNicht { kontext })
        })
        .inner
    }

    fn neues_profil(&mut self, ui: &mut egui::Ui, mut name: String) -> Option<Dialog> {
        titel_einfach(ui, "Neues Profil");
        hinweis(ui, "Es übernimmt die Werte, die gerade im Fenster stehen.");
        let breite = ui.available_width();
        let feld = textfeld(ui, &mut name, breite, "Name, z. B. Lange Texte");
        let gueltig = konfig::profilname_gueltig(&name);
        let eingabe = feld.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if ui.memory(|m| m.focused().is_none()) {
            feld.request_focus(); // gleich lostippen
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let anlegen = hauptknopf(ui, gueltig, symbol::HAKEN, "Anlegen").clicked();
            if gueltig && (anlegen || eingabe) {
                self.profil_anlegen(name.trim());
                return None;
            }
            let abbrechen = knopf(ui, true, None, "Abbrechen").clicked();
            (!abbrechen).then_some(Dialog::NeuesProfil(name))
        })
        .inner
    }

    fn profil_anlegen(&mut self, name: &str) {
        let Some(m) = self.modell().cloned() else { return };
        self.profil.name = name.to_string();
        if let Err(e) = konfig::profil_speichern(&m, &self.profil) {
            return self.melden(format!("Profil nicht angelegt: {e}"));
        }
        self.profil_gespeichert = self.profil.clone();
        self.profile = konfig::profile_liste(&m);
        self.profil_merken(&m.id, Some(name.to_string()));
        self.melden(format!("Profil „{name}“ angelegt."));
    }

    fn profil_loeschen(&mut self, ui: &mut egui::Ui) -> Option<Dialog> {
        titel_einfach(ui, "Profil löschen");
        ui.label(format!("Profil „{}“ wirklich löschen?", self.profil.name));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if hauptknopf(ui, true, symbol::PAPIERKORB, "Löschen").clicked() {
                if let Some(m) = self.modell().cloned() {
                    let _ = konfig::profil_loeschen(&m, &self.profil.name);
                    self.profil_merken(&m.id, None);
                    self.modell_waehlen(self.gewaehlt);
                }
                return None;
            }
            let abbrechen = knopf(ui, true, None, "Abbrechen").clicked();
            (!abbrechen).then_some(Dialog::ProfilLoeschen)
        })
        .inner
    }
}
