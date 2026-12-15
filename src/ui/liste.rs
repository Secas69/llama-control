//! Linke Spalte: die Modelle und darunter, was fuer alle gilt.

use super::App;
use super::elemente::*;
use super::hilfe;
use super::ordner::Zweck;
use crate::analyse::Analyse;
use crate::kern::Zustand;
use crate::konfig::{self, Modell};
use crate::speicher::gb;
use crate::{system, weiche};
use eframe::egui::{self, Color32, RichText, Vec2};
use std::path::Path;

impl App {
    pub(super) fn modellliste(&mut self, ui: &mut egui::Ui, z: &Zustand) {
        let rahmen = egui::Frame::new().inner_margin(8);
        egui::Panel::bottom("liste_fuss").show_separator_line(false).frame(rahmen).show(ui, |ui| self.fuer_alle_modelle(ui));
        let mut wahl = None;
        egui::ScrollArea::vertical().id_salt("liste_scroll").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            for (i, m) in self.daten.modelle.iter().enumerate() {
                let laeuft = z.laeuft && z.modell_id.as_ref() == Some(&m.id);
                let ton = laeuft.then_some(if z.bereit { Ton::Gut } else { Ton::Warnung });
                if eintrag(ui, m, self.analysen.gelungene(m), i == self.gewaehlt, ton).clicked() {
                    wahl = Some(i);
                }
            }
        });
        if let Some(i) = wahl {
            self.modell_waehlen(i);
        }
        self.analysen.weiterlesen(&self.daten.modelle);
    }

    /// Automatisches Laden und Entladen, Suche nach neuen Modellen
    fn fuer_alle_modelle(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let mut auto = weiche::auto_laden();
            if schalter(ui, &mut auto, "Bei Anfragen laden").changed() {
                weiche::auto_laden_setzen(auto, &self.z);
            }
            hilfe::info(ui, "Bei Anfragen laden");
        });
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let mut an = self.einst.websuche;
            if schalter(ui, &mut an, "Websuche im Chat").changed() {
                self.einstellen(|e| e.websuche = an);
            }
            hilfe::info(ui, "Websuche im Chat");
        });
        ui.horizontal(|ui| {
            hinweis(ui, "Agent-Modus");
            hilfe::info(ui, "Agent-Modus");
            let wahl = [("aus", "aus"), ("ordner", "nur ein Ordner"), ("lesen", "überall lesen"), ("alles", "darf alles")];
            let mut dateien = self.einst.dateien.clone();
            let anzeige = wahl.iter().find(|w| w.0 == dateien).map_or("aus", |w| w.1);
            if klappliste(ui, "dateien", 150.0, &mut dateien, anzeige, wahl.map(|(w, text)| (w.to_string(), text.to_string()))) {
                self.einstellen(|e| e.dateien = dateien);
            }
        });
        if self.einst.dateien != "aus" {
            hinweis(ui, "Arbeitsordner, hier legt das Modell Dateien ab:");
            ui.horizontal(|ui| {
                let ordner = konfig::arbeitsordner(&self.einst);
                gekuerzt(ui, RichText::new(pfadende(&ordner)).small(), ui.available_width() - 90.0)
                    .on_hover_text(ordner.display().to_string());
                if symbolknopf(ui, true, symbol::ORDNER_OEFFNEN, "Arbeitsordner im Explorer öffnen").clicked() {
                    let _ = std::fs::create_dir_all(&ordner);
                    system::im_explorer(&ordner);
                }
                if symbolknopf(ui, self.ordner.frei(), symbol::ORDNER, "Anderen Arbeitsordner wählen").clicked() {
                    self.ordner.oeffnen(Zweck::Arbeitsordner);
                }
            });
        }
        let gefahr = match (self.einst.dateien.as_str(), self.einst.websuche) {
            ("alles", _) => {
                Some("Das Modell kann Dateien ändern und Befehle ausführen. Lies jede Nachfrage im Chat, bevor du sie erlaubst.")
            }
            ("lesen" | "ordner", true) => Some("Mit der Websuche zusammen könnten Inhalte deiner Dateien nach außen gelangen."),
            _ => None,
        };
        if let Some(text) = gefahr {
            ui.label(RichText::new(text).small().color(Ton::Warnung.farbe(&farben(ui))));
        }
        let entladen = ui.horizontal(|ui| {
            hinweis(ui, "Entladen nach");
            hilfe::info(ui, "Entladen nach");
            let wahl = [(0, "nie"), (10, "10 Minuten"), (30, "30 Minuten"), (60, "1 Stunde"), (180, "3 Stunden")];
            let mut min = self.einst.entladen_nach_min;
            let anzeige = wahl.iter().find(|w| w.0 == min).map_or_else(|| format!("{min} Minuten"), |w| w.1.to_string());
            if klappliste(ui, "entladen", 130.0, &mut min, &anzeige, wahl.map(|(w, text)| (w, text.to_string()))) {
                self.einstellen(|e| e.entladen_nach_min = min);
            }
        });
        entladen
            .response
            .on_hover_text("Kommt so lange keine Anfrage, gibt das Modell den Grafikspeicher frei. Ebenso ComfyUI nach dem letzten Bild.");
        ui.horizontal(|ui| {
            let suchen = knopf(ui, true, Some(symbol::SUCHEN), "Modelle suchen");
            if suchen.on_hover_text("neue GGUF-Dateien in die Liste aufnehmen").clicked() {
                self.modelle_suchen();
            }
            let ordner = format!("Modellordner ändern\n{}", konfig::modell_ordner().display());
            if symbolknopf(ui, self.ordner.frei(), symbol::ORDNER, &ordner).clicked() {
                self.ordner.oeffnen(Zweck::Modelle);
            }
        });
    }
}

/// Das Ende eines langen Pfads, denn dort steht, welcher Ordner es ist
fn pfadende(pfad: &Path) -> String {
    let ganz = pfad.display().to_string();
    let teile: Vec<_> = pfad.iter().map(|t| t.to_string_lossy()).collect();
    if ganz.chars().count() <= 26 || teile.len() < 3 { ganz } else { format!("…\\{}", teile[teile.len() - 1]) }
}

/// Ein Modell in der Liste: Name und Merkmale, ganz anklickbar
fn eintrag(ui: &mut egui::Ui, m: &Modell, analyse: Option<&Analyse>, gewaehlt: bool, laeuft: Option<Ton>) -> egui::Response {
    let f = farben(ui);
    let id = ui.make_persistent_id(("modell", &m.id));
    let beruehrt = ui.ctx().read_response(id).is_some_and(|r| r.hovered());
    let flaeche = if gewaehlt || beruehrt { f.karte } else { Color32::TRANSPARENT };
    let rand = egui::Margin { left: 14, right: 8, top: 8, bottom: 10 };
    let rahmen = egui::Frame::new().fill(flaeche).corner_radius(8).inner_margin(rand).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.style_mut().interaction.selectable_labels = false;
        ui.spacing_mut().item_spacing.y = 8.0;
        textzeile(ui, |ui| {
            if let Some(ton) = laeuft {
                punkt(ui, ton);
            }
            let name = if gewaehlt { fett(m.anzeige()) } else { RichText::new(m.anzeige()) };
            ui.add(egui::Label::new(name).wrap());
        });
        if let Some(a) = analyse {
            marken(ui, |ui| {
                marke(ui, &format!("{} GB", gb(a.gewichte_mib() + a.ple_mib)));
                let merkmale = [("MoE", a.ist_moe()), ("Engram", !a.engramme.is_empty()), ("MTP", a.hat_mtp), ("Bild", a.mmproj_mib > 0.0)];
                for (name, _) in merkmale.iter().filter(|(_, da)| *da) {
                    marke(ui, name);
                }
            });
        }
    });
    let rect = rahmen.response.rect;
    if gewaehlt {
        let strich = egui::Rect::from_center_size(egui::pos2(rect.left() + 3.0, rect.center().y), Vec2::new(3.0, 22.0));
        ui.painter().rect_filled(strich, 1.5, f.akzent);
    }
    let r = ui.interact(rect, id, egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(m.anzeige());
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, gewaehlt, m.anzeige()));
    r
}
