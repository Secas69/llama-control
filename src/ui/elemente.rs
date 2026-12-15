//! Gestaltung und Bausteine der Oberflaeche.
//!
//! Regeln (angelehnt an Fluent / Windows 11):
//! - Flaechen statt Rahmen: Hintergrund, darauf Karten; Linien nur, wo sie etwas trennen
//! - Akzentfarbe nur fuer die Hauptaktion und die Auswahl; Gruen/Gelb/Rot nur fuer Zustaende
//! - Text und Hinweise mindestens 4,5:1 Kontrast auf ihrer Flaeche (Test unten)
//! - Abstaende im 4er-Raster, Bedienelemente 32 hoch

use crate::plan::Teil;
use crate::system;
use crate::vorgang::Vorgang;
use eframe::egui::{self, Color32, FontFamily, FontId, RichText, Stroke, Vec2};

// ---------------------------------------------------------------- Farben

#[derive(Clone, Copy)]
pub struct Farben {
    pub grund: Color32,
    pub karte: Color32,
    /// Knoepfe, Marken, Balkenhintergrund
    pub erhoben: Color32,
    pub erhoben_hell: Color32,
    /// Eingabefelder
    pub feld: Color32,
    pub linie: Color32,
    pub text: Color32,
    pub text_leise: Color32,
    pub akzent: Color32,
    /// Flaeche der Hauptaktion; weisse Schrift darauf
    pub akzent_flaeche: Color32,
    pub gut: Color32,
    pub warnung: Color32,
    pub fehler: Color32,
}

const fn rgb(x: u32) -> Color32 {
    Color32::from_rgb((x >> 16) as u8, (x >> 8) as u8, x as u8)
}

const DUNKEL: Farben = Farben {
    grund: rgb(0x18181B),
    karte: rgb(0x212125),
    erhoben: rgb(0x2E2E34),
    erhoben_hell: rgb(0x3A3A42),
    feld: rgb(0x19191C),
    linie: rgb(0x34343B),
    text: rgb(0xECECF0),
    text_leise: rgb(0xABABB6),
    akzent: rgb(0xE8906F),
    akzent_flaeche: rgb(0xB9552F),
    gut: rgb(0x6CCB7A),
    warnung: rgb(0xF0B94D),
    fehler: rgb(0xF28B82),
};

const HELL: Farben = Farben {
    grund: rgb(0xF4F3F1),
    karte: rgb(0xFFFFFF),
    erhoben: rgb(0xEBEAE7),
    erhoben_hell: rgb(0xDFDDD9),
    feld: rgb(0xF8F7F5),
    linie: rgb(0xDEDCD7),
    text: rgb(0x1D1D20),
    text_leise: rgb(0x5C5C65),
    akzent: rgb(0xA84A26),
    akzent_flaeche: rgb(0xB9552F),
    gut: rgb(0x1E7A34),
    warnung: rgb(0x8A5A00),
    fehler: rgb(0xB3261E),
};

pub fn farben(ui: &egui::Ui) -> Farben {
    if ui.visuals().dark_mode { DUNKEL } else { HELL }
}

/// Bedeutung einer Farbe; der Farbton haengt vom Design ab
#[derive(Clone, Copy, PartialEq)]
pub enum Ton {
    Gut,
    Warnung,
    Fehler,
    Aus,
    Akzent,
}

impl Ton {
    pub fn farbe(self, f: &Farben) -> Color32 {
        match self {
            Ton::Gut => f.gut,
            Ton::Warnung => f.warnung,
            Ton::Fehler => f.fehler,
            Ton::Aus => f.text_leise,
            Ton::Akzent => f.akzent,
        }
    }
}

// ---------------------------------------------------------------- Schrift und Grundstil

/// Halbfette Schrift fuer Ueberschriften und Hauptaktionen
fn halbfett() -> FontFamily {
    FontFamily::Name("halbfett".into())
}

/// Symbolschrift von Windows (Segoe Fluent Icons, auf Windows 10 Segoe MDL2 Assets mit denselben Nummern)
fn symbole() -> FontFamily {
    FontFamily::Name("symbole".into())
}

pub mod symbol {
    pub const START: &str = "\u{E768}";
    pub const STOPP: &str = "\u{E71A}";
    pub const NEU_LADEN: &str = "\u{E72C}";
    pub const ORDNER: &str = "\u{E8B7}";
    pub const ORDNER_OEFFNEN: &str = "\u{E838}";
    pub const PLUS: &str = "\u{E710}";
    pub const PAPIERKORB: &str = "\u{E74D}";
    pub const SONNE: &str = "\u{E706}";
    pub const MOND: &str = "\u{E708}";
    pub const HOCH: &str = "\u{E70E}";
    pub const RUNTER: &str = "\u{E70D}";
    pub const HERUNTERLADEN: &str = "\u{E896}";
    pub const SUCHEN: &str = "\u{E721}";
    pub const SPEICHERN: &str = "\u{E74E}";
    pub const HAKEN: &str = "\u{E73E}";
    pub const INFO: &str = "\u{E946}";
    pub const HILFE: &str = "\u{E897}";
    pub const CHAT: &str = "\u{E8BD}";
}

/// Schriften von Windows laden; fehlt eine, bleibt die eingebaute von egui
pub fn schriften(ctx: &egui::Context) {
    let ordner = std::path::PathBuf::from(std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into())).join("Fonts");
    let mut f = egui::FontDefinitions::default();
    let mut laden = |name: &str, dateien: &[&str]| {
        let bytes = dateien.iter().find_map(|d| std::fs::read(ordner.join(d)).ok());
        bytes.map(|b| f.font_data.insert(name.into(), std::sync::Arc::new(egui::FontData::from_owned(b)))).is_some()
    };
    let text = laden("segoe", &["segoeui.ttf"]);
    let fett = laden("segoe_halbfett", &["seguisb.ttf", "segoeuib.ttf"]);
    let fest = laden("festbreite", &["consola.ttf"]);
    let symbol = laden("symbole", &["SegoeIcons.ttf", "segmdl2.ttf"]);
    // die eingebauten Schriften bleiben als Ersatz fuer fehlende Zeichen dahinter
    let ersatz = f.families[&FontFamily::Proportional].clone();
    let kette = |vorne: &[(&str, bool)]| -> Vec<String> {
        vorne.iter().filter(|(_, da)| *da).map(|(n, _)| n.to_string()).chain(ersatz.iter().cloned()).collect()
    };
    f.families.insert(FontFamily::Proportional, kette(&[("segoe", text)]));
    f.families.insert(halbfett(), kette(&[("segoe_halbfett", fett), ("segoe", text)]));
    f.families.insert(symbole(), kette(&[("symbole", symbol)]));
    if fest && let Some(mono) = f.families.get_mut(&FontFamily::Monospace) {
        mono.insert(0, "festbreite".into());
    }
    ctx.set_fonts(f);
}

pub fn stil(ctx: &egui::Context, dunkel: bool) {
    let f = if dunkel { DUNKEL } else { HELL };
    let mut v = if dunkel { egui::Visuals::dark() } else { egui::Visuals::light() };
    v.panel_fill = f.grund;
    v.window_fill = f.karte;
    v.window_stroke = Stroke::new(1.0, f.linie);
    v.window_corner_radius = 12.into();
    v.menu_corner_radius = 8.into();
    v.extreme_bg_color = f.feld;
    v.faint_bg_color = f.grund;
    v.weak_text_color = Some(f.text_leise);
    v.hyperlink_color = f.akzent;
    v.selection.bg_fill = f.akzent_flaeche.gamma_multiply(if dunkel { 0.55 } else { 0.25 });
    v.selection.stroke = Stroke::new(1.0, f.text);
    v.warn_fg_color = f.warnung;
    v.error_fg_color = f.fehler;
    v.slider_trailing_fill = true;
    v.indent_has_left_vline = false;
    let ecken = egui::CornerRadius::same(6);
    let w = &mut v.widgets;
    for (zustand, flaeche, rand) in [
        (&mut w.noninteractive, f.karte, f.linie),
        (&mut w.inactive, f.erhoben, f.linie),
        (&mut w.hovered, f.erhoben_hell, f.erhoben_hell),
        (&mut w.active, f.erhoben_hell, f.akzent),
        (&mut w.open, f.erhoben_hell, f.linie),
    ] {
        zustand.bg_fill = flaeche;
        zustand.weak_bg_fill = flaeche;
        zustand.bg_stroke = Stroke::new(1.0, rand);
        zustand.fg_stroke = Stroke::new(1.0, f.text);
        zustand.corner_radius = ecken;
        zustand.expansion = 0.0;
    }
    ctx.set_visuals(v);
    ctx.global_style_mut(|s| {
        use egui::TextStyle;
        s.text_styles = [
            (TextStyle::Small, FontId::new(14.5, FontFamily::Proportional)),
            (TextStyle::Body, FontId::new(15.5, FontFamily::Proportional)),
            (TextStyle::Button, FontId::new(15.5, FontFamily::Proportional)),
            (TextStyle::Monospace, FontId::new(14.5, FontFamily::Monospace)),
            (TextStyle::Heading, FontId::new(25.0, halbfett())),
        ]
        .into();
        s.spacing.item_spacing = Vec2::new(8.0, 8.0);
        s.spacing.button_padding = Vec2::new(12.0, 6.0);
        s.spacing.interact_size = Vec2::new(44.0, 32.0);
        s.spacing.icon_width = 20.0;
        s.spacing.icon_width_inner = 12.0;
        s.spacing.icon_spacing = 8.0;
        s.spacing.slider_width = 220.0;
        s.spacing.combo_width = 140.0;
        s.spacing.menu_margin = egui::Margin::same(8);
    });
}

// ---------------------------------------------------------------- Text

pub fn fett(text: impl Into<String>) -> RichText {
    RichText::new(text).family(halbfett())
}

/// Ueberschrift einer Karte oder eines Abschnitts; mit Info-Symbol, wenn es eine Erklaerung gibt
pub fn titel(ui: &mut egui::Ui, text: impl Into<String>) {
    let text = text.into();
    if super::hilfe::erklaerung(&text).is_none() || !super::hilfe::hilfe_an(ui) {
        titel_einfach(ui, text);
        return;
    }
    let inhalt = |ui: &mut egui::Ui| {
        titel_einfach(ui, text.as_str());
        super::hilfe::info(ui, &text);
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

/// Statuspunkt. Gezeichnet, weil das Zeichen „●“ in der Textschrift fehlt.
pub fn punkt(ui: &mut egui::Ui, ton: Ton) {
    let farbe = ton.farbe(&farben(ui));
    let (r, _) = ui.allocate_exact_size(Vec2::splat(10.0), egui::Sense::hover());
    ui.painter().circle_filled(r.center(), 4.5, farbe);
}

// ---------------------------------------------------------------- Flaechen

/// Karte ueber die ganze Breite
pub fn karte<R>(ui: &mut egui::Ui, inhalt: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let f = farben(ui);
    let r = egui::Frame::new().fill(f.karte).corner_radius(10).inner_margin(16).show(ui, |ui| {
        ui.set_width(ui.available_width());
        inhalt(ui)
    });
    ui.add_space(4.0);
    r.inner
}

/// Karte, die sich auf- und zuklappen laesst; zugeklappt steht rechts eine Kurzfassung
pub fn klappkarte(ui: &mut egui::Ui, name: &str, kurz: &str, offen: bool, inhalt: impl FnOnce(&mut egui::Ui)) {
    karte(ui, |ui| {
        let id = ui.make_persistent_id(("klappkarte", name));
        let mut auf = ui.data_mut(|d| *d.get_persisted_mut_or(id, offen));
        let mut symbol_rect = None;
        let kopf = ui
            .horizontal(|ui| {
                ui.label(icon(if auf { symbol::HOCH } else { symbol::RUNTER }).size(12.0).weak());
                titel_einfach(ui, name);
                symbol_rect = super::hilfe::info(ui, name).map(|r| r.rect);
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

/// Beschriftung links, Bedienelemente rechts; alle Zeilen eines Formulars fluchten
pub fn zeile<R>(ui: &mut egui::Ui, name: &str, inhalt: impl FnOnce(&mut egui::Ui) -> R) -> R {
    const SPALTE: f32 = 224.0;
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(Vec2::new(SPALTE, 32.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.set_min_width(SPALTE);
            ui.set_max_width(SPALTE);
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.label(RichText::new(name).weak());
            super::hilfe::info(ui, name);
        });
        inhalt(ui)
    })
    .inner
}

/// Laufende Arbeit mit Fortschritt oder das Ergebnis der letzten; zeigt nichts, wenn es nichts gibt
pub fn vorgang_zeile(ui: &mut egui::Ui, v: &Vorgang) {
    let s = v.stand();
    if let Some(a) = &s.arbeit {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(a);
            if let Some((g, t)) = s.fortschritt.filter(|f| f.1 > 0) {
                hinweis(ui, format!("{} von {} MB", g / 1_048_576, t / 1_048_576));
            }
        });
        if let Some((g, t)) = s.fortschritt.filter(|f| f.1 > 0) {
            let breite = ui.available_width().min(560.0);
            ui.add(egui::ProgressBar::new((g as f64 / t as f64) as f32).desired_width(breite).desired_height(6.0).corner_radius(3));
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

/// Dasselbe als eigene Karte
pub fn vorgang_karte(ui: &mut egui::Ui, v: &Vorgang) {
    let s = v.stand();
    if s.arbeit.is_some() || s.ergebnis.is_some_and(|r| r.map_or_else(|_| true, |m| !m.is_empty())) {
        karte(ui, |ui| vorgang_zeile(ui, v));
    }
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

/// Inhalt rechtsbuendig in der laufenden Zeile
pub fn rechts<R>(ui: &mut egui::Ui, inhalt: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), inhalt).inner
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

/// Was bei der Installation angeklickt wurde
#[derive(Default, Clone, Copy)]
pub struct InstallWahl {
    pub installieren: bool,
    pub anderer_ordner: bool,
}

/// „Installieren“ und „Anderer Ordner …“, darunter das Ziel. `haupt`: Hauptaktion, sonst (freiwillig) ein normaler Knopf
pub fn installzeile(ui: &mut egui::Ui, an: bool, haupt: bool, ziel: &std::path::Path, hinweis_text: &str) -> InstallWahl {
    let mut w = InstallWahl::default();
    ui.horizontal(|ui| {
        let r = if haupt {
            hauptknopf(ui, an, symbol::HERUNTERLADEN, "Installieren")
        } else {
            knopf(ui, an, Some(symbol::HERUNTERLADEN), "Installieren")
        };
        w.installieren = r.clicked();
        let hilfe = "Liegt dort schon eine Installation, wird sie benutzt. Sonst ist es das Ziel für „Installieren“.";
        w.anderer_ordner = knopf(ui, an, Some(symbol::ORDNER), "Anderer Ordner …").on_hover_text(hilfe).clicked();
        hinweis(ui, hinweis_text);
    });
    hinweis(ui, format!("Ziel: {}", ziel.display()));
    w
}

/// Normaler Knopf, auf Wunsch mit Symbol
pub fn knopf(ui: &mut egui::Ui, an: bool, zeichen: Option<&str>, text: &str) -> egui::Response {
    let f = farben(ui);
    let job = knopf_text(ui, zeichen, text, FontFamily::Proportional, f.text);
    ui.add_enabled(an, egui::Button::new(job))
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

/// Ein/Aus-Schalter; gibt true nach einem Klick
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

/// Auswahl unter wenigen Moeglichkeiten, alle auf einen Blick
pub fn segmente<T: PartialEq + Clone>(ui: &mut egui::Ui, wert: &mut T, wahl: &[(T, &str)]) -> egui::Response {
    let f = farben(ui);
    egui::Frame::new()
        .fill(f.feld)
        .stroke(Stroke::new(1.0, f.linie))
        .corner_radius(8)
        .inner_margin(2)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.spacing_mut().interact_size.y = 28.0;
            ui.horizontal(|ui| {
                for (w, text) in wahl {
                    let an = *wert == *w;
                    let flaeche = if an { f.erhoben_hell } else { Color32::TRANSPARENT };
                    let text = if an { fett(*text).color(f.text) } else { RichText::new(*text).color(f.text_leise) };
                    if ui.add(egui::Button::new(text).fill(flaeche).stroke(Stroke::NONE)).clicked() {
                        *wert = w.clone();
                    }
                }
            });
        })
        .response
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

/// Hauptreiter: Name, darunter der Zustand
pub fn hauptreiter(ui: &mut egui::Ui, gewaehlt: bool, name: &str, stand: &ReiterStand) -> egui::Response {
    let f = farben(ui);
    let p = ui.painter().clone();
    let oben = p.layout_no_wrap(name.into(), FontId::new(16.0, halbfett()), if gewaehlt { f.text } else { f.text_leise });
    let (text, ton) = match &stand.update {
        Some(v) => (format!("{v} verfügbar"), Some(Ton::Akzent)),
        None => (stand.text.clone(), stand.ton),
    };
    let farbe = if stand.update.is_some() { f.akzent } else { f.text_leise };
    let mut job = egui::text::LayoutJob::simple_singleline(text, FontId::new(13.5, FontFamily::Proportional), farbe);
    job.wrap = egui::text::TextWrapping::truncate_at_width(190.0);
    let unten = p.layout_job(job);
    let groesse = Vec2::new(oben.size().x.max(unten.size().x + if ton.is_some() { 13.0 } else { 0.0 }) + 28.0, 52.0);
    let (rect, r) = ui.allocate_exact_size(groesse, egui::Sense::click());
    if r.hovered() && !gewaehlt {
        p.rect_filled(rect, 8.0, f.karte);
    }
    let x = rect.left() + 14.0;
    p.galley(egui::pos2(x, rect.top() + 5.0), oben, f.text);
    let y = rect.top() + 27.0;
    let einzug = ton.map_or(0.0, |t| {
        p.circle_filled(egui::pos2(x + 4.0, y + unten.size().y / 2.0 + 1.0), 4.0, t.farbe(&f));
        13.0
    });
    p.galley(egui::pos2(x + einzug, y), unten, f.text_leise);
    if gewaehlt {
        let strich = egui::Rect::from_min_max(egui::pos2(x, rect.bottom() - 1.0), egui::pos2(rect.right() - 14.0, rect.bottom() + 2.0));
        p.rect_filled(strich, 1.5, f.akzent);
    }
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, gewaehlt, name));
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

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

/// Speicheranzeige im Kopf: Text und schmaler Balken (Modell in Akzent, uebriges System grau)
pub fn speicher_anzeige(ui: &mut egui::Ui, name: &str, modell: f64, belegt: f64, gesamt: f64) {
    const BREITE: f32 = 138.0;
    let f = farben(ui);
    let (rect, r) = ui.allocate_exact_size(Vec2::new(BREITE, 40.0), egui::Sense::hover());
    let p = ui.painter();
    let schrift = |g, fam| FontId::new(g, fam);
    p.text(rect.left_top() + Vec2::new(0.0, 4.0), egui::Align2::LEFT_TOP, name, schrift(14.0, halbfett()), f.text);
    let werte = format!("{} / {:.0} GB", system::gb(belegt), gesamt / 1024.0);
    p.text(rect.right_top() + Vec2::new(0.0, 4.0), egui::Align2::RIGHT_TOP, werte, schrift(14.0, FontFamily::Proportional), f.text_leise);
    let bahn = egui::Rect::from_min_size(egui::pos2(rect.left(), rect.top() + 28.0), Vec2::new(BREITE, 6.0));
    p.rect_filled(bahn, 3.0, f.erhoben);
    if gesamt > 0.0 {
        let anteil = |x: f64| (x / gesamt).clamp(0.0, 1.0) as f32 * BREITE;
        let (wm, wb) = (anteil(modell), anteil(belegt));
        p.rect_filled(egui::Rect::from_min_size(bahn.min, Vec2::new(wb, 6.0)), 3.0, f.text_leise);
        if wm > 0.5 {
            p.rect_filled(egui::Rect::from_min_size(bahn.min, Vec2::new(wm, 6.0)), 3.0, f.akzent);
        }
    }
    let rest = (belegt - modell).max(0.0);
    r.on_hover_text(format!(
        "{name}: {} von {} GB belegt\nModell: {} GB\nÜbriges System: {} GB",
        system::gb(belegt),
        system::gb(gesamt),
        system::gb(modell),
        system::gb(rest)
    ));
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
    r
}

pub fn teil_farbe(t: Teil) -> Color32 {
    match t {
        Teil::Dicht => rgb(0xE8906F),
        Teil::Experten => rgb(0xC4623F),
        Teil::Cache => rgb(0xD97757),
        Teil::Kv => rgb(0x5B8DD6),
        Teil::Rechen => rgb(0x8F76C9),
        Teil::Bild => rgb(0x4FA89A),
        Teil::Reserve => rgb(0x85858F),
        Teil::Engram => rgb(0xC9A23F),
    }
}

/// Gestapelter Balken; gesamt = Kapazitaet, die Linie zeigt, wie viel frei ist
pub fn stapel(ui: &mut egui::Ui, teile: &[(Teil, f64)], gesamt: f64, grenze: f64) {
    const HOEHE: f32 = 14.0;
    let f = farben(ui);
    let breite = ui.available_width().max(100.0);
    let (platz, antwort) = ui.allocate_exact_size(Vec2::new(breite, HOEHE + 8.0), egui::Sense::hover());
    let rect = egui::Rect::from_center_size(platz.center(), Vec2::new(breite, HOEHE));
    let p = ui.painter();
    p.rect_filled(rect, 4.0, f.erhoben);
    let summe: f64 = teile.iter().map(|t| t.1).sum();
    let skala = gesamt.max(summe).max(1.0);
    let mut x = rect.left();
    for (i, (t, mib)) in teile.iter().enumerate() {
        let w = (*mib / skala) as f32 * rect.width();
        if w >= 0.5 {
            let r = egui::Rect::from_min_size(egui::pos2(x, rect.top()), Vec2::new((w - 2.0).max(1.0), rect.height()));
            let links = if i == 0 { 4 } else { 1 };
            p.rect_filled(r, egui::CornerRadius { nw: links, sw: links, ne: 1, se: 1 }, teil_farbe(*t));
            x += w;
        }
    }
    if grenze > 0.0 && grenze < skala {
        let gx = rect.left() + (grenze / skala) as f32 * rect.width();
        p.line_segment([egui::pos2(gx, platz.top()), egui::pos2(gx, platz.bottom())], Stroke::new(2.0, f.text));
    }
    let text: Vec<String> = teile.iter().map(|(t, m)| format!("{}: {} GB", t.name(), system::gb(*m))).collect();
    antwort.on_hover_text(format!("{}\n\nDie senkrechte Linie zeigt den freien Platz.", text.join("\n")));
}

pub fn legende(ui: &mut egui::Ui, teile: &[(Teil, f64)]) {
    marken(ui, |ui| {
        for (t, m) in teile {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(10.0), egui::Sense::hover());
            ui.painter().rect_filled(r, 3.0, teil_farbe(*t));
            hinweis(ui, format!("{} {}", t.name(), system::gb(*m)));
            ui.add_space(8.0);
        }
    });
}

// ---------------------------------------------------------------- Eingaben

/// Beschriftung ueber einem Feld, mit Info-Symbol
pub fn feldname(ui: &mut egui::Ui, name: &str) {
    textzeile(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        hinweis(ui, name);
        super::hilfe::info(ui, name);
    });
}

/// Name oben, Feld darunter. Feste Groesse, damit die Felder in `horizontal_wrapped` umbrechen.
pub fn feldblock<R>(ui: &mut egui::Ui, name: &str, feld: impl FnOnce(&mut egui::Ui, f32) -> R) -> R {
    const BREITE: f32 = 122.0;
    ui.allocate_ui_with_layout(Vec2::new(BREITE, 58.0), egui::Layout::top_down(egui::Align::Min), |ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        feldname(ui, name);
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
/// Textfeld fuer Startoptionen. Solange darin getippt wird, bleibt der Text stehen, wie er ist.
pub fn argumentfeld(ui: &mut egui::Ui, name: &str, argumente: &mut Vec<String>) -> bool {
    let id = ui.make_persistent_id(name);
    let mut text = if ui.memory(|m| m.has_focus(id)) { ui.data(|d| d.get_temp::<String>(id)) } else { None }
        .unwrap_or_else(|| crate::argumente::text(argumente));
    let feld = egui::TextEdit::multiline(&mut text).id(id).desired_rows(2).desired_width(f32::INFINITY).return_key(None);
    let geaendert = ui.add(feld.font(egui::TextStyle::Monospace)).changed();
    if geaendert {
        *argumente = crate::argumente::teilen(&text);
    }
    ui.data_mut(|d| d.insert_temp(id, text));
    geaendert
}

pub fn textfeld(ui: &mut egui::Ui, text: &mut String, breite: f32, vorschlag: &str) -> egui::Response {
    let feld = egui::TextEdit::singleline(text).hint_text(vorschlag).align(egui::Align2::LEFT_CENTER);
    ui.add_sized([breite, 32.0], feld)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kontrast(a: Color32, b: Color32) -> f32 {
        let hell = |c: Color32| {
            let l = |x: u8| {
                let x = x as f32 / 255.0;
                if x <= 0.03928 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * l(c.r()) + 0.7152 * l(c.g()) + 0.0722 * l(c.b())
        };
        let (a, b) = (hell(a), hell(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn kontraste_reichen() {
        for (design, f) in [("dunkel", DUNKEL), ("hell", HELL)] {
            for (wo, flaeche) in [("Grund", f.grund), ("Karte", f.karte), ("Knopf", f.erhoben)] {
                for (was, farbe) in [("Text", f.text), ("leiser Text", f.text_leise)] {
                    let k = kontrast(farbe, flaeche);
                    assert!(k >= 4.5, "{design}: {was} auf {wo} nur {k:.1}:1");
                }
            }
            for flaeche in [f.grund, f.karte] {
                for (was, farbe) in [("Akzent", f.akzent), ("gut", f.gut), ("Warnung", f.warnung), ("Fehler", f.fehler)] {
                    let k = kontrast(farbe, flaeche);
                    assert!(k >= 4.5, "{design}: {was} nur {k:.1}:1");
                }
            }
            let k = kontrast(Color32::WHITE, f.akzent_flaeche);
            assert!(k >= 4.5, "{design}: Hauptknopf nur {k:.1}:1");
        }
    }
}
