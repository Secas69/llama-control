//! Bausteine der Oberflaeche: Texte, Karten, Knoepfe, Reiter, Balken und Eingabefelder.
//! Farben und Schriften kommen aus `stil`, die Erklaerungen hinter den Info-Symbolen aus `hilfe`.

pub use super::stil::{Ton, farben, symbol};

use super::hilfe;
use super::stil::{halbfett, rgb, symbole};
use crate::plan::{Plan, Teil};
use crate::speicher::gb;
use crate::vorgang::Vorgang;
use eframe::egui::{self, Color32, FontFamily, FontId, RichText, Stroke, Vec2};
use std::path::Path;
use std::sync::Arc;

// ---------------------------------------------------------------- Text

pub fn fett(text: impl Into<String>) -> RichText {
    RichText::new(text).family(halbfett())
}

/// Text in fester Zeichenbreite: Pfade, Adressen, Befehle
pub fn fest(text: impl Into<String>) -> RichText {
    RichText::new(text).monospace()
}

/// Ueberschrift einer Karte oder eines Abschnitts; mit Info-Symbol, wenn es eine Erklaerung gibt
pub fn titel(ui: &mut egui::Ui, text: impl Into<String>) {
    let text = text.into();
    if !hilfe::gibt_es(ui, &text) {
        titel_einfach(ui, text);
        return;
    }
    let inhalt = |ui: &mut egui::Ui| {
        titel_einfach(ui, text.as_str());
        hilfe::info(ui, &text);
    };
    // in einer laufenden Zeile nicht noch eine anfangen
    if ui.layout().is_horizontal() { inhalt(ui) } else { ui.horizontal(inhalt).inner }
}

/// Ueberschrift ohne Info-Symbol
pub fn titel_einfach(ui: &mut egui::Ui, text: impl Into<String>) -> egui::Response {
    ui.label(fett(text).size(17.0))
}

/// Beschriftung eines Felds oder Erklaerung
pub fn hinweis(ui: &mut egui::Ui, text: impl Into<String>) -> egui::Response {
    ui.label(RichText::new(text).small().weak())
}

/// Text in der Farbe seiner Bedeutung
pub fn meldung(ui: &mut egui::Ui, ton: Ton, text: impl Into<String>) -> egui::Response {
    let farbe = ton.farbe(&farben(ui));
    ui.label(RichText::new(text).color(farbe))
}

/// Zeile nur aus Text: niedriger als eine mit Knoepfen
pub fn textzeile<R>(ui: &mut egui::Ui, inhalt: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.scope(|ui| {
        ui.spacing_mut().interact_size.y = 20.0;
        ui.horizontal(inhalt).inner
    })
    .inner
}

/// Text, der ab `breite` mit … endet
pub fn gekuerzt(ui: &mut egui::Ui, text: RichText, breite: f32) -> egui::Response {
    ui.scope(|ui| {
        ui.set_max_width(breite);
        ui.add(egui::Label::new(text).truncate())
    })
    .inner
}

/// Ordner oder Datei in der laufenden Zeile; laesst `rest` Platz fuer die Knoepfe dahinter. Was nicht passt, steht im Hinweis.
pub fn pfadtext(ui: &mut egui::Ui, pfad: &Path, rest: f32) -> egui::Response {
    let breite = ui.available_width() - rest;
    gekuerzt(ui, fest(pfad.display().to_string()), breite)
}

/// Statuspunkt. Gezeichnet, weil das Zeichen „●“ in der Textschrift fehlt.
pub fn punkt(ui: &mut egui::Ui, ton: Ton) {
    let farbe = ton.farbe(&farben(ui));
    let (r, _) = ui.allocate_exact_size(Vec2::splat(10.0), egui::Sense::hover());
    ui.painter().circle_filled(r.center(), 4.5, farbe);
}

/// Symbol in der Akzentfarbe, vor einem Hinweis
pub fn info_symbol(ui: &mut egui::Ui, groesse: f32) {
    let farbe = farben(ui).akzent;
    ui.label(icon(symbol::INFO).size(groesse).color(farbe));
}

// ---------------------------------------------------------------- Flaechen und Zeilen

/// Abschnitt ueber die ganze Breite, ohne Kasten; vom vorigen trennt ihn eine feine Linie
pub fn karte<R>(ui: &mut egui::Ui, inhalt: impl FnOnce(&mut egui::Ui) -> R) -> R {
    if ui.min_rect().height() > 1.0 {
        ui.add_space(12.0);
        let linie = farben(ui).erhoben;
        let y = ui.cursor().top();
        ui.painter().hline(ui.max_rect().x_range(), y, Stroke::new(1.0, linie));
        ui.add_space(16.0);
    }
    ui.scope(|ui| {
        ui.set_width(ui.available_width());
        inhalt(ui)
    })
    .inner
}

/// Abschnitt, der sich auf- und zuklappen laesst; zugeklappt steht rechts eine Kurzfassung
pub fn klappkarte(ui: &mut egui::Ui, name: &str, kurz: &str, offen: bool, inhalt: impl FnOnce(&mut egui::Ui)) {
    klappkarte_mit_id(ui, name, name, kurz, offen, inhalt);
}

/// Dasselbe, wenn sich der Name aendern kann oder mehrfach vorkommt
pub fn klappkarte_mit_id(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    name: &str,
    kurz: &str,
    offen: bool,
    inhalt: impl FnOnce(&mut egui::Ui),
) {
    karte(ui, |ui| {
        let id = ui.make_persistent_id(("klappkarte", id));
        let mut auf = ui.data_mut(|d| *d.get_persisted_mut_or(id, offen));
        let mut symbol_rect = None;
        let kopf = ui
            .horizontal(|ui| {
                ui.label(icon(if auf { symbol::HOCH } else { symbol::RUNTER }).size(12.0).weak());
                titel_einfach(ui, name);
                symbol_rect = hilfe::info(ui, name).map(|r| r.rect);
                if !auf {
                    ui.add_space(4.0);
                    ui.add(egui::Label::new(RichText::new(kurz).small().weak()).truncate());
                }
                ui.allocate_space(Vec2::new(ui.available_width(), 1.0));
            })
            .response;
        // das Info-Symbol hat seinen eigenen Klick
        let maus = ui.input(|i| i.pointer.interact_pos());
        let auf_symbol = symbol_rect.zip(maus).is_some_and(|(r, m)| r.contains(m));
        let gespuer = if auf_symbol { egui::Sense::hover() } else { egui::Sense::click() };
        let mut r = ui.interact(kopf.rect, id.with("kopf"), gespuer);
        if !auf_symbol {
            r = r.on_hover_cursor(egui::CursorIcon::PointingHand);
        }
        if r.clicked() {
            auf = !auf;
            ui.data_mut(|d| d.insert_persisted(id, auf));
        }
        if auf {
            ui.add_space(8.0);
            inhalt(ui);
        }
    });
}

/// Oberste Zeile eines Programms: Name und Zustand links, Aktionen rechts
pub fn kopfzeile(ui: &mut egui::Ui, name: &str, ton: Ton, stand: &str, aktionen: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.set_min_height(36.0);
        ui.heading(name);
        ui.add_space(4.0);
        punkt(ui, ton);
        hinweis(ui, stand);
        rechts(ui, aktionen);
    });
}

/// Beschriftung links, Bedienelemente rechts; alle Zeilen eines Formulars fluchten
pub fn zeile<R>(ui: &mut egui::Ui, name: &str, inhalt: impl FnOnce(&mut egui::Ui) -> R) -> R {
    const SPALTE: f32 = 224.0;
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(Vec2::new(SPALTE, 32.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.set_min_width(SPALTE);
            ui.set_max_width(SPALTE);
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.label(RichText::new(name).weak());
            hilfe::info(ui, name);
        });
        inhalt(ui)
    })
    .inner
}

/// Zeile mit einem Ordner und „Ändern“; true nach einem Klick
pub fn ordnerzeile(ui: &mut egui::Ui, name: &str, ordner: &Path, an: bool) -> bool {
    zeile(ui, name, |ui| {
        pfadtext(ui, ordner, 120.0);
        knopf(ui, an, Some(symbol::ORDNER), "Ändern").clicked()
    })
}

/// Inhalt rechtsbuendig in der laufenden Zeile
pub fn rechts<R>(ui: &mut egui::Ui, inhalt: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), inhalt).inner
}

/// Nummer eines Schritts im Kreis; erledigt wird daraus ein gruener Haken
pub fn nummer(ui: &mut egui::Ui, nr: &str, fertig: bool) {
    let f = farben(ui);
    let (r, _) = ui.allocate_exact_size(Vec2::splat(28.0), egui::Sense::hover());
    let p = ui.painter();
    if fertig {
        p.circle_stroke(r.center(), 13.0, Stroke::new(1.5, f.gut));
        p.text(r.center(), egui::Align2::CENTER_CENTER, symbol::HAKEN, FontId::new(14.0, symbole()), f.gut);
    } else {
        p.circle_filled(r.center(), 13.5, f.erhoben);
        p.text(r.center(), egui::Align2::CENTER_CENTER, nr, FontId::new(15.0, halbfett()), f.text);
    }
}

// ---------------------------------------------------------------- Laufende Arbeit und Installation

/// Laufende Arbeit mit Fortschritt oder das Ergebnis der letzten; zeigt nichts, wenn es nichts gibt
pub fn vorgang_zeile(ui: &mut egui::Ui, v: &Vorgang) {
    let s = v.stand();
    if let Some(arbeit) = &s.arbeit {
        let fortschritt = s.fortschritt.filter(|f| f.1 > 0);
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(arbeit);
            if let Some((fertig, gesamt)) = fortschritt {
                hinweis(ui, format!("{} von {} MB", fertig / 1_048_576, gesamt / 1_048_576));
            }
        });
        if let Some((fertig, gesamt)) = fortschritt {
            let breite = ui.available_width().min(560.0);
            ui.add(fortschrittsbalken((fertig as f64 / gesamt as f64) as f32).desired_width(breite));
        }
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
    }
    match &s.ergebnis {
        Some(Ok(m)) if !m.is_empty() => {
            meldung(ui, Ton::Gut, m);
        }
        Some(Err(m)) => {
            meldung(ui, Ton::Fehler, m);
        }
        _ => {}
    }
}

pub fn fortschrittsbalken(anteil: f32) -> egui::ProgressBar {
    egui::ProgressBar::new(anteil).desired_height(6.0).corner_radius(3)
}

/// Was bei der Installation angeklickt wurde
#[derive(Default, Clone, Copy)]
pub struct InstallWahl {
    pub installieren: bool,
    pub anderer_ordner: bool,
}

/// „Installieren“ und „Anderer Ordner …“, darunter das Ziel. `haupt`: Hauptaktion, sonst (freiwillig) ein normaler Knopf
pub fn installzeile(ui: &mut egui::Ui, an: bool, haupt: bool, ziel: &Path, hinweis_text: &str) -> InstallWahl {
    let mut w = InstallWahl::default();
    ui.horizontal(|ui| {
        w.installieren = haupt_oder_knopf(ui, haupt, an, symbol::HERUNTERLADEN, "Installieren").clicked();
        let hilfe = "Liegt dort schon eine Installation, wird sie benutzt. Sonst ist es das Ziel für „Installieren“.";
        w.anderer_ordner = knopf(ui, an, Some(symbol::ORDNER), "Anderer Ordner …").on_hover_text(hilfe).clicked();
        hinweis(ui, hinweis_text);
    });
    hinweis(ui, format!("Ziel: {}", ziel.display()));
    w
}

// ---------------------------------------------------------------- Knoepfe

pub fn icon(zeichen: &str) -> RichText {
    RichText::new(zeichen).family(symbole())
}

fn knopf_text(ui: &egui::Ui, zeichen: Option<&str>, text: &str, familie: FontFamily, farbe: Color32) -> egui::text::LayoutJob {
    let groesse = egui::TextStyle::Button.resolve(ui.style()).size;
    let mut job = egui::text::LayoutJob::default();
    let format = |familie, groesse| egui::TextFormat {
        font_id: FontId::new(groesse, familie),
        color: farbe,
        valign: egui::Align::Center,
        ..Default::default()
    };
    if let Some(z) = zeichen {
        job.append(z, 0.0, format(symbole(), groesse - 1.5));
    }
    job.append(text, if zeichen.is_some() { 8.0 } else { 0.0 }, format(familie, groesse));
    job
}

/// Die eine Hauptaktion einer Ansicht
pub fn hauptknopf(ui: &mut egui::Ui, an: bool, zeichen: &str, text: &str) -> egui::Response {
    let f = farben(ui);
    let job = knopf_text(ui, Some(zeichen), text, halbfett(), Color32::WHITE);
    ui.add_enabled(an, egui::Button::new(job).fill(f.akzent_flaeche).stroke(Stroke::NONE))
}

/// Normaler Knopf, auf Wunsch mit Symbol
pub fn knopf(ui: &mut egui::Ui, an: bool, zeichen: Option<&str>, text: &str) -> egui::Response {
    let f = farben(ui);
    let job = knopf_text(ui, zeichen, text, FontFamily::Proportional, f.text);
    ui.add_enabled(an, egui::Button::new(job))
}

/// Hauptaktion, wenn sie gerade dran ist, sonst ein normaler Knopf
pub fn haupt_oder_knopf(ui: &mut egui::Ui, haupt: bool, an: bool, zeichen: &str, text: &str) -> egui::Response {
    if haupt { hauptknopf(ui, an, zeichen, text) } else { knopf(ui, an, Some(zeichen), text) }
}

/// Nebensaechlicher Knopf ohne Flaeche, nur Symbol; der Name steht im Hinweis
pub fn symbolknopf(ui: &mut egui::Ui, an: bool, zeichen: &str, name: &str) -> egui::Response {
    let farbe = farben(ui).text;
    symbolknopf_farbig(ui, an, zeichen, name, farbe)
}

pub fn symbolknopf_farbig(ui: &mut egui::Ui, an: bool, zeichen: &str, name: &str, farbe: Color32) -> egui::Response {
    let text = icon(zeichen).size(15.0).color(farbe);
    let knopf = egui::Button::new(text).frame_when_inactive(false).min_size(Vec2::splat(32.0));
    let r = ui.add_enabled(an, knopf).on_hover_text(name).on_disabled_hover_text(name);
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, an, name));
    r
}

// ---------------------------------------------------------------- Auswahl

/// Ein/Aus-Schalter
pub fn schalter(ui: &mut egui::Ui, an: &mut bool, text: &str) -> egui::Response {
    let f = farben(ui);
    let schrift = egui::TextStyle::Body.resolve(ui.style());
    let galley = ui.painter().layout(text.into(), schrift, f.text, (ui.available_width() - 52.0).max(60.0));
    let groesse = Vec2::new(52.0 + galley.size().x, galley.size().y.max(32.0));
    let (rect, mut r) = ui.allocate_exact_size(groesse, egui::Sense::click());
    if r.clicked() {
        *an = !*an;
        r.mark_changed();
    }
    let weg = ui.ctx().animate_bool_responsive(r.id, *an);
    let bahn = egui::Rect::from_center_size(egui::pos2(rect.left() + 21.0, rect.center().y), Vec2::new(40.0, 20.0));
    let p = ui.painter();
    if *an {
        p.rect_filled(bahn, 10.0, f.akzent_flaeche);
    } else {
        p.rect(bahn, 10.0, f.feld, Stroke::new(1.0, f.text_leise), egui::StrokeKind::Inside);
    }
    let x = egui::lerp(bahn.left() + 10.0..=bahn.right() - 10.0, weg);
    p.circle_filled(egui::pos2(x, bahn.center().y), if r.hovered() { 7.0 } else { 6.0 }, if *an { Color32::WHITE } else { f.text_leise });
    p.galley(egui::pos2(rect.left() + 52.0, rect.center().y - galley.size().y / 2.0), galley, f.text);
    let wert = *an;
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, wert, text));
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Auswahl unter wenigen Moeglichkeiten, alle auf einen Blick. Bei Texten genuegt `&str` in der Auswahl.
pub fn segmente<T: PartialEq<W> + From<W>, W: Copy>(ui: &mut egui::Ui, wert: &mut T, wahl: &[(W, &str)]) -> egui::Response {
    let f = farben(ui);
    let rahmen = egui::Frame::new().fill(f.feld).stroke(Stroke::new(1.0, f.linie)).corner_radius(8).inner_margin(2);
    let r = rahmen.show(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        ui.spacing_mut().interact_size.y = 28.0;
        ui.horizontal(|ui| {
            for (w, text) in wahl {
                let an = *wert == *w;
                let flaeche = if an { f.erhoben_hell } else { Color32::TRANSPARENT };
                let text = if an { fett(*text).color(f.text) } else { RichText::new(*text).color(f.text_leise) };
                if ui.add(egui::Button::new(text).fill(flaeche).stroke(Stroke::NONE)).clicked() {
                    *wert = T::from(*w);
                }
            }
        });
    });
    r.response
}

/// Auswahl aus einer Liste zum Aufklappen; true, wenn etwas anderes gewaehlt wurde
pub fn klappliste<T: PartialEq>(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    breite: f32,
    wert: &mut T,
    anzeige: &str,
    wahl: impl IntoIterator<Item = (T, String)>,
) -> bool {
    let mut geaendert = false;
    egui::ComboBox::from_id_salt(id).selected_text(anzeige).width(breite).truncate().show_ui(ui, |ui| {
        for (w, text) in wahl {
            geaendert |= ui.selectable_value(wert, w, text).changed();
        }
    });
    geaendert
}

// ---------------------------------------------------------------- Kopf und Reiter

/// Zustand und Kurztext unter einem Hauptreiter
pub struct ReiterStand {
    /// None = kein Punkt, der Text ist nur eine Angabe
    pub ton: Option<Ton>,
    pub text: String,
    /// neue Version, falls es eine gibt
    pub update: Option<String>,
}

/// Reiter der obersten Zeile: Name, darunter klein der Zustand. Erst setzen, dann zeigen: so steht die Breite vorher fest.
pub struct Hauptreiter {
    name: &'static str,
    gewaehlt: bool,
    oben: Arc<egui::Galley>,
    unten: Arc<egui::Galley>,
    punkt: Option<Ton>,
    pub breite: f32,
}

impl Hauptreiter {
    pub fn neu(ui: &egui::Ui, name: &'static str, gewaehlt: bool, stand: &ReiterStand) -> Self {
        let f = farben(ui);
        let p = ui.painter();
        let oben = p.layout_no_wrap(name.into(), FontId::new(16.0, halbfett()), if gewaehlt { f.text } else { f.text_leise });
        let (text, punkt, farbe) = match &stand.update {
            Some(v) => (format!("{v} verfügbar"), Some(Ton::Akzent), f.akzent),
            None => (stand.text.clone(), stand.ton, f.text_leise),
        };
        let mut job = egui::text::LayoutJob::simple_singleline(text, FontId::new(13.5, FontFamily::Proportional), farbe);
        job.wrap = egui::text::TextWrapping::truncate_at_width(190.0);
        let unten = p.layout_job(job);
        let einzug = if punkt.is_some() { PUNKT_BREITE } else { 0.0 };
        let breite = oben.size().x.max(unten.size().x + einzug) + 28.0;
        Hauptreiter { name, gewaehlt, oben, unten, punkt, breite }
    }

    pub fn zeigen(self, ui: &mut egui::Ui) -> egui::Response {
        let f = farben(ui);
        let (rect, r) = ui.allocate_exact_size(Vec2::new(self.breite, 52.0), egui::Sense::click());
        let p = ui.painter();
        if r.hovered() && !self.gewaehlt {
            p.rect_filled(rect, 8.0, f.karte);
        }
        let x = rect.left() + 14.0;
        p.galley(egui::pos2(x, rect.top() + 5.0), self.oben, f.text);
        let y = rect.top() + 27.0;
        let einzug = self.punkt.map_or(0.0, |t| {
            p.circle_filled(egui::pos2(x + 4.0, y + self.unten.size().y / 2.0 + 1.0), 4.0, t.farbe(&f));
            PUNKT_BREITE
        });
        p.galley(egui::pos2(x + einzug, y), self.unten, f.text_leise);
        if self.gewaehlt {
            let (links, rechts) = (egui::pos2(x, rect.bottom() - 1.0), egui::pos2(rect.right() - 14.0, rect.bottom() + 2.0));
            p.rect_filled(egui::Rect::from_min_max(links, rechts), 1.5, f.akzent);
        }
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, self.gewaehlt, self.name));
        r.on_hover_cursor(egui::CursorIcon::PointingHand)
    }
}

/// Zustandspunkt eines Hauptreiters samt Abstand zum Text
const PUNKT_BREITE: f32 = 13.0;

/// Reiter innerhalb einer Ansicht
pub fn unterreiter(ui: &mut egui::Ui, gewaehlt: bool, name: &str) -> egui::Response {
    let f = farben(ui);
    let text = if gewaehlt { fett(name).color(f.text) } else { RichText::new(name).color(f.text_leise) };
    let r = ui.scope(|ui| {
        ui.spacing_mut().button_padding.x = 0.0; // der Text fluchtet mit den Karten darunter
        ui.add(egui::Button::new(text).fill(Color32::TRANSPARENT).stroke(Stroke::NONE).min_size(Vec2::new(0.0, 36.0)))
    });
    let r = r.inner;
    if gewaehlt {
        let b = r.rect;
        let strich = egui::Rect::from_min_max(egui::pos2(b.left(), b.bottom() - 2.5), egui::pos2(b.right(), b.bottom()));
        ui.painter().rect_filled(strich, 1.5, f.akzent);
    }
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

// ---------------------------------------------------------------- Marken und Balken

/// Mehrere Marken nebeneinander, mit Umbruch
pub fn marken(ui: &mut egui::Ui, inhalt: impl FnOnce(&mut egui::Ui)) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(5.0);
        ui.spacing_mut().interact_size.y = 20.0;
        ui.horizontal_wrapped(inhalt);
    });
}

/// Ruhige Marke ohne Rahmen. Selbst gezeichnet, damit sie sauber umbricht.
pub fn marke(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let f = farben(ui);
    let galley = ui.painter().layout_no_wrap(text.to_owned(), FontId::new(13.5, FontFamily::Proportional), f.text);
    let (rect, r) = ui.allocate_exact_size(galley.size() + Vec2::new(12.0, 4.0), egui::Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 5.0, f.erhoben);
    p.galley(rect.center() - galley.size() / 2.0, galley, f.text);
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));
    r
}

pub const SPEICHER_BREITE: f32 = 138.0;

/// Speicheranzeige im Kopf: Text und schmaler Balken (Modell in Akzent, uebriges System grau)
pub fn speicher_anzeige(ui: &mut egui::Ui, name: &str, modell: f64, belegt: f64, gesamt: f64) {
    const BREITE: f32 = SPEICHER_BREITE;
    let f = farben(ui);
    let (rect, r) = ui.allocate_exact_size(Vec2::new(BREITE, 40.0), egui::Sense::hover());
    let p = ui.painter();
    let oben = Vec2::new(0.0, 4.0);
    p.text(rect.left_top() + oben, egui::Align2::LEFT_TOP, name, FontId::new(14.0, halbfett()), f.text);
    let werte = format!("{} / {:.0} GB", gb(belegt), gesamt / 1024.0);
    p.text(rect.right_top() + oben, egui::Align2::RIGHT_TOP, werte, FontId::new(14.0, FontFamily::Proportional), f.text_leise);
    let balken = |anteil: f64, farbe: Color32| {
        let breite = anteil.clamp(0.0, 1.0) as f32 * BREITE;
        let links_oben = egui::pos2(rect.left(), rect.top() + 28.0);
        p.rect_filled(egui::Rect::from_min_size(links_oben, Vec2::new(breite, 6.0)), 3.0, farbe);
    };
    balken(1.0, f.erhoben);
    if gesamt > 0.0 {
        balken(belegt / gesamt, f.text_leise);
        if modell / gesamt * BREITE as f64 > 0.5 {
            balken(modell / gesamt, f.akzent);
        }
    }
    let rest = (belegt - modell).max(0.0);
    r.on_hover_text(format!(
        "{name}: {} von {} GB belegt\nModell: {} GB\nÜbriges System: {} GB",
        gb(belegt),
        gb(gesamt),
        gb(modell),
        gb(rest)
    ));
}

/// Warme und kalte Farben im Wechsel: Nachbarn im Balken bleiben auch bei Farbfehlsichtigkeit unterscheidbar
/// (auch ohne Experten, wenn Gewichte und Kontext aneinanderstossen)
fn teil_farbe(t: Teil) -> Color32 {
    match t {
        Teil::Dicht => rgb(0xD4603A),
        Teil::Experten | Teil::Cache => rgb(0x3C7DD4),
        Teil::Kv => rgb(0x1F9A74),
        Teil::Rechen => rgb(0x8E5BC9),
        Teil::Bild => rgb(0xB8890F),
        Teil::Reserve => rgb(0x85858F),
        Teil::Engram => rgb(0xC2528B),
    }
}

/// Bedarf als Balken in den Farben seiner Teile, dahinter die Summe, darunter die Legende; die Linie zeigt, wie viel frei ist
pub fn speicherbalken(ui: &mut egui::Ui, name: &str, teile: &[(Teil, f64)], gesamt: f64, frei: f64) {
    const HOEHE: f32 = 12.0;
    /// Platz fuer den Namen; Balken und Legende beginnen dahinter
    const EINZUG: f32 = 36.0;
    let f = farben(ui);
    let bedarf = Plan::summe(teile);
    ui.horizontal(|ui| {
        let (platz, _) = ui.allocate_exact_size(Vec2::new(EINZUG, 24.0), egui::Sense::hover());
        ui.painter().text(platz.left_center(), egui::Align2::LEFT_CENTER, name, FontId::new(14.0, halbfett()), f.text);
        let breite = (ui.available_width() - 220.0).max(100.0);
        let (platz, balken) = ui.allocate_exact_size(Vec2::new(breite, 24.0), egui::Sense::hover());
        let rect = egui::Rect::from_center_size(platz.center(), Vec2::new(breite, HOEHE));
        let skala = gesamt.max(bedarf).max(1.0);
        let anteil = |mib: f64| (mib / skala).clamp(0.0, 1.0) as f32 * breite;
        let p = ui.painter();
        p.rect_filled(rect, 4.0, f.erhoben);
        let mut x = rect.left();
        for (i, (t, mib)) in teile.iter().enumerate().filter(|(_, (_, mib))| anteil(*mib) >= 0.5) {
            let stueck = egui::Rect::from_min_size(egui::pos2(x, rect.top()), Vec2::new((anteil(*mib) - 2.0).max(1.0), HOEHE));
            let links = if i == 0 { 4 } else { 1 };
            p.rect_filled(stueck, egui::CornerRadius { nw: links, sw: links, ne: 1, se: 1 }, teil_farbe(*t));
            x += anteil(*mib);
        }
        if frei > 0.0 && frei < skala {
            p.vline(rect.left() + anteil(frei), rect.y_range().expand(4.0), Stroke::new(2.0, f.text));
        }
        balken.on_hover_text("Die senkrechte Linie zeigt den freien Platz.");
        hinweis(ui, format!("braucht {} GB, frei {} GB", gb(bedarf), gb(frei)));
    });
    marken(ui, |ui| {
        ui.add_space(EINZUG + 8.0);
        for (t, mib) in teile {
            farbfeld(ui, teil_farbe(*t), &format!("{} {}", t.name(), gb(*mib)));
            ui.add_space(8.0);
        }
    });
}

/// Farbe mit ihrer Bedeutung dahinter. In einem Stueck gezeichnet, sonst trennt sie der Zeilenumbruch.
fn farbfeld(ui: &mut egui::Ui, farbe: Color32, text: &str) {
    const FELD: f32 = 10.0;
    const LUECKE: f32 = 5.0;
    let galley = ui.painter().layout_no_wrap(text.into(), egui::TextStyle::Small.resolve(ui.style()), farben(ui).text_leise);
    let groesse = galley.size() + Vec2::new(FELD + LUECKE, 0.0);
    let (rect, r) = ui.allocate_exact_size(groesse, egui::Sense::hover());
    let feld = egui::Rect::from_center_size(rect.left_center() + Vec2::new(FELD / 2.0, 0.0), Vec2::splat(FELD));
    ui.painter().rect_filled(feld, 3.0, farbe);
    ui.painter().galley(rect.left_top() + Vec2::new(FELD + LUECKE, 0.0), galley, farbe);
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));
}

// ---------------------------------------------------------------- Eingaben

/// Felder nebeneinander, mit Umbruch
pub fn feldgruppe<R>(ui: &mut egui::Ui, felder: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(16.0, 12.0);
        felder(ui)
    })
    .inner
}

/// Name oben, Feld darunter. Feste Groesse, damit die Felder in einer `feldgruppe` umbrechen.
pub fn feldblock<R>(ui: &mut egui::Ui, name: &str, feld: impl FnOnce(&mut egui::Ui, f32) -> R) -> R {
    const BREITE: f32 = 122.0;
    ui.allocate_ui_with_layout(Vec2::new(BREITE, 58.0), egui::Layout::top_down(egui::Align::Min), |ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        textzeile(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            hinweis(ui, name);
            hilfe::info(ui, name);
        });
        feld(ui, BREITE)
    })
    .inner
}

/// Beschriftetes Zahlenfeld
pub fn zahl_feld<T: egui::emath::Numeric>(ui: &mut egui::Ui, name: &str, wert: &mut T, von: T, bis: T, schritt: f64) -> egui::Response {
    feldblock(ui, name, |ui, breite| {
        zahl_stil(ui);
        ui.add_sized([breite, 32.0], egui::DragValue::new(wert).range(von..=bis).speed(schritt))
    })
}

/// Ziehfelder in diesem Bereich sehen aus wie Eingabefelder, nicht wie Knoepfe
pub fn zahl_stil(ui: &mut egui::Ui) {
    let feld = farben(ui).feld;
    ui.visuals_mut().widgets.inactive.weak_bg_fill = feld;
}

/// Einzeiliges Textfeld mit fester Breite (in Tabellen schrumpft es sonst)
pub fn textfeld(ui: &mut egui::Ui, text: &mut String, breite: f32, vorschlag: &str) -> egui::Response {
    let feld = egui::TextEdit::singleline(text).hint_text(vorschlag).align(egui::Align2::LEFT_CENTER);
    ui.add_sized([breite, 32.0], feld)
}

/// Textfeld fuer Startoptionen. Solange darin getippt wird, bleibt der Text stehen, wie er ist.
pub fn argumentfeld(ui: &mut egui::Ui, name: &str, argumente: &mut Vec<String>) -> bool {
    let id = ui.make_persistent_id(name);
    let getippt = if ui.memory(|m| m.has_focus(id)) { ui.data(|d| d.get_temp::<String>(id)) } else { None };
    let mut text = getippt.unwrap_or_else(|| crate::argumente::text(argumente));
    let feld = egui::TextEdit::multiline(&mut text).id(id).desired_rows(2).desired_width(f32::INFINITY).return_key(None);
    let geaendert = ui.add(feld.font(egui::TextStyle::Monospace)).changed();
    if geaendert {
        *argumente = crate::argumente::teilen(&text);
    }
    ui.data_mut(|d| d.insert_temp(id, text));
    geaendert
}
