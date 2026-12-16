//! Schluessel im Reiter „Anbieter“ von LiteLLM: je Schluessel eine Karte.

use super::Dienste;
use super::entwuerfe::Schluessel;
use crate::litellm::{self, Anbieter, MASTER_KEY};
use crate::system;
use crate::ui::elemente::*;
use eframe::egui;

impl Dienste {
    pub(super) fn schluessel(&mut self, ui: &mut egui::Ui) {
        titel_einfach(ui, "Schlüssel");
        hinweis(
            ui,
            "Schlüssel liegen nur auf diesem PC, in der .env im LiteLLM-Ordner. Gibt es eine gleichnamige Windows-Variable, gilt diese.",
        );
        ui.add_space(4.0);
        let anbieter = litellm::anbieter_laden().anbieter;
        let mut weg = None;
        let (zeilen, geaendert) = self.entwuerfe.schluessel.bearbeiten();
        for (i, s) in zeilen.iter_mut().enumerate() {
            karte(ui, |ui| {
                let k = schluessel_karte(ui, s, &anbieter);
                *geaendert |= k.geaendert;
                if k.entfernen {
                    weg = Some(i);
                }
            });
        }
        if let Some(i) = weg {
            zeilen.remove(i);
            *geaendert = true;
        }
        if knopf(ui, true, Some(symbol::PLUS), "Schlüssel hinzufügen").clicked() {
            zeilen.push(Schluessel { neu: true, ..Default::default() });
            *geaendert = true;
        }
    }
}

#[derive(Default)]
struct Klick {
    geaendert: bool,
    entfernen: bool,
}

fn schluessel_karte(ui: &mut egui::Ui, s: &mut Schluessel, anbieter: &[Anbieter]) -> Klick {
    let mut k = Klick::default();
    let windows = system::benutzer_variable(&s.name).is_some();
    ui.horizontal(|ui| {
        if s.neu {
            k.geaendert |= textfeld(ui, &mut s.name, 300.0, "NAME_DES_SCHLUESSELS").changed();
        } else {
            titel(ui, wofuer(&s.name, anbieter));
        }
        let (ton, quelle) = match (windows, s.wert.is_empty()) {
            (true, _) => (Ton::Gut, "aus Windows-Variable"),
            (false, false) => (Ton::Gut, "aus .env"),
            (false, true) => (Ton::Fehler, "fehlt"),
        };
        punkt(ui, ton);
        hinweis(ui, quelle);
        rechts(ui, |ui| {
            if s.name != MASTER_KEY && !windows {
                k.entfernen = symbolknopf(ui, true, symbol::PAPIERKORB, "Schlüssel entfernen").clicked();
            }
        });
    });
    if s.name == MASTER_KEY {
        hinweis(ui, format!("{MASTER_KEY} · Programme wie OpenCode schicken ihn als LITELLM_API_KEY mit"));
    } else if !s.neu {
        hinweis(ui, s.name.as_str());
    }
    if windows {
        hinweis(ui, "Ändern in den Windows-Einstellungen unter „Umgebungsvariablen“.");
        return k;
    }
    ui.horizontal(|ui| {
        let breite = (ui.available_width() - 120.0).min(760.0);
        let feld = egui::TextEdit::singleline(&mut s.wert)
            .password(!s.offen)
            .font(egui::TextStyle::Monospace)
            .hint_text("Schlüssel einfügen")
            .align(egui::Align2::LEFT_CENTER);
        k.geaendert |= ui.add_sized([breite, 32.0], feld).changed();
        if knopf(ui, true, None, if s.offen { "Verbergen" } else { "Anzeigen" }).clicked() {
            s.offen = !s.offen;
        }
    });
    k
}

/// Wer den Schluessel benutzt
fn wofuer(name: &str, anbieter: &[Anbieter]) -> String {
    if name == MASTER_KEY {
        return "Zugang zu LiteLLM".into();
    }
    let nutzer: Vec<&str> = anbieter.iter().filter(|a| a.schluessel_env == name).map(|a| a.name.as_str()).collect();
    if nutzer.is_empty() { "Nicht benutzt".into() } else { nutzer.join(", ") }
}
