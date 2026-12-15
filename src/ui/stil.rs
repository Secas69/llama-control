//! Gestaltung: Farben, Schriften und der Grundstil des Fensters. Die Bausteine stehen in `elemente`.
//!
//! Regeln (angelehnt an Fluent / Windows 11):
//! - Flaechen statt Rahmen: Hintergrund, darauf Karten; Linien nur, wo sie etwas trennen
//! - Akzentfarbe nur fuer die Hauptaktion und die Auswahl; Gruen/Gelb/Rot nur fuer Zustaende
//! - Text und Hinweise mindestens 4,5:1 Kontrast auf ihrer Flaeche (Test unten)
//! - Abstaende im 4er-Raster, Bedienelemente 32 hoch

use eframe::egui::{self, Color32, FontFamily, FontId, Stroke, Vec2};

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

pub(super) const fn rgb(x: u32) -> Color32 {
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
pub fn halbfett() -> FontFamily {
    FontFamily::Name("halbfett".into())
}

/// Symbolschrift von Windows (Segoe Fluent Icons, auf Windows 10 Segoe MDL2 Assets mit denselben Nummern)
pub fn symbole() -> FontFamily {
    FontFamily::Name("symbole".into())
}

/// Zeichen der Symbolschrift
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
pub fn schriften_laden(ctx: &egui::Context) {
    let ordner = std::path::PathBuf::from(std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into())).join("Fonts");
    let mut f = egui::FontDefinitions::default();
    let mut laden = |name: &str, dateien: &[&str], tiefer: f32| {
        let bytes = dateien.iter().find_map(|d| std::fs::read(ordner.join(d)).ok());
        let lage = egui::FontTweak { y_offset_factor: tiefer, ..Default::default() };
        bytes.map(|b| f.font_data.insert(name.into(), std::sync::Arc::new(egui::FontData::from_owned(b).tweak(lage)))).is_some()
    };
    let text = laden("segoe", &["segoeui.ttf"], 0.0);
    let fett = laden("segoe_halbfett", &["seguisb.ttf", "segoeuib.ttf"], 0.0);
    // Consolas sitzt hoeher in der Zeile als Segoe
    let fest = laden("festbreite", &["consola.ttf"], 0.2);
    let symbol = laden("symbole", &["SegoeIcons.ttf", "segmdl2.ttf"], 0.0);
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

/// Farben, Schriftgroessen und Abstaende fuer das ganze Fenster setzen
pub fn anwenden(ctx: &egui::Context, dunkel: bool) {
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
