//! llama.cpp im Reiter „Einstellungen“: installieren, aktualisieren, Aenderungen, Ordner.
//! Nach neuen Versionen sieht er beim Start und danach einmal am Tag selbst nach.

use super::elemente::*;
use super::ordner::{OrdnerWahl, Zweck};
use crate::kern::{Art, Befehl, Geteilt, Steuerung};
use crate::llamacpp::{self, Aenderung, Fassung};
use crate::vorgang::{Ergebnis, Vorgang};
use crate::{hilfsmodelle, konfig, threads};
use eframe::egui;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

#[derive(Default)]
struct Stand {
    /// installierter Build
    lokal: Option<u32>,
    neueste: Option<Fassung>,
    aenderungen: Vec<Aenderung>,
}

impl Stand {
    /// Die neueste Fassung, wenn sie neuer ist als die installierte
    fn update(&self) -> Option<&Fassung> {
        self.neueste.as_ref().filter(|n| self.lokal.is_some_and(|b| b < n.build))
    }
}

/// Kopien teilen sich den Stand; so benutzen ihn Fenster und Hintergrundarbeit gemeinsam
#[derive(Clone)]
pub struct LlamaCpp {
    stand: Arc<Mutex<Stand>>,
    vorgang: Vorgang,
    z: Geteilt,
    kern: Steuerung,
    ordner: OrdnerWahl,
}

impl LlamaCpp {
    pub fn neu(z: Geteilt, kern: Steuerung, ordner: OrdnerWahl) -> LlamaCpp {
        let l = LlamaCpp { stand: Default::default(), vorgang: Default::default(), z, kern, ordner };
        let h = l.clone();
        threads::taeglich(move || {
            h.lokal_lesen();
            h.pruefen()
        });
        l
    }

    fn stand(&self) -> MutexGuard<'_, Stand> {
        threads::sperren(&self.stand)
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

    // ------------------------------------------------------------ Arbeit im Hintergrund

    fn lokal_lesen(&self) {
        let lokal = llamacpp::installierter_build();
        self.stand().lokal = lokal;
    }

    /// Neueste Version und Aenderungen von GitHub holen; false bei einem Fehler
    fn pruefen(&self) -> bool {
        let r = self.vorgang.ausfuehren("Prüfe auf eine neue Version …", |_| {
            let neueste = llamacpp::neueste_fassung()?;
            let build = neueste.build;
            let (lokal, vorher) = {
                let mut s = self.stand();
                (s.lokal, s.neueste.replace(neueste))
            };
            let mut aenderungen = Vec::new();
            if let Some(von) = lokal.filter(|b| *b < build) {
                if vorher.is_none_or(|v| v.build != build) {
                    self.z.log(format!("Neue llama.cpp-Version b{build} verfügbar (installiert: b{von})"), Art::Info);
                }
                aenderungen = llamacpp::aenderungen(von, build).unwrap_or_default();
            }
            self.stand().aenderungen = aenderungen;
            Ok(String::new())
        });
        !matches!(r, Some(Err(_)))
    }

    /// Ein anderer Ordner gilt: feststellen, was dort liegt
    pub fn ordner_gewaehlt(&self) {
        let h = self.clone();
        std::thread::spawn(move || {
            h.lokal_lesen();
            // welche Pakete noetig sind, haengt vom Ordner ab
            h.pruefen();
            if !h.installiert() {
                h.vorgang.melden(Ok("Dort liegt noch kein llama.cpp, „Installieren“ legt es dort an.".into()));
            }
        });
    }

    /// Erstinstallation oder Update: laden, Server anhalten, entpacken, ein angehaltenes Modell wieder starten
    fn installieren(&self) {
        let h = self.clone();
        self.vorgang.starten("llama.cpp wird vorbereitet …", move |v| {
            let bekannt = h.stand().neueste.clone();
            let ergebnis = bekannt.map_or_else(llamacpp::neueste_fassung, Ok).and_then(|f| h.laden_und_installieren(f, v));
            if let Err(e) = &ergebnis {
                h.z.log(format!("llama.cpp: {e}"), Art::Fehler);
            }
            ergebnis
        });
    }

    fn laden_und_installieren(&self, f: Fassung, v: &Vorgang) -> Ergebnis {
        const FRIST: Duration = Duration::from_secs(60);
        let pakete = llamacpp::herunterladen(&f, v)?;
        let build = f.build;
        v.schritt(format!("llama.cpp b{build} wird installiert …"));
        let lief = self.z.lesen().laeuft;
        if lief {
            self.kern.ausfuehren(Befehl::Stopp, FRIST)?;
            std::thread::sleep(Duration::from_secs(1));
        }
        // sie benutzen dieselbe exe; die naechste Anfrage startet sie wieder
        hilfsmodelle::alle_beenden();
        let installiert = llamacpp::installieren(&pakete);
        self.lokal_lesen();
        // auch nach einem Fehler: dann laeuft wieder die alte Fassung
        let neustart = lief.then(|| self.kern.ausfuehren(Befehl::Neustart, FRIST));
        installiert.map_err(|e| format!("Installation fehlgeschlagen: {e}"))?;
        if !self.installiert() {
            return Err("llama.cpp ist entpackt, startet aber nicht. Meist ist der Grafiktreiber zu alt.".into());
        }
        {
            let mut s = self.stand();
            s.neueste = Some(f);
            s.aenderungen.clear();
        }
        self.z.log(format!("llama.cpp b{build} installiert"), Art::Ok);
        Ok(match neustart {
            None => format!("llama.cpp b{build} ist installiert."),
            Some(Ok(_)) => format!("llama.cpp b{build} ist installiert, das Modell startet wieder."),
            Some(Err(e)) => format!("llama.cpp b{build} ist installiert, aber das Modell startet nicht: {e}"),
        })
    }

    // ------------------------------------------------------------ Anzeige

    /// Schritt der Einrichtung: installieren oder einen Ordner angeben
    pub fn einrichten(&self, ui: &mut egui::Ui) {
        if self.installiert() {
            hinweis(ui, format!("{} in {}", self.version(), konfig::llama_ordner().display()));
            return;
        }
        let frei = self.vorgang.frei() && self.ordner.frei();
        let angebot = self.stand().neueste.as_ref().map(|n| format!("b{} mit {}, {} MB", n.build, n.variante, n.groesse_mb()));
        let w = installzeile(ui, frei, true, &konfig::llama_ordner(), &angebot.unwrap_or_default());
        if w.installieren {
            self.installieren();
        }
        if w.anderer_ordner {
            self.ordner.oeffnen(Zweck::LlamaCpp);
        }
        vorgang_zeile(ui, &self.vorgang);
    }

    pub fn zeigen(&self, ui: &mut egui::Ui) {
        let (lokal, neueste, update) = {
            let s = self.stand();
            (s.lokal, s.neueste.clone(), s.update().map(|n| n.build))
        };
        let frei = self.vorgang.frei();
        karte(ui, |ui| {
            titel_einfach(ui, "llama.cpp");
            zeile(ui, "Version", |ui| {
                ui.label(fett(self.version()));
                match (&neueste, update) {
                    (Some(n), Some(b)) => {
                        hinweis(ui, format!("b{b} ist verfügbar")).on_hover_text(format!("vom {} · {}", n.datum, n.variante));
                    }
                    (Some(_), None) if lokal.is_some() => {
                        hinweis(ui, "aktuell");
                    }
                    _ => {}
                }
                let text = update.map(|b| format!("Auf b{b} aktualisieren")).or(lokal.is_none().then(|| "Installieren".into()));
                if let Some(text) = text {
                    let hilfe = "Ein laufendes Modell wird dafür angehalten und danach wieder gestartet. \
                                 Die alte llama-server.exe bleibt als .alt daneben liegen.";
                    if hauptknopf(ui, frei, symbol::HERUNTERLADEN, &text).on_hover_text(hilfe).clicked() {
                        self.installieren();
                    }
                }
                if symbolknopf(ui, frei, symbol::NEU_LADEN, "Jetzt nach neuer Version sehen").clicked() {
                    let h = self.clone();
                    std::thread::spawn(move || h.pruefen());
                }
            });
            if ordnerzeile(ui, "Ordner", &konfig::llama_ordner(), frei && self.ordner.frei()) {
                self.ordner.oeffnen(Zweck::LlamaCpp);
            }
            vorgang_zeile(ui, &self.vorgang);
        });
        let s = self.stand();
        if let Some(n) = neueste.filter(|_| !s.aenderungen.is_empty()) {
            klappkarte(ui, "Was ist neu?", &format!("{} Änderungen", s.aenderungen.len()), false, |ui| {
                for a in &s.aenderungen {
                    ui.horizontal(|ui| {
                        hinweis(ui, &a.datum);
                        ui.add(egui::Label::new(&a.text).truncate()).on_hover_text(format!("{}\n{}", a.text, a.autor));
                    });
                }
                ui.hyperlink_to("Release-Seite", &n.seite);
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_nur_bei_neuerer_version() {
        let fassung = |build| Fassung { build, ..Default::default() };
        let update = |lokal, neueste: Option<u32>| {
            let s = Stand { lokal, neueste: neueste.map(fassung), ..Stand::default() };
            s.update().map(|n| n.build)
        };
        assert_eq!(update(Some(100), Some(101)), Some(101));
        assert_eq!(update(Some(101), Some(101)), None);
        assert_eq!(update(Some(102), Some(101)), None);
        assert_eq!(update(None, Some(101)), None, "ohne Installation ist es kein Update");
        assert_eq!(update(Some(100), None), None);
    }
}
