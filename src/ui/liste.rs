//! Linke Spalte: die Modelle.

use super::App;
use super::elemente::*;
use super::ordner::Zweck;
use crate::analyse::Analyse;
use crate::kern::Zustand;
use crate::konfig;
use crate::speicher::gb;
use eframe::egui::{self, Color32, RichText, Vec2};

impl App {
    pub(super) fn modellliste(&mut self, ui: &mut egui::Ui, z: &Zustand) {
        let rahmen = egui::Frame::new().inner_margin(8);
        egui::Panel::bottom("liste_fuss").show_separator_line(false).frame(rahmen).show(ui, |ui| self.listenfuss(ui));
        self.hilfsmodell_liste(ui);
        let mut wahl = None;
        egui::ScrollArea::vertical().id_salt("liste_scroll").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            for (i, m) in self.daten.modelle.iter().enumerate() {
                let laeuft = z.laeuft && z.modell_id.as_ref() == Some(&m.id);
                let ton = laeuft.then_some(if !z.bereit {
                    Ton::Warnung
                } else if z.schlaeft {
                    Ton::Aus
                } else {
                    Ton::Gut
                });
                let zustand = if self.fehlend.contains(&m.id) { Eintrag::Fehlt } else { Eintrag::Da(self.analysen.gelungene(m), ton) };
                let gewaehlt = i == self.gewaehlt && self.hilfsmodell.is_none();
                if eintrag(ui, &m.id, m.anzeige(), zustand, gewaehlt).clicked() {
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

/// Was ein Modell kann oder wie es gebaut ist: kurze Marke und Erklaerung
fn merkmale(a: &Analyse) -> Vec<(String, String)> {
    let gesamt = gb(a.gewichte_mib() + a.ple_mib);
    let mut aus = vec![(
        format!("{gesamt} GB"),
        "So groß ist das Modell. Am schnellsten läuft es, wenn es ganz in den Speicher der Grafikkarte passt.".to_string(),
    )];
    let mut wenn = |da: bool, marke: &str, text: &str| {
        if da {
            aus.push((marke.into(), text.into()));
        }
    };
    wenn(
        a.ist_moe(),
        "MoE",
        "Mixture of Experts: Das Modell besteht aus vielen Spezialisten, von denen für jedes Wort nur wenige rechnen. \
         Deshalb ist es für seine Größe schnell und kann zum Teil im Arbeitsspeicher liegen.",
    );
    wenn(
        !a.engramme.is_empty(),
        "Engram",
        "Eine große Nachschlagetabelle für häufige Wortfolgen. Sie wird bei Bedarf von der SSD gelesen und braucht keinen Grafikspeicher.",
    );
    wenn(
        a.hat_mtp,
        "MTP",
        "Multi-Token Prediction: Das Modell rät mehrere Wörter auf einmal und prüft sie dann. \
         Die Antwort kommt dadurch schneller, der Inhalt bleibt gleich gut.",
    );
    wenn(
        a.mmproj_mib > 0.0,
        "Bild",
        "Das Modell versteht auch Bilder: Du kannst im Chat Fotos oder Bildschirmfotos anhängen. Erzeugen kann es keine.",
    );
    aus
}

/// Was ein Listeneintrag ausser dem Namen zeigt
#[derive(Clone, Copy)]
pub(super) enum Eintrag<'a> {
    /// gelesene Merkmale und der Punkt, wenn es laeuft
    Da(Option<&'a Analyse>, Option<Ton>),
    /// Aufgabe mit Erklaerung und der Punkt, wenn es laeuft
    Hilfsmodell((&'a str, &'a str), Option<Ton>),
    /// die Datei ist nicht mehr da
    Fehlt,
}

/// Ein Modell in der Liste: Name und Merkmale, ganz anklickbar
pub(super) fn eintrag(ui: &mut egui::Ui, id: &str, name: &str, zustand: Eintrag, gewaehlt: bool) -> egui::Response {
    let (analyse, laeuft) = match zustand {
        Eintrag::Da(analyse, laeuft) => (analyse, laeuft),
        Eintrag::Hilfsmodell(_, laeuft) => (None, laeuft),
        Eintrag::Fehlt => (None, None),
    };
    let f = farben(ui);
    let id = ui.make_persistent_id(("modell", id));
    let beruehrt = ui.ctx().read_response(id).is_some_and(|r| r.hovered());
    let flaeche = if gewaehlt || beruehrt { f.karte } else { Color32::TRANSPARENT };
    let rand = egui::Margin { left: 14, right: 8, top: 8, bottom: 10 };
    let mut erklaerungen: Vec<(egui::Rect, String)> = Vec::new();
    let rahmen = egui::Frame::new().fill(flaeche).corner_radius(8).inner_margin(rand).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.style_mut().interaction.selectable_labels = false;
        ui.spacing_mut().item_spacing.y = 8.0;
        textzeile(ui, |ui| {
            if let Some(ton) = laeuft {
                punkt(ui, ton);
            }
            if let Eintrag::Hilfsmodell((kurz, text), _) = zustand {
                // eine Zeile: Name links, Aufgabe rechts
                rechts(ui, |ui| {
                    erklaerungen.push((marke(ui, kurz).rect, text.to_string()));
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add(egui::Label::new(if gewaehlt { fett(name) } else { RichText::new(name) }).truncate());
                    });
                });
                return;
            }
            let text = if gewaehlt { fett(name) } else { RichText::new(name) };
            ui.add(egui::Label::new(text).wrap());
        });
        if matches!(zustand, Eintrag::Fehlt) {
            meldung(ui, Ton::Warnung, "Datei fehlt");
        }
        if let Some(a) = analyse {
            marken(ui, |ui| {
                for (name, text) in merkmale(a) {
                    erklaerungen.push((marke(ui, &name).rect, text));
                }
            });
        }
    });
    let rect = rahmen.response.rect;
    if gewaehlt {
        let strich = egui::Rect::from_center_size(egui::pos2(rect.left() + 3.0, rect.center().y), Vec2::new(3.0, 22.0));
        ui.painter().rect_filled(strich, 1.5, f.akzent);
    }
    let mut r = ui.interact(rect, id, egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    // der ganze Eintrag faengt die Maus, deshalb gehoert der Hinweis einer Marke zu ihm
    let maus = r.hover_pos();
    if let Some((_, text)) = erklaerungen.into_iter().find(|(marke, _)| maus.is_some_and(|m| marke.contains(m))) {
        r = r.on_hover_text(text);
    }
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, gewaehlt, name));
    r
}
