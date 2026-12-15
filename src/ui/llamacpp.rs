//! Reiter „llama.cpp“: installieren, aktualisieren, Aenderungen, Ordner.
//! Nach neuen Versionen sieht er beim Start und danach einmal am Tag selbst nach.

use super::elemente::*;
use super::ordner::{OrdnerWahl, Zweck};
use crate::kern::{Art, Befehl, Geteilt};
use crate::vorgang::Vorgang;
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
}

impl Stand {
    /// Die neueste Version, wenn sie neuer ist als die installierte
    fn update(&self) -> Option<&updater::Release> {
        self.neueste.as_ref().filter(|n| self.lokal.is_some_and(|b| b < n.build))
    }
}

/// Gemeinsamer Stand von Fenster und Hintergrundarbeit
#[derive(Clone)]
pub struct LlamaCpp {
    stand: Arc<Mutex<Stand>>,
    pub vorgang: Vorgang,
    z: Geteilt,
    kern: Sender<Befehl>,
}

impl LlamaCpp {
    pub fn neu(z: Geteilt, kern: Sender<Befehl>) -> LlamaCpp {
        let l = LlamaCpp { stand: Default::default(), vorgang: Default::default(), z, kern };
        let h = l.clone();
        std::thread::spawn(move || {
            h.lokal_lesen();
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

    /// Installierte Fassung neu feststellen (auch nach einem Wechsel des Ordners)
    pub fn lokal_lesen(&self) {
        let lokal = updater::lokaler_build();
        self.stand().lokal = lokal;
    }

    pub fn installiert(&self) -> bool {
        self.stand().lokal.is_some()
    }

    /// Installierte Version, z. B. „b13171“
    pub fn version(&self) -> String {
        self.stand().lokal.map_or("nicht installiert".into(), |b| format!("b{b}"))
    }

    /// Neue Version, falls es eine gibt
    pub fn update(&self) -> Option<String> {
        self.stand().update().map(|n| format!("b{}", n.build))
    }

    /// Neueste Version und Aenderungen von GitHub holen; false bei einem Fehler
    pub fn pruefen(&self) -> bool {
        let r = self.vorgang.ausfuehren("Prüfe auf eine neue Version …", |_| {
            let neueste = updater::neueste_version().map_err(|e| format!("GitHub nicht erreichbar: {e}"))?;
            let neueste = neueste.ok_or("Für diesen PC gibt es kein passendes Paket.")?;
            let build = neueste.build;
            let (lokal, gemeldet) = {
                let mut s = self.stand();
                let gemeldet = s.neueste.as_ref().is_some_and(|n| n.build == build);
                s.neueste = Some(neueste);
                (s.lokal, gemeldet)
            };
            let Some(von) = lokal.filter(|b| *b < build) else {
                self.stand().eintraege.clear();
                return Ok(String::new());
            };
            if !gemeldet {
                self.z.lock().unwrap().log(format!("Neue llama.cpp-Version b{build} verfügbar (installiert: b{von})"), Art::Info);
            }
            let eintraege = updater::changelog(von, build).unwrap_or_default();
            self.stand().eintraege = eintraege;
            Ok(String::new())
        });
        !matches!(r, Some(Err(_)))
    }

    /// Erstinstallation oder Update: laden, Server anhalten, entpacken, ein angehaltenes Modell wieder starten
    pub fn installieren(&self) {
        let h = self.clone();
        self.vorgang.starten("llama.cpp wird vorbereitet …", move |v| {
            let neueste = h.stand().neueste.clone();
            let n = match neueste {
                Some(n) => n,
                None => updater::neueste_version()?.ok_or("Für diesen PC gibt es kein passendes Paket.")?,
            };
            let r = h.laden_und_installieren(&n, v);
            if let Err(e) = &r {
                h.z.lock().unwrap().log(format!("llama.cpp: {e}"), Art::Fehler);
            }
            r
        });
    }

    fn laden_und_installieren(&self, n: &updater::Release, v: &Vorgang) -> Result<String, String> {
        let pakete = updater::herunterladen(n, v)?;
        v.schritt(format!("llama.cpp b{} wird installiert …", n.build));
        let lief = self.z.lock().unwrap().laeuft;
        if lief {
            self.befehl(|a| Befehl::Stopp { antwort: Some(a) })?;
            std::thread::sleep(Duration::from_secs(1));
        }
        let installiert = updater::installieren(&pakete).map_err(|e| format!("Installation fehlgeschlagen: {e}"));
        self.lokal_lesen();
        // auch nach einem Fehler: dann laeuft wieder die alte Fassung
        let neustart = if lief { self.befehl(|a| Befehl::Neustart { antwort: Some(a) }) } else { Ok(()) };
        installiert?;
        if !self.installiert() {
            return Err("llama.cpp ist entpackt, startet aber nicht. Meist ist der Grafiktreiber zu alt.".into());
        }
        {
            let mut s = self.stand();
            s.neueste = Some(n.clone());
            s.eintraege.clear();
        }
        self.z.lock().unwrap().log(format!("llama.cpp b{} installiert", n.build), Art::Ok);
        Ok(match (lief, neustart) {
            (false, _) => format!("llama.cpp b{} ist installiert.", n.build),
            (true, Ok(())) => format!("llama.cpp b{} ist installiert, das Modell startet wieder.", n.build),
            (true, Err(e)) => format!("llama.cpp b{} ist installiert, aber das Modell startet nicht: {e}", n.build),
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

    /// Was installiert wuerde, z. B. „b13331 mit CUDA 13.5, 624 MB“
    pub fn angebot(&self) -> Option<String> {
        self.stand().neueste.as_ref().map(|n| format!("b{} mit {}, {} MB", n.build, n.variante, n.groesse_mb()))
    }

    pub fn zeigen(&self, ui: &mut egui::Ui, ordner: &mut OrdnerWahl) {
        let (lokal, neueste, update) = {
            let s = self.stand();
            (s.lokal, s.neueste.clone(), s.update().cloned())
        };
        let frei = self.vorgang.frei();
        ui.horizontal(|ui| {
            ui.set_min_height(36.0);
            ui.heading("llama.cpp");
            ui.add_space(4.0);
            let (ton, text) = match (&update, lokal, &neueste) {
                (Some(n), ..) => (Ton::Akzent, format!("b{} ist verfügbar", n.build)),
                (None, None, _) => (Ton::Warnung, "nicht installiert".into()),
                (None, _, Some(_)) => (Ton::Gut, "aktuell".into()),
                _ => (Ton::Aus, "noch nicht geprüft".into()),
            };
            punkt(ui, ton);
            hinweis(ui, text);
            rechts(ui, |ui| {
                let hilfe = "Ein laufendes Modell wird dafür angehalten und danach wieder gestartet. \
                             Die alte llama-server.exe bleibt als .alt daneben liegen.";
                if lokal.is_none() {
                    if hauptknopf(ui, frei, symbol::HERUNTERLADEN, "Installieren").clicked() {
                        self.installieren();
                    }
                } else if let Some(n) = &update {
                    let text = format!("Auf b{} aktualisieren", n.build);
                    if hauptknopf(ui, frei, symbol::HERUNTERLADEN, &text).on_hover_text(hilfe).clicked() {
                        self.installieren();
                    }
                }
                if knopf(ui, frei, Some(symbol::NEU_LADEN), "Jetzt prüfen").clicked() {
                    let h = self.clone();
                    std::thread::spawn(move || h.pruefen());
                }
            });
        });
        ui.add_space(8.0);
        vorgang_karte(ui, &self.vorgang);
        karte(ui, |ui| {
            titel(ui, "Version");
            zeile(ui, "Installiert", |ui| ui.label(fett(self.version())));
            zeile(ui, "Neueste", |ui| match &neueste {
                Some(n) => {
                    ui.label(fett(format!("b{}", n.build)));
                    hinweis(ui, format!("vom {} · {}", n.datum, n.variante));
                    ui.hyperlink_to("Release-Seite", &n.seite);
                }
                None => {
                    hinweis(ui, "noch nicht geprüft");
                }
            });
            zeile(ui, "Ordner", |ui| {
                ui.label(RichText::new(konfig::llama_ordner().display().to_string()).monospace());
                if knopf(ui, frei && ordner.frei(), Some(symbol::ORDNER), "Ändern").clicked() {
                    ordner.oeffnen(Zweck::LlamaCpp);
                }
            });
            ui.add_space(4.0);
            hinweis(ui, "Llama Control sieht beim Start und einmal am Tag nach. Installiert wird nur, wenn du klickst.");
        });
        let s = self.stand();
        if !s.eintraege.is_empty() {
            karte(ui, |ui| {
                titel(ui, format!("Änderungen seit deiner Version ({})", s.eintraege.len()));
                for e in &s.eintraege {
                    ui.horizontal(|ui| {
                        hinweis(ui, &e.datum);
                        ui.add(egui::Label::new(&e.text).truncate()).on_hover_text(format!("{}\n{}", e.text, e.autor));
                    });
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_nur_bei_neuerer_version() {
        let r = |build| updater::Release { build, datum: String::new(), seite: String::new(), pakete: Vec::new(), variante: String::new() };
        let update = |lokal, neueste: Option<u32>| Stand { lokal, neueste: neueste.map(r), ..Stand::default() }.update().map(|n| n.build);
        assert_eq!(update(Some(100), Some(101)), Some(101));
        assert_eq!(update(Some(101), Some(101)), None);
        assert_eq!(update(Some(102), Some(101)), None);
        assert_eq!(update(None, Some(101)), None, "ohne Installation ist es kein Update");
        assert_eq!(update(Some(100), None), None);
    }
}
