//! LiteLLM: Kopf mit Start und Stopp, Uebersicht, Version und Installation.

use super::Dienste;
use crate::kern::{Art, Geteilt};
use crate::konfig::{self, Einstellungen};
use crate::litellm::{self, MINDESTALTER_TAGE, Version};
use crate::threads::{self, sperren};
use crate::ui::elemente::*;
use crate::ui::ordner::Zweck;
use crate::vorgang::{Ergebnis, Vorgang};
use crate::{felder, system};
use eframe::egui;
use serde_json::Value;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

#[derive(Default)]
struct Stand {
    installiert: Option<String>,
    /// von PyPI; leer, bis die Liste einmal da war
    versionen: Vec<Version>,
    /// warum sie sich zuletzt nicht holen liess
    fehler: Option<String>,
}

/// Was das Fenster ueber LiteLLM weiss. Kopien teilen sich Stand und Vorgang mit der Hintergrundarbeit.
#[derive(Clone, Default)]
pub struct LiteLlm {
    pub vorgang: Vorgang,
    stand: Arc<Mutex<Stand>>,
    /// in der Liste der Versionen gewaehlt
    wahl: String,
}

impl LiteLlm {
    /// Sieht beim Start und danach einmal am Tag nach einer neuen Version
    pub fn neu(z: &Geteilt) -> LiteLlm {
        let l = LiteLlm::default();
        let (h, z) = (l.clone(), z.clone());
        let mut gemeldet = None;
        threads::taeglich(move || {
            h.installiert_lesen();
            let ok = h.versionen_holen();
            let update = h.update();
            if let Some(n) = update.as_ref().filter(|_| update != gemeldet) {
                z.log(format!("Neue LiteLLM-Version {n} verfügbar (Reiter LiteLLM)"), Art::Info);
            }
            gemeldet = update;
            ok
        });
        l
    }

    fn stand(&self) -> MutexGuard<'_, Stand> {
        sperren(&self.stand)
    }

    /// Dauert einen Moment, weil Python dafuer startet
    fn installiert_lesen(&self) {
        let version = litellm::version_installiert();
        self.stand().installiert = version;
    }

    /// false, wenn PyPI nicht antwortet; eine schon geholte Liste bleibt dann stehen
    fn versionen_holen(&self) -> bool {
        if self.stand().installiert.is_none() {
            return true; // ohne LiteLLM gibt es nichts zu vergleichen
        }
        let ergebnis = litellm::versionen();
        let mut s = self.stand();
        match ergebnis {
            Ok(liste) => (s.versionen, s.fehler) = (liste, None),
            Err(e) => s.fehler = Some(e),
        }
        s.fehler.is_none()
    }

    /// Empfohlene Version, wenn sie neuer ist als die installierte
    pub fn update(&self) -> Option<String> {
        let s = self.stand();
        litellm::update_fuer(s.installiert.as_ref()?, &s.versionen).map(|v| v.nummer.clone())
    }

    /// Arbeit im Hintergrund, nach der eine andere Version installiert sein kann
    fn aendern(&self, text: &str, arbeit: impl FnOnce(&Vorgang) -> Ergebnis + Send + 'static) {
        let h = self.clone();
        self.vorgang.starten(text, move |v| {
            let ergebnis = arbeit(v);
            h.installiert_lesen();
            if h.stand().versionen.is_empty() {
                h.versionen_holen();
            }
            ergebnis
        });
    }
}

impl Dienste {
    pub(super) fn litellm_kopf(&mut self, ui: &mut egui::Ui, einst: &Einstellungen) {
        let pid = litellm::pid();
        let (ton, stand) = match pid {
            Some(p) => (Ton::Gut, format!("läuft unter http://127.0.0.1:{} · Prozess {p}", einst.litellm_port)),
            None => (Ton::Aus, "gestoppt".into()),
        };
        let frei = self.litellm.vorgang.frei();
        kopfzeile(ui, "LiteLLM", ton, &stand, |ui| {
            let starten = if pid.is_some() {
                if knopf(ui, frei, Some(symbol::STOPP), "Stopp").clicked() {
                    litellm::anhalten(&self.z);
                }
                knopf(ui, frei, Some(symbol::NEU_LADEN), "Neu starten").clicked()
            } else {
                hauptknopf(ui, frei, symbol::START, "Starten").clicked()
            };
            if starten {
                let z = self.z.clone();
                self.litellm.vorgang.starten("LiteLLM startet …", move |_| {
                    litellm::neu_starten(&z);
                    std::thread::sleep(Duration::from_secs(1));
                    litellm::pid().map(|_| "LiteLLM ist gestartet.".into()).ok_or("LiteLLM läuft nicht, siehe Protokoll.".into())
                });
            }
            if symbolknopf(ui, true, symbol::ORDNER, "LiteLLM-Ordner öffnen").clicked() {
                system::im_explorer(&litellm::ordner());
            }
        });
        vorgang_zeile(ui, &self.litellm.vorgang);
    }

    /// Erstinstallation oder Ordner angeben; auch im Schritt der Einrichtung
    pub fn litellm_einrichten(&mut self, ui: &mut egui::Ui, haupt: bool) {
        if litellm::eingerichtet() {
            let version = self.litellm.stand().installiert.clone().unwrap_or_default();
            hinweis(ui, format!("LiteLLM {version} in {}", litellm::ordner().display()));
        } else {
            let frei = self.litellm.vorgang.frei() && self.ordner.frei();
            let w = installzeile(ui, frei, haupt, &litellm::ordner(), "etwa 1 GB, bringt sein eigenes Python mit");
            if w.installieren {
                let z = self.z.clone();
                self.litellm.aendern("LiteLLM wird vorbereitet …", move |v| litellm::einrichten(v, &z));
            }
            if w.anderer_ordner {
                self.ordner.oeffnen(Zweck::LiteLLM);
            }
        }
        vorgang_zeile(ui, &self.litellm.vorgang);
    }

    /// Ein anderer Ordner gilt: Formulare gehoeren zum alten, ein vorhandenes LiteLLM starten
    pub fn litellm_ordner_gewaehlt(&mut self) {
        self.entwuerfe.anbieter = Default::default();
        self.entwuerfe.schluessel = Default::default();
        if !litellm::eingerichtet() {
            return self.litellm.vorgang.melden(Ok("Dort liegt noch kein LiteLLM, „Installieren“ legt es dort an.".into()));
        }
        let z = self.z.clone();
        self.litellm.aendern("LiteLLM startet …", move |_| {
            litellm::neu_starten(&z);
            Ok("Vorhandenes LiteLLM wird benutzt.".into())
        });
    }

    pub(super) fn litellm_uebersicht(&mut self, ui: &mut egui::Ui, einst: &mut Einstellungen) {
        let fremd = litellm::verdaechtige_pth();
        if !fremd.is_empty() {
            karte(ui, |ui| meldung(ui, Ton::Fehler, format!("Achtung, unbekannte .pth-Dateien im venv: {}", fremd.join(", "))));
        }
        karte(ui, |ui| {
            titel(ui, "Zugang für OpenCode und andere Programme");
            zeile(ui, "Adresse", |ui| ui.label(fest(format!("http://127.0.0.1:{}", einst.litellm_port))));
            zeile(ui, "Schlüssel", |ui| {
                if litellm::umgebung().contains_key(litellm::MASTER_KEY) {
                    ui.label("LITELLM_MASTER_KEY, zu finden im Reiter „Schlüssel“")
                } else {
                    meldung(ui, Ton::Fehler, "fehlt, ohne ihn startet LiteLLM nicht")
                }
            });
            zeile(ui, "Modelle", |ui| {
                let konf = std::fs::read_to_string(litellm::config_pfad()).unwrap_or_default();
                let konf: Value = serde_json::from_str(&konf).unwrap_or_default();
                let modelle = felder::liste(&konf, "model_list");
                let zahl = |art: &str| modelle.iter().filter(|m| m["model_info"]["mode"] == art).count();
                let (chat, embedding, bild) = (zahl("chat"), zahl("embedding"), zahl("image_generation"));
                ui.label(format!("{} insgesamt: {chat} Chat, {embedding} Embedding, {bild} Bild", modelle.len()));
            });
            ui.add_space(4.0);
            let mut mit = einst.litellm;
            if schalter(ui, &mut mit, "LiteLLM mit Llama Control starten").changed() {
                *einst = konfig::einstellungen_aendern(|e| e.litellm = mit);
            }
        });
        self.litellm_version(ui);
    }

    fn litellm_version(&mut self, ui: &mut egui::Ui) {
        let update = self.litellm.update();
        let (installiert, versionen, fehler) = {
            let s = self.litellm.stand();
            (s.installiert.clone(), s.versionen.clone(), s.fehler.clone())
        };
        let empfohlen = litellm::empfohlen(&versionen).map(|v| v.nummer.clone());
        karte(ui, |ui| {
            ui.horizontal(|ui| {
                titel(ui, "Version");
                rechts(ui, |ui| {
                    if symbolknopf(ui, true, symbol::NEU_LADEN, "Versionen neu abrufen").clicked() {
                        let h = self.litellm.clone();
                        std::thread::spawn(move || h.versionen_holen());
                    }
                });
            });
            zeile(ui, "Installiert", |ui| {
                ui.label(fett(installiert.as_deref().unwrap_or("nicht gefunden")));
                if let Some(n) = &update {
                    meldung(ui, Ton::Akzent, format!("{n} ist verfügbar"));
                } else if empfohlen.is_some() && empfohlen == installiert {
                    hinweis(ui, "das ist die empfohlene Version");
                }
            });
            if let Some(e) = fehler {
                meldung(ui, Ton::Fehler, format!("PyPI nicht erreichbar: {e}"));
            }
            let Some(neueste) = versionen.first() else { return };
            let wahl = &mut self.litellm.wahl;
            if wahl.is_empty() {
                *wahl = empfohlen.as_ref().unwrap_or(&neueste.nummer).clone();
            }
            let gewaehlt = zeile(ui, "Version wählen", |ui| {
                let eintrag = |v: &Version| {
                    let mut text = format!("{}   {} ({} Tage)", v.nummer, v.datum, v.alter_tage);
                    for (wo, zusatz) in [(&empfohlen, "  empfohlen"), (&installiert, "  installiert")] {
                        if wo.as_ref() == Some(&v.nummer) {
                            text += zusatz;
                        }
                    }
                    (v.nummer.clone(), text)
                };
                let anzeige = wahl.clone();
                klappliste(ui, "litellm_version", 220.0, wahl, &anzeige, versionen.iter().map(eintrag));
                let neu = installiert.as_ref() != Some(wahl);
                let an = self.litellm.vorgang.frei() && neu;
                let geklickt = if update.is_some() && neu {
                    hauptknopf(ui, an, symbol::HERUNTERLADEN, "Installieren").clicked()
                } else {
                    knopf(ui, an, None, "Installieren").clicked()
                };
                geklickt.then(|| wahl.clone())
            });
            if let Some(version) = gewaehlt {
                let z = self.z.clone();
                let text = format!("LiteLLM {version} wird installiert …");
                self.litellm.aendern(&text, move |_| litellm::installieren(&version, &z));
            }
            let alter = versionen.iter().find(|v| v.nummer == self.litellm.wahl).map_or(0, |v| v.alter_tage);
            if alter < MINDESTALTER_TAGE {
                let text = format!("Diese Version ist erst {alter} Tage alt. Empfohlen sind Versionen ab {MINDESTALTER_TAGE} Tagen.");
                meldung(ui, Ton::Warnung, text);
            }
            hinweis(
                ui,
                "Im März 2026 gab es verseuchte Versionen, die nach Stunden entdeckt wurden. Nach jedem Update prüft Llama Control deshalb \
                 auf fremde .pth-Dateien und lässt LiteLLM aus, wenn es welche findet.",
            );
        });
    }
}
