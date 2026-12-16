//! Reiter „Startoptionen“ von ComfyUI: die haeufigen als Schalter, alle uebrigen als Text.

use super::Dienste;
use crate::comfy;
use crate::ui::elemente::*;
use crate::ui::ordner::Zweck;
use crate::{argumente, comfy::BildEinstellungen};
use eframe::egui;

impl Dienste {
    pub(super) fn startoptionen(&mut self, ui: &mut egui::Ui) {
        if self.comfy.laeuft() {
            hinweis(ui, "ComfyUI läuft gerade. Änderungen gelten ab dem nächsten Start.");
        }
        karte(ui, |ui| {
            titel_einfach(ui, "Ordner und Adresse");
            self.modellordner(ui);
            let (b, geaendert) = self.entwuerfe.comfy.bearbeiten();
            zeile(ui, "Adresse von ComfyUI", |ui| {
                *geaendert |= textfeld(ui, &mut b.comfy_url, 420.0, "http://127.0.0.1:8188").changed();
            });
        });
        let (b, geaendert) = self.entwuerfe.comfy.bearbeiten();
        karte(ui, |ui| {
            titel_einfach(ui, "Speicher und Anzeige");
            *geaendert |= haeufige(ui, &mut b.comfy_argumente);
        });
        karte(ui, |ui| *geaendert |= alle(ui, b));
    }

    /// Zeile mit dem Ordner der Bildmodelle
    fn modellordner(&mut self, ui: &mut egui::Ui) {
        let b = self.entwuerfe.comfy.bearbeiten().0;
        let (pfad, eigener) = (b.modelle_pfad(), !b.modell_ordner.is_empty());
        let frei = self.ordner.frei() && self.litellm.vorgang.frei();
        zeile(ui, "Modellordner", |ui| {
            pfadtext(ui, &pfad, 230.0);
            if knopf(ui, frei, Some(symbol::ORDNER), "Ändern").clicked() {
                self.ordner.oeffnen(Zweck::ComfyModelle);
            }
            let hilfe = "wieder der Ordner „models“ in ComfyUI";
            if eigener && knopf(ui, frei, None, "Standard").on_hover_text(hilfe).clicked() {
                self.comfy_modelle_gewaehlt(String::new());
            }
        });
        if !pfad.is_dir() {
            meldung(ui, Ton::Fehler, "Diesen Ordner gibt es nicht.");
        }
    }

    /// Gewaehlter Modellordner; gilt sofort, ausser es gibt daneben schon Ungespeichertes
    pub fn comfy_modelle_gewaehlt(&mut self, ordner: String) {
        let nur_der_ordner = !self.entwuerfe.geaendert();
        let (b, geaendert) = self.entwuerfe.comfy.bearbeiten();
        b.modell_ordner = ordner;
        *geaendert = true;
        self.comfy.dateien_vergessen();
        if nur_der_ordner {
            self.speichern();
        }
    }
}

/// true nach einer Aenderung
fn haeufige(ui: &mut egui::Ui, a: &mut Vec<String>) -> bool {
    let vorher = a.clone();
    zeile(ui, "Grafikspeicher", |ui| {
        const ARTEN: [(&str, &str); 4] =
            [("", "Automatisch"), ("--highvram", "Modelle behalten"), ("--novram", "Minimal"), ("--cpu", "Nur Prozessor")];
        // davon gilt immer nur eine; die letzten beiden lassen sich nur als Text eintragen
        const ALLE: [&str; 5] = ["--highvram", "--novram", "--cpu", "--lowvram", "--gpu-only"];
        let alt = ALLE.into_iter().find(|n| argumente::hat(a, n)).unwrap_or("");
        let mut neu = alt;
        segmente(ui, &mut neu, &ARTEN);
        if neu != alt {
            argumente::schalten(a, alt, false);
            argumente::schalten(a, neu, !neu.is_empty());
        }
    });
    zeile(ui, "Für andere freihalten", |ui| {
        const OPTION: &str = "--reserve-vram";
        let mut gb: f32 = argumente::wert(a, OPTION).and_then(|w| w.parse().ok()).unwrap_or(0.0);
        zahl_stil(ui);
        let feld = egui::DragValue::new(&mut gb).range(0.0..=64.0).speed(0.1).max_decimals(1).suffix(" GB");
        if ui.add_sized([122.0, 32.0], feld).changed() {
            let text = ((gb * 10.0).round() / 10.0).to_string();
            argumente::wert_setzen(a, OPTION, (gb > 0.0).then_some(&text));
        }
        hinweis(ui, if gb > 0.0 { "bleiben für Windows und andere Programme frei" } else { "0 = ComfyUI entscheidet" });
    });
    zeile(ui, "Arbeitsspeicher schonen", |ui| {
        const OPTION: &str = "--disable-pinned-memory";
        let mut an = argumente::hat(a, OPTION);
        if schalter(ui, &mut an, "Modelle nicht fest im RAM verankern").changed() {
            argumente::schalten(a, OPTION, an);
        }
    });
    zeile(ui, "Vorschau", |ui| {
        const OPTION: &str = "--preview-method";
        let mut an = argumente::wert(a, OPTION).is_some_and(|w| w != "none");
        if schalter(ui, &mut an, "Bild schon beim Rechnen zeigen").changed() {
            argumente::wert_setzen(a, OPTION, an.then_some("auto"));
        }
    });
    *a != vorher
}

/// Alle Optionen als Text und der fertige Befehl; true nach einer Aenderung
fn alle(ui: &mut egui::Ui, b: &mut BildEinstellungen) -> bool {
    let vorher = b.comfy_argumente.clone();
    ui.horizontal(|ui| {
        titel(ui, "Alle Optionen");
        rechts(ui, |ui| {
            let vorgabe = comfy::argumente_vorgabe();
            if b.comfy_argumente != vorgabe && knopf(ui, true, None, "Zurücksetzen").clicked() {
                b.comfy_argumente = vorgabe;
            }
        });
    });
    argumentfeld(ui, "comfy_argumente", &mut b.comfy_argumente);
    ui.add_space(4.0);
    hinweis(ui, "So wird ComfyUI gestartet:");
    let befehl = format!("python_embeded\\python.exe {}", argumente::text(&b.startargumente()));
    ui.add(egui::Label::new(fest(befehl)).wrap());
    ui.hyperlink_to("Liste aller Optionen", "https://docs.comfy.org/development/comfyui-server/startup-flags");
    b.comfy_argumente != vorher
}
