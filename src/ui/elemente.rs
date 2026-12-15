//! Bausteine der Oberflaeche: Farben, Schriften, Marken, Balken.

use crate::plan::Teil;
use crate::system;
use eframe::egui::{self, Color32, RichText, Vec2};

pub const AKZENT: Color32 = Color32::from_rgb(0xD9, 0x77, 0x57);
pub const GRUEN: Color32 = Color32::from_rgb(0x5f, 0xb8, 0x65);
pub const GELB: Color32 = Color32::from_rgb(0xe6, 0xa1, 0x3a);
pub const ROT: Color32 = Color32::from_rgb(0xe0, 0x5a, 0x4f);

/// Statuspunkt. Gezeichnet, weil das Zeichen „●“ in der Textschrift fehlt.
pub fn punkt(ui: &mut egui::Ui, farbe: Color32) {
    let (r, _) = ui.allocate_exact_size(Vec2::splat(12.0), egui::Sense::hover());
    ui.painter().circle_filled(r.center(), 5.0, farbe);
}

/// Kleiner, blasser Erklaertext
pub fn hinweis(ui: &mut egui::Ui, text: impl Into<String>) -> egui::Response {
    ui.label(RichText::new(text).small().weak())
}

/// Ueberschrift innerhalb einer Ansicht
pub fn titel(ui: &mut egui::Ui, text: impl Into<String>) -> egui::Response {
    ui.label(RichText::new(text).strong())
}

/// Umrandeter Kasten ueber die ganze Breite
pub fn kasten(ui: &mut egui::Ui, inhalt: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::group(ui.style()).inner_margin(10.0).show(ui, |ui| {
        ui.set_width(ui.available_width());
        inhalt(ui);
    });
}

/// Mehrere Marken nebeneinander, mit Umbruch
pub fn marken(ui: &mut egui::Ui, inhalt: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(5.0, 5.0);
        inhalt(ui);
    });
}

pub fn stil(ctx: &egui::Context, dunkel: bool) {
    let mut v = if dunkel { egui::Visuals::dark() } else { egui::Visuals::light() };
    v.selection.bg_fill = AKZENT.gamma_multiply(if dunkel { 0.55 } else { 0.4 });
    v.hyperlink_color = AKZENT;
    // Hinweise sollen lesbar bleiben (egui-Vorgabe: 60 % Deckkraft)
    v.weak_text_color = Some(if dunkel { Color32::from_gray(0xbe) } else { Color32::from_gray(0x50) });
    if dunkel {
        v.panel_fill = Color32::from_rgb(0x1e, 0x1e, 0x1f);
        v.window_fill = Color32::from_rgb(0x26, 0x26, 0x28);
        v.extreme_bg_color = Color32::from_rgb(0x16, 0x16, 0x17);
        v.faint_bg_color = Color32::from_rgb(0x24, 0x24, 0x26);
    }
    ctx.set_visuals(v);
    ctx.global_style_mut(|s| {
        use egui::{FontFamily, FontId, TextStyle};
        // Lesbare Grundgroessen (egui-Vorgabe ist 12,5 / 9)
        s.text_styles = [
            (TextStyle::Small, FontId::new(15.0, FontFamily::Proportional)),
            (TextStyle::Body, FontId::new(16.0, FontFamily::Proportional)),
            (TextStyle::Button, FontId::new(16.0, FontFamily::Proportional)),
            (TextStyle::Monospace, FontId::new(14.5, FontFamily::Monospace)),
            (TextStyle::Heading, FontId::new(22.0, FontFamily::Proportional)),
        ]
        .into();
        s.spacing.item_spacing = Vec2::new(8.0, 7.0);
        s.spacing.button_padding = Vec2::new(10.0, 5.0);
        s.spacing.interact_size.y = 26.0;
    });
}

/// Grosser Reiter im Kopf
/// `update`: neue Version, dann steht ein farbiger Punkt oben rechts am Reiter
pub fn reiter_knopf(ui: &mut egui::Ui, gewaehlt: bool, name: &str, update: Option<&str>) -> egui::Response {
    let schrift = ui.visuals().text_color();
    let text = RichText::new(name).size(17.0).color(if gewaehlt { schrift } else { schrift.gamma_multiply(0.75) });
    let r = ui.add(egui::Button::selectable(gewaehlt, text).min_size(Vec2::new(0.0, 32.0)));
    if gewaehlt {
        let rr = r.rect;
        ui.painter().line_segment(
            [egui::pos2(rr.left() + 6.0, rr.bottom() + 2.0), egui::pos2(rr.right() - 6.0, rr.bottom() + 2.0)],
            egui::Stroke::new(2.5, AKZENT),
        );
    }
    match update {
        Some(v) => {
            ui.painter().circle_filled(r.rect.right_top() + Vec2::new(-5.0, 6.0), 4.5, AKZENT);
            r.on_hover_text(format!("Neue Version verfügbar: {v}"))
        }
        None => r,
    }
}

/// Kleine umrandete Marke fuer ein Merkmal; ohne Farbe neutral grau.
/// Selbst gezeichnet, damit sie in horizontal_wrapped sauber umbricht.
pub fn marke(ui: &mut egui::Ui, text: &str, farbe: Option<Color32>) -> egui::Response {
    let rand = farbe.unwrap_or(Color32::GRAY);
    let galley = ui.painter().layout_no_wrap(text.to_owned(), egui::TextStyle::Small.resolve(ui.style()), ui.visuals().text_color());
    let (rect, antwort) = ui.allocate_exact_size(galley.size() + Vec2::new(14.0, 4.0), egui::Sense::hover());
    let p = ui.painter();
    p.rect(rect, 5.0, rand.gamma_multiply(0.18), egui::Stroke::new(1.0, rand.gamma_multiply(0.8)), egui::StrokeKind::Inside);
    p.galley(rect.center() - galley.size() / 2.0, galley, Color32::PLACEHOLDER);
    antwort
}

pub fn teil_farbe(t: Teil) -> Color32 {
    match t {
        Teil::Dicht => AKZENT,
        Teil::Experten => Color32::from_rgb(0xc2, 0x5b, 0x3c),
        Teil::Cache => Color32::from_rgb(0xe8, 0x9a, 0x7c),
        Teil::Kv => Color32::from_rgb(0x5b, 0x8d, 0xd6),
        Teil::Rechen => Color32::from_rgb(0x8f, 0x76, 0xc9),
        Teil::Bild => Color32::from_rgb(0x4f, 0xa8, 0x9a),
        Teil::Reserve => Color32::from_rgb(0x7d, 0x7d, 0x82),
        Teil::Engram => Color32::from_rgb(0xc9, 0xa2, 0x3f),
    }
}

/// Gestapelter Balken; gesamt = Kapazitaet, frei-Marke zeigt die Grenze
pub fn stapel(ui: &mut egui::Ui, teile: &[(Teil, f64)], gesamt: f64, grenze: f64) {
    let breite = ui.available_width().max(100.0);
    let (rect, antwort) = ui.allocate_exact_size(Vec2::new(breite, 18.0), egui::Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 4.0, ui.visuals().extreme_bg_color);
    let summe: f64 = teile.iter().map(|t| t.1).sum();
    let skala = gesamt.max(summe).max(1.0);
    let mut x = rect.left();
    for (t, mib) in teile {
        let w = (*mib / skala) as f32 * rect.width();
        if w >= 0.5 {
            let r = egui::Rect::from_min_size(egui::pos2(x, rect.top()), Vec2::new(w, rect.height()));
            p.rect_filled(r, 0.0, teil_farbe(*t));
            x += w;
        }
    }
    if grenze > 0.0 && grenze < skala {
        let gx = rect.left() + (grenze / skala) as f32 * rect.width();
        p.line_segment(
            [egui::pos2(gx, rect.top() - 3.0), egui::pos2(gx, rect.bottom() + 3.0)],
            egui::Stroke::new(2.0, ui.visuals().strong_text_color()),
        );
    }
    let text: Vec<String> = teile.iter().map(|(t, m)| format!("{}: {} GB", t.name(), system::gb(*m))).collect();
    antwort.on_hover_text(text.join("\n"));
}

pub fn legende(ui: &mut egui::Ui, teile: &[(Teil, f64)]) {
    ui.horizontal_wrapped(|ui| {
        for (t, m) in teile {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(10.0), egui::Sense::hover());
            ui.painter().rect_filled(r, 2.0, teil_farbe(*t));
            ui.label(RichText::new(format!("{} {}", t.name(), system::gb(*m))).small());
            ui.add_space(6.0);
        }
    });
}

pub fn live_balken(ui: &mut egui::Ui, titel: &str, modell: f64, belegt: f64, gesamt: f64) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(titel).strong());
        let breite = (ui.available_width() - 4.0).max(60.0);
        let (rect, _) = ui.allocate_exact_size(Vec2::new(breite, 10.0), egui::Sense::hover());
        let p = ui.painter();
        p.rect_filled(rect, 3.0, ui.visuals().extreme_bg_color);
        if gesamt > 0.0 {
            let wm = (modell / gesamt).clamp(0.0, 1.0) as f32 * rect.width();
            let wa = ((belegt - modell).max(0.0) / gesamt).clamp(0.0, 1.0) as f32 * rect.width();
            p.rect_filled(egui::Rect::from_min_size(rect.min, Vec2::new(wm, 10.0)), 3.0, AKZENT);
            p.rect_filled(
                egui::Rect::from_min_size(egui::pos2(rect.left() + wm, rect.top()), Vec2::new(wa, 10.0)),
                0.0,
                Color32::from_gray(120),
            );
        }
    });
    let pct = |x: f64| if gesamt > 0.0 { (100.0 * x / gesamt).round() } else { 0.0 };
    hinweis(
        ui,
        format!(
            "{} von {} GB ({} %) · Modell {} GB · übriges System {} GB",
            system::gb(belegt),
            system::gb(gesamt),
            pct(belegt),
            system::gb(modell),
            system::gb((belegt - modell).max(0.0))
        ),
    );
}

pub fn zahl_feld<T: egui::emath::Numeric>(ui: &mut egui::Ui, wert: &mut T, von: T, bis: T, schritt: f64) {
    ui.add(egui::DragValue::new(wert).range(von..=bis).speed(schritt));
}
