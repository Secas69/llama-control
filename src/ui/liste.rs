//! Linke Spalte: die Modelle.

use super::App;
use super::elemente::*;
use super::ordner::Zweck;
use crate::analyse::Analyse;
use crate::kern::Zustand;
use crate::konfig::{self, Modell};
use crate::speicher::gb;
use eframe::egui::{self, Color32, RichText, Vec2};

impl App {
    pub(super) fn modellliste(&mut self, ui: &mut egui::Ui, z: &Zustand) {
        let rahmen = egui::Frame::new().inner_margin(8);
        egui::Panel::bottom("liste_fuss").show_separator_line(false).frame(rahmen).show(ui, |ui| self.listenfuss(ui));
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

    /// Neue Modelle aufnehmen, Modellordner, Liste neu lesen
    fn listenfuss(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let suchen = knopf(ui, true, Some(symbol::PLUS), "Modelle suchen");
            if suchen.on_hover_text("neue GGUF-Dateien in die Liste aufnehmen oder ein kleines Modell herunterladen").clicked() {
                self.modelle_suchen();
            }
            let ordner = format!("Modellordner ändern\n{}", konfig::modell_ordner().display());
            if symbolknopf(ui, self.ordner.frei(), symbol::ORDNER, &ordner).clicked() {
                self.ordner.oeffnen(Zweck::Modelle);
            }
            if symbolknopf(ui, true, symbol::NEU_LADEN, "Modelle, Messwerte und Profile neu von der Platte lesen").clicked() {
                self.neu_einlesen();
            }
        });
    }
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
