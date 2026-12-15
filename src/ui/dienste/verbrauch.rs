//! Reiter „Verbrauch“: Anfragen und Token je Tag und Modell.

use super::Dienste;
use crate::nutzung::{self, Uebersicht, Zahlen};
use crate::ui::elemente::*;
use eframe::egui::{self, FontFamily, FontId, RichText, Vec2};

impl Dienste {
    pub(super) fn litellm_verbrauch(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            segmente(ui, &mut self.verbrauch_tage, &[(1, "Heute"), (7, "7 Tage"), (30, "30 Tage"), (365, "1 Jahr")]);
            rechts(ui, |ui| hinweis(ui, "Gezählt wird, was über LiteLLM läuft."));
        });
        ui.add_space(4.0);
        let u = nutzung::uebersicht(self.verbrauch_tage);
        if u.gesamt.anfragen == 0 {
            karte(ui, |ui| {
                titel(ui, "Noch keine Anfragen in diesem Zeitraum");
                hinweis(
                    ui,
                    "Sobald OpenCode oder ein anderes Programm über LiteLLM etwas fragt, erscheint es hier nach ein paar Sekunden.",
                );
            });
            return;
        }
        karte(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 48.0;
                let g = &u.gesamt;
                kennzahl(ui, "Token", &kurz(g.token()));
                kennzahl(ui, "davon Eingabe", &kurz(g.eingabe));
                kennzahl(ui, "davon Ausgabe", &kurz(g.ausgabe));
                kennzahl(ui, "Anfragen", &tausender(g.anfragen));
                if g.fehler > 0 {
                    kennzahl(ui, "fehlgeschlagen", &tausender(g.fehler));
                }
            });
        });
        if u.tage.len() > 1 {
            karte(ui, |ui| {
                let (name, saeulen) = saeulen(&u);
                titel(ui, name);
                ui.add_space(4.0);
                saeulen_zeichnen(ui, &saeulen);
            });
        }
        karte(ui, |ui| {
            titel(ui, "Je Modell");
            je_modell(ui, &u);
        });
    }
}

fn kennzahl(ui: &mut egui::Ui, name: &str, wert: &str) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        hinweis(ui, name);
        ui.label(fett(wert).size(24.0));
    });
}

/// Tage, bei einem ganzen Jahr Monate (365 Saeulen waeren nicht mehr zu treffen)
fn saeulen(u: &Uebersicht) -> (&'static str, Vec<(String, Zahlen)>) {
    if u.tage.len() <= 31 {
        let tage = u.tage.iter().map(|(d, z)| (format!("{}.{}.", &d[8..10], &d[5..7]), *z)).collect();
        return ("Token je Tag", tage);
    }
    let mut monate: Vec<(String, Zahlen)> = Vec::new();
    for (d, z) in &u.tage {
        let monat = format!("{}/{}", &d[5..7], &d[2..4]);
        if monate.last().is_none_or(|(m, _)| *m != monat) {
            monate.push((monat, Zahlen::default()));
        }
        if let Some((_, summe)) = monate.last_mut() {
            summe.anfragen += z.anfragen;
            summe.fehler += z.fehler;
            summe.eingabe += z.eingabe;
            summe.ausgabe += z.ausgabe;
        }
    }
    ("Token je Monat", monate)
}

/// Eine Reihe, eine Farbe; Einzelwerte stehen im Hinweis unter der Maus
fn saeulen_zeichnen(ui: &mut egui::Ui, werte: &[(String, Zahlen)]) {
    const HOEHE: f32 = 150.0;
    const ACHSE: f32 = 56.0;
    const UNTEN: f32 = 24.0;
    let f = farben(ui);
    let (rect, r) = ui.allocate_exact_size(Vec2::new(ui.available_width(), HOEHE + UNTEN), egui::Sense::hover());
    let flaeche = egui::Rect::from_min_max(egui::pos2(rect.left() + ACHSE, rect.top() + 8.0), egui::pos2(rect.right(), rect.top() + HOEHE));
    let p = ui.painter();
    let schrift = FontId::new(13.5, FontFamily::Proportional);
    let max = runde_obergrenze(werte.iter().map(|w| w.1.token()).max().unwrap_or(0));
    for anteil in [0.0, 0.5, 1.0] {
        let y = egui::lerp(flaeche.bottom()..=flaeche.top(), anteil);
        p.hline(flaeche.x_range(), y, egui::Stroke::new(1.0, f.linie));
        let text = kurz((max as f64 * anteil as f64) as u64);
        p.text(egui::pos2(flaeche.left() - 10.0, y), egui::Align2::RIGHT_CENTER, text, schrift.clone(), f.text_leise);
    }
    let schritt = flaeche.width() / werte.len() as f32;
    let breite = (schritt - 4.0).clamp(2.0, 28.0);
    let maus = r.hover_pos().map(|m| ((m.x - flaeche.left()) / schritt).floor()).filter(|i| *i >= 0.0).map(|i| i as usize);
    // Beschriftung nur so dicht, wie sie ohne Ueberlappen passt
    let jede = (52.0 / schritt).ceil().max(1.0) as usize;
    for (i, (name, z)) in werte.iter().enumerate() {
        let x = flaeche.left() + (i as f32 + 0.5) * schritt;
        let h = (z.token() as f64 / max as f64) as f32 * flaeche.height();
        if z.token() > 0 {
            let oben = flaeche.bottom() - h.max(2.0);
            let s = egui::Rect::from_min_max(egui::pos2(x - breite / 2.0, oben), egui::pos2(x + breite / 2.0, flaeche.bottom()));
            let rund = (breite / 2.0).min(4.0) as u8;
            let farbe = if maus.is_none_or(|m| m == i) { f.akzent } else { f.akzent.gamma_multiply(0.55) };
            p.rect_filled(s, egui::CornerRadius { nw: rund, ne: rund, sw: 0, se: 0 }, farbe);
        }
        if (werte.len() - 1 - i).is_multiple_of(jede) {
            p.text(egui::pos2(x, rect.bottom()), egui::Align2::CENTER_BOTTOM, name, schrift.clone(), f.text_leise);
        }
    }
    if let Some((name, z)) = maus.and_then(|m| werte.get(m)) {
        r.on_hover_ui_at_pointer(|ui| {
            ui.label(fett(name));
            ui.label(format!("{} Token", tausender(z.token())));
            hinweis(ui, format!("{} Eingabe, {} Ausgabe", tausender(z.eingabe), tausender(z.ausgabe)));
            hinweis(ui, format!("{} Anfragen", tausender(z.anfragen)));
        });
    }
}

fn je_modell(ui: &mut egui::Ui, u: &Uebersicht) {
    let max = u.modelle.first().map_or(1, |(_, z)| z.token()).max(1);
    let f = farben(ui);
    egui::ScrollArea::horizontal().id_salt("je_modell").show(ui, |ui| {
        egui::Grid::new("verbrauch").num_columns(6).spacing([24.0, 6.0]).min_row_height(28.0).show(ui, |ui| {
            for k in ["Modell", "", "Token", "Eingabe", "Ausgabe", "Anfragen"] {
                hinweis(ui, k);
            }
            ui.end_row();
            for (name, z) in &u.modelle {
                gekuerzt(ui, RichText::new(name), 330.0).on_hover_text(name);
                let (bahn, _) = ui.allocate_exact_size(Vec2::new(200.0, 8.0), egui::Sense::hover());
                ui.painter().rect_filled(bahn, 4.0, f.erhoben);
                if z.token() > 0 {
                    let w = (z.token() as f64 / max as f64) as f32 * bahn.width();
                    ui.painter().rect_filled(egui::Rect::from_min_size(bahn.min, Vec2::new(w.max(4.0), 8.0)), 4.0, f.akzent);
                }
                let zelle = |ui: &mut egui::Ui, n: u64| {
                    ui.label(if n == 0 { "–".into() } else { kurz(n) }).on_hover_text(tausender(n));
                };
                zelle(ui, z.token());
                zelle(ui, z.eingabe);
                zelle(ui, z.ausgabe);
                ui.horizontal(|ui| {
                    ui.label(tausender(z.anfragen));
                    if z.fehler > 0 {
                        hinweis(ui, format!("{} fehlgeschlagen", tausender(z.fehler)));
                    }
                });
                ui.end_row();
            }
        });
    });
}

/// 1234567 -> „1,2 Mio.“
fn kurz(n: u64) -> String {
    let (teiler, einheit) = match n {
        0..1_000 => return n.to_string(),
        1_000..999_500 => (1e3, "Tsd."),
        999_500..999_500_000 => (1e6, "Mio."),
        _ => (1e9, "Mrd."),
    };
    let x = n as f64 / teiler;
    let zahl = if x < 10.0 || teiler > 1e3 { format!("{x:.1}") } else { format!("{x:.0}") };
    format!("{} {einheit}", zahl.trim_end_matches(".0").replace('.', ","))
}

/// 1234567 -> „1.234.567“
fn tausender(n: u64) -> String {
    let z = n.to_string();
    let mut aus = String::new();
    for (i, c) in z.chars().enumerate() {
        if i > 0 && (z.len() - i).is_multiple_of(3) {
            aus.push('.');
        }
        aus.push(c);
    }
    aus
}

/// Naechste glatte Zahl als oberes Ende der Achse, knapp ueber dem groessten Wert
fn runde_obergrenze(n: u64) -> u64 {
    let mut stufe = 1u64;
    loop {
        if let Some(f) = [10, 12, 16, 20, 30, 40, 60, 80].into_iter().find(|f| f * stufe >= n) {
            return f * stufe;
        }
        stufe *= 10;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zahlen_lesbar() {
        for (n, soll) in [
            (0, "0"),
            (999, "999"),
            (1_000, "1 Tsd."),
            (1_250, "1,2 Tsd."),
            (45_300, "45 Tsd."),
            (1_000_000, "1 Mio."),
            (1_260_000, "1,3 Mio."),
            (2_500_000_000, "2,5 Mrd."),
        ] {
            assert_eq!(kurz(n), soll, "{n}");
        }
        assert_eq!(tausender(1_234_567), "1.234.567");
        assert_eq!(tausender(12), "12");
        assert_eq!(runde_obergrenze(0), 10);
        assert_eq!(runde_obergrenze(61_000), 80_000);
        assert_eq!(runde_obergrenze(100_000), 100_000);
    }
}
