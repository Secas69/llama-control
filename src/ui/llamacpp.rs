//! Reiter „llama.cpp“: installierte und neueste Version, Aktualisieren, Aenderungen.
//! Nach neuen Versionen sieht er beim Start und danach einmal am Tag selbst nach.

use super::elemente::*;
use crate::kern::{Art, Befehl, Geteilt};
use crate::{konfig, updater};
use eframe::egui::{self, RichText};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

/// Abstand der selbsttaetigen Pruefungen; nach einem Fehler (etwa noch kein Netz) frueher
pub const PRUEFEN_ALLE: Duration = Duration::from_secs(24 * 3600);
pub const PRUEFEN_NACH_FEHLER: Duration = Duration::from_secs(10 * 60);

#[derive(Default)]
struct Stand {
    lokal: Option<u32>,
    neueste: Option<updater::Release>,
    eintraege: Vec<updater::Eintrag>,
    /// was gerade im Hintergrund laeuft
    arbeit: Option<String>,
    /// geladene und gesamte Bytes
    fortschritt: Option<(u64, u64)>,
    ergebnis: Option<Result<String, String>>,
}

impl Stand {
    /// Die neueste Version, wenn sie neuer ist als die installierte
    fn update(&self) -> Option<&updater::Release> {
        self.neueste.as_ref().filter(|n| self.lokal.is_none_or(|b| b < n.build))
    }
}

/// Gemeinsamer Stand von Fenster und Hintergrundarbeit
#[derive(Clone)]
pub struct LlamaCpp {
    stand: Arc<Mutex<Stand>>,
    z: Geteilt,
    kern: Sender<Befehl>,
}

impl LlamaCpp {
    pub fn neu(z: Geteilt, kern: Sender<Befehl>) -> LlamaCpp {
        let l = LlamaCpp { stand: Default::default(), z, kern };
        let h = l.clone();
        std::thread::spawn(move || {
            let lokal = updater::lokaler_build();
            h.stand().lokal = lokal;
            loop {
                let ok = h.pruefen();
                std::thread::sleep(if ok { PRUEFEN_ALLE } else { PRUEFEN_NACH_FEHLER });
            }
        });
        l
    }

    fn stand(&self) -> MutexGuard<'_, Stand> {
        self.stand.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Installierte Version, z. B. „b13171“
    pub fn version(&self) -> String {
        self.stand().lokal.map_or("?".into(), |b| format!("b{b}"))
    }

    /// Neue Version, falls es eine gibt
    pub fn update(&self) -> Option<String> {
        self.stand().update().map(|n| format!("b{}", n.build))
    }

    /// Hintergrundarbeit anmelden; false, wenn schon eine laeuft
    fn beginnen(&self, text: &str) -> bool {
        let mut s = self.stand();
        if s.arbeit.is_some() {
            return false;
        }
        s.arbeit = Some(text.into());
        s.ergebnis = None;
        true
    }

    fn beenden(&self, ergebnis: Result<String, String>) {
        let mut s = self.stand();
        s.arbeit = None;
        s.fortschritt = None;
        s.ergebnis = Some(ergebnis);
    }

    /// Neueste Version und Aenderungen von GitHub holen; false bei einem Fehler
    fn pruefen(&self) -> bool {
        if !self.beginnen("Prüfe auf eine neue Version …") {
            return true;
        }
        let neueste = match updater::neueste_version() {
            Ok(Some(n)) => n,
            Ok(None) => {
                self.beenden(Err("Kein passendes Release gefunden.".into()));
                return true;
            }
            Err(e) => {
                self.beenden(Err(format!("GitHub nicht erreichbar: {e}")));
                return false;
            }
        };
        let build = neueste.build;
        let (lokal, schon_gemeldet) = {
            let mut s = self.stand();
            let schon = s.neueste.as_ref().is_some_and(|n| n.build == build);
            s.neueste = Some(neueste);
            (s.lokal, schon)
        };
        let Some(von) = lokal.filter(|b| *b < build) else {
            let aktuell = lokal.is_some();
            self.stand().eintraege.clear();
            self.beenden(Ok(if aktuell { "llama.cpp ist aktuell.".into() } else { format!("Neueste Version: b{build}.") }));
            return true;
        };
        if !schon_gemeldet {
            self.z.lock().unwrap().log(format!("Neue llama.cpp-Version b{build} verfügbar (installiert: b{von})"), Art::Info);
        }
        let eintraege = updater::changelog(von, build).unwrap_or_default();
        self.stand().eintraege = eintraege;
        self.beenden(Ok(format!("Neue Version b{build} verfügbar.")));
        true
    }

    /// Laden, Server anhalten, installieren; ein dafuer angehaltenes Modell danach wieder starten
    fn aktualisieren(&self, n: &updater::Release) {
        if !self.beginnen(&format!("b{} wird geladen …", n.build)) {
            return;
        }
        let ergebnis = self.laden_und_installieren(n);
        if let Err(e) = &ergebnis {
            self.z.lock().unwrap().log(format!("llama.cpp-Update: {e}"), Art::Fehler);
        }
        self.beenden(ergebnis);
    }

    fn laden_und_installieren(&self, n: &updater::Release) -> Result<String, String> {
        let zip = konfig::daten_ordner().join("updates").join(&n.zip_name);
        updater::herunterladen(&n.zip_url, &zip, |g, t| self.stand().fortschritt = Some((g, t)))
            .map_err(|e| format!("Download fehlgeschlagen: {e}"))?;
        {
            let mut s = self.stand();
            s.fortschritt = None;
            s.arbeit = Some(format!("b{} wird installiert …", n.build));
        }
        let lief = self.z.lock().unwrap().laeuft;
        if lief {
            self.befehl(|a| Befehl::Stopp { antwort: Some(a) })?;
            std::thread::sleep(Duration::from_secs(1));
        }
        let installiert = updater::installieren(&zip).map_err(|e| format!("Installation fehlgeschlagen: {e}"));
        let lokal = updater::lokaler_build();
        self.stand().lokal = lokal;
        // auch nach einem Fehler: dann laeuft wieder die alte Fassung
        let neustart = if lief { self.befehl(|a| Befehl::Neustart { antwort: Some(a) }) } else { Ok(()) };
        installiert?;
        self.stand().eintraege.clear();
        self.z.lock().unwrap().log(format!("llama.cpp b{} installiert", n.build), Art::Ok);
        Ok(match (lief, neustart) {
            (false, _) => format!("b{} ist installiert.", n.build),
            (true, Ok(())) => format!("b{} ist installiert, das Modell startet wieder.", n.build),
            (true, Err(e)) => format!("b{} ist installiert, aber das Modell startet nicht: {e}", n.build),
        })
    }

    fn befehl(&self, mach: impl FnOnce(crate::kern::Antwort) -> Befehl) -> Result<(), String> {
        let (tx, rx) = channel();
        self.kern.send(mach(tx)).map_err(|_| "Steuerung beendet.".to_string())?;
        match rx.recv_timeout(Duration::from_secs(60)) {
            Ok((true, _)) => Ok(()),
            Ok((false, m)) => Err(m),
            Err(_) => Err("Zeitüberschreitung in der Steuerung.".into()),
        }
    }

    pub fn zeigen(&self, ui: &mut egui::Ui) {
        let s = self.stand();
        let frei = s.arbeit.is_none();
        let update = s.update().cloned();
        let mut pruefen = false;
        let mut aktualisieren = false;
        ui.heading(RichText::new("llama.cpp").strong());
        ui.add_space(6.0);
        egui::Grid::new("llamacpp").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
            ui.label("Installiert");
            ui.label(RichText::new(s.lokal.map_or("unbekannt".into(), |b| format!("b{b}"))).strong());
            ui.end_row();
            ui.label("Neueste (Windows, CUDA)");
            ui.horizontal(|ui| match &s.neueste {
                Some(n) => {
                    ui.label(RichText::new(format!("b{} vom {}", n.build, n.datum)).strong());
                    ui.hyperlink_to("Release-Seite", &n.seite);
                }
                None => {
                    ui.label("noch nicht geprüft");
                }
            });
            ui.end_row();
            ui.label("Ordner");
            ui.label(RichText::new(konfig::LLAMA_ORDNER).monospace());
            ui.end_row();
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if let Some(n) = &update {
                let knopf =
                    egui::Button::new(RichText::new(format!("Auf b{} aktualisieren", n.build)).strong()).fill(AKZENT.gamma_multiply(0.85));
                aktualisieren = ui.add_enabled(frei, knopf).clicked();
            }
            pruefen = ui.add_enabled(frei, egui::Button::new("Jetzt prüfen")).clicked();
        });
        if update.is_some() {
            hinweis(
                ui,
                "Lädt die neue Version und installiert sie. Ein laufendes Modell wird dafür angehalten und danach wieder gestartet. \
                 Die alte llama-server.exe bleibt als .alt daneben liegen.",
            );
        }
        ui.add_space(6.0);
        if let Some(a) = &s.arbeit {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(a);
            });
            ui.ctx().request_repaint_after(Duration::from_millis(200));
        }
        if let Some((g, t)) = s.fortschritt {
            let anteil = if t > 0 { g as f32 / t as f32 } else { 0.0 };
            let text = format!("{} von {} MB", g / 1_048_576, t / 1_048_576);
            ui.add(egui::ProgressBar::new(anteil).desired_width(420.0).text(text));
        }
        match &s.ergebnis {
            Some(Ok(m)) => {
                ui.label(RichText::new(m).color(GRUEN));
            }
            Some(Err(m)) => {
                ui.label(RichText::new(m).color(ROT));
            }
            None => {}
        }
        if !s.eintraege.is_empty() {
            ui.add_space(8.0);
            ui.separator();
            titel(ui, format!("Änderungen seit deiner Version ({})", s.eintraege.len()));
            egui::Grid::new("aenderungen").num_columns(2).striped(true).spacing([14.0, 4.0]).show(ui, |ui| {
                for e in &s.eintraege {
                    hinweis(ui, &e.datum);
                    ui.label(RichText::new(&e.text).small()).on_hover_text(&e.autor);
                    ui.end_row();
                }
            });
        }
        drop(s);
        let h = self.clone();
        if pruefen {
            std::thread::spawn(move || h.pruefen());
        } else if let Some(n) = update.filter(|_| aktualisieren) {
            std::thread::spawn(move || h.aktualisieren(&n));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_nur_bei_neuerer_version() {
        let r =
            |build| updater::Release { build, datum: String::new(), zip_name: String::new(), zip_url: String::new(), seite: String::new() };
        let update = |lokal, neueste: Option<u32>| Stand { lokal, neueste: neueste.map(r), ..Stand::default() }.update().map(|n| n.build);
        assert_eq!(update(Some(100), Some(101)), Some(101));
        assert_eq!(update(Some(101), Some(101)), None);
        assert_eq!(update(Some(102), Some(101)), None);
        assert_eq!(update(None, Some(101)), Some(101), "noch nichts installiert");
        assert_eq!(update(Some(100), None), None);
    }
}
