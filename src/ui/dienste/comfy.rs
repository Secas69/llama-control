//! ComfyUI: Kopf mit Start und Stopp, Uebersicht, Version und Installation.

use super::{Dienste, Reiter};
use crate::comfy::{self, Fassung};
use crate::kern::{Art, Geteilt};
use crate::threads::{self, sperren};
use crate::ui::elemente::*;
use crate::ui::ordner::Zweck;
use crate::vorgang::Vorgang;
use crate::{konfig, litellm, pakete, weiche};
use eframe::egui;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Antwort der letzten Pruefung, ob ComfyUI antwortet
#[derive(Default)]
struct Erreichbar {
    zuletzt: Option<Instant>,
    ja: bool,
    prueft: bool,
    /// Prozess, der schon einmal geantwortet hat. Beim Rechnen antwortet ComfyUI manchmal nicht, bereit ist es trotzdem.
    bereit: Option<u32>,
    /// laeuft aus dem eingestellten Ordner, laesst sich also beenden
    stoppbar: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Lage {
    Aus,
    /// der Prozess laeuft, antwortet aber noch nicht
    Startet,
    Bereit,
}

impl Erreichbar {
    fn lage(&self, eigener: Option<u32>) -> Lage {
        match eigener {
            Some(pid) if self.ja || self.bereit == Some(pid) => Lage::Bereit,
            Some(_) => Lage::Startet,
            None if self.ja => Lage::Bereit,
            None => Lage::Aus,
        }
    }
}

/// Was das Fenster ueber ComfyUI weiss. Kopien teilen sich den Stand mit der Hintergrundarbeit.
#[derive(Clone)]
pub struct ComfyUi {
    pub vorgang: Vorgang,
    neueste: Arc<Mutex<Option<Fassung>>>,
    /// im Hintergrund geprueft, damit das Fenster nicht haengt
    erreichbar: Arc<Mutex<Erreichbar>>,
    /// dorthin wuerde ComfyUI installiert
    ziel: PathBuf,
    /// Auswahl fuer den Reiter „Bildmodelle“; None = beim naechsten Mal suchen
    pub(super) dateien: Option<comfy::Modelldateien>,
}

impl ComfyUi {
    /// Sieht beim Start und danach einmal am Tag nach einer neuen Version
    pub fn neu(z: &Geteilt) -> ComfyUi {
        let c = ComfyUi {
            vorgang: Default::default(),
            neueste: Default::default(),
            erreichbar: Default::default(),
            ziel: konfig::daten_ordner(),
            dateien: None,
        };
        let (h, z) = (c.clone(), z.clone());
        let mut gemeldet = None;
        threads::taeglich(move || {
            let ok = h.neueste_holen();
            let update = h.update();
            if let Some(n) = update.as_ref().filter(|_| update != gemeldet) {
                z.log(format!("Neue ComfyUI-Version {n} verfügbar (Reiter ComfyUI)"), Art::Info);
            }
            gemeldet = update;
            ok
        });
        c
    }

    /// false, wenn GitHub nicht antwortet; was schon bekannt ist, bleibt dann stehen
    fn neueste_holen(&self) -> bool {
        let Ok(f) = comfy::neueste_fassung() else { return false };
        *sperren(&self.neueste) = Some(f);
        true
    }

    /// Neuere Version als die installierte
    pub fn update(&self) -> Option<String> {
        let neueste = sperren(&self.neueste).as_ref()?.version.clone();
        pakete::ist_neuer(&neueste, &comfy::version_installiert()?).then_some(neueste)
    }

    /// Laeuft ComfyUI (auch ausserhalb gestartet), und antwortet es schon? Fragt im Hintergrund nach.
    pub fn lage(&self) -> Lage {
        let eigener = comfy::pid();
        let mut e = sperren(&self.erreichbar);
        let lage = e.lage(eigener);
        let pause = if lage == Lage::Startet { 1 } else { 3 };
        if !e.prueft && e.zuletzt.is_none_or(|t| t.elapsed() >= Duration::from_secs(pause)) {
            e.prueft = true;
            let ziel = self.erreichbar.clone();
            std::thread::spawn(move || {
                let ja = comfy::erreichbar(&comfy::einstellungen_laden().comfy_url);
                if ja {
                    weiche::comfy_beobachten();
                }
                let stoppbar = ja && comfy::prozess().is_some();
                let mut e = sperren(&ziel);
                let bereit = if ja { eigener } else { e.bereit };
                *e = Erreichbar { zuletzt: Some(Instant::now()), ja, prueft: false, bereit, stoppbar };
            });
        }
        lage
    }

    /// Laesst es sich von hier beenden?
    fn stoppbar(&self) -> bool {
        comfy::pid().is_some() || sperren(&self.erreichbar).stoppbar
    }

    fn stoppen(&self) {
        let stand = self.erreichbar.clone();
        std::thread::spawn(move || {
            comfy::stoppen();
            *sperren(&stand) = Default::default();
        });
    }

    pub fn laeuft(&self) -> bool {
        self.lage() != Lage::Aus
    }

    pub fn dateien_vergessen(&mut self) {
        self.dateien = None;
    }
}

impl Dienste {
    pub(super) fn comfy_kopf(&mut self, ui: &mut egui::Ui) {
        let url = comfy::einstellungen_laden().comfy_url;
        let lage = self.comfy.lage();
        let geladen = || match weiche::comfy_modell(&self.z.lesen().speicher) {
            Some((name, true)) => format!("rechnet mit {name}"),
            Some((name, false)) => format!("{name} geladen"),
            None => "kein Modell geladen".into(),
        };
        let (ton, stand) = match lage {
            Lage::Startet => (Ton::Warnung, "startet … das kann eine Minute dauern".into()),
            Lage::Bereit => (Ton::Gut, format!("läuft · {}", geladen())),
            Lage::Aus => (Ton::Aus, "gestoppt · startet bei der ersten Bildanfrage von selbst".into()),
        };
        let vorgang = &self.comfy.vorgang;
        kopfzeile(ui, "ComfyUI", ton, &stand, |ui| {
            if lage == Lage::Aus {
                if hauptknopf(ui, vorgang.frei(), symbol::START, "Starten").clicked() {
                    let z = self.z.clone();
                    vorgang.starten("ComfyUI startet (bis etwa 1 Minute) …", move |_| {
                        comfy::sicherstellen(&comfy::einstellungen_laden(), &z).map(|_| "ComfyUI ist bereit.".into())
                    });
                }
                return;
            }
            let hilfe = format!(
                "Öffnet die Oberfläche von ComfyUI unter {url}. Dort erzeugst du Bilder und findest Vorlagen samt Download der Modelle."
            );
            if lage == Lage::Bereit && hauptknopf(ui, true, symbol::CHAT, "Im Browser öffnen").on_hover_text(hilfe).clicked() {
                ui.ctx().open_url(egui::OpenUrl::new_tab(&url));
            }
            let stopp = knopf(ui, self.comfy.stoppbar(), Some(symbol::STOPP), "Stopp");
            if stopp.on_disabled_hover_text("Läuft aus einem anderen Ordner, bitte dort beenden").clicked() {
                self.comfy.stoppen();
            }
            if lage == Lage::Bereit && knopf(ui, vorgang.frei(), None, "Grafikspeicher freigeben").clicked() {
                vorgang.starten("ComfyUI gibt Grafikspeicher frei …", |_| {
                    weiche::comfy_entladen();
                    Ok("Die Modelle in ComfyUI sind entladen.".into())
                });
            }
        });
        vorgang_zeile(ui, vorgang);
        // gespeichert wird ueber LiteLLM, denn es bietet die Bildmodelle an
        vorgang_zeile(ui, &self.litellm.vorgang);
    }

    pub(super) fn comfy_uebersicht(&mut self, ui: &mut egui::Ui) {
        self.comfy_version(ui);
        karte(ui, |ui| {
            let b = comfy::einstellungen_laden();
            titel(ui, "Einrichtung");
            let modelle: Vec<&str> = b.bildmodelle.iter().map(|m| m.name.as_str()).collect();
            zeile(ui, "Bildmodelle", |ui| ui.add(egui::Label::new(modelle.join(", ")).truncate()));
            let frei = self.ordner.frei() && self.comfy.vorgang.frei();
            if ordnerzeile(ui, "Ordner", Path::new(&b.comfy_ordner), frei) {
                self.ordner.oeffnen(Zweck::ComfyUI);
            }
            // aendern nur an einer Stelle: bei den Startoptionen
            let aendern = zeile(ui, "Modellordner", |ui| {
                pfadtext(ui, &b.modelle_pfad(), 170.0);
                knopf(ui, true, Some(symbol::ORDNER), "Startoptionen").on_hover_text("Den Modellordner dort ändern").clicked()
            });
            if aendern {
                self.reiter = Reiter::Startoptionen;
                self.auffrischen();
            }
        });
    }

    fn comfy_version(&mut self, ui: &mut egui::Ui) {
        let installiert = comfy::version_installiert();
        let neueste = sperren(&self.comfy.neueste).clone();
        let update = self.comfy.update();
        karte(ui, |ui| {
            ui.horizontal(|ui| {
                titel(ui, "Version");
                rechts(ui, |ui| {
                    if symbolknopf(ui, true, symbol::NEU_LADEN, "Neu auf GitHub nachsehen").clicked() {
                        let h = self.comfy.clone();
                        std::thread::spawn(move || h.neueste_holen());
                    }
                });
            });
            zeile(ui, "Installiert", |ui| {
                ui.label(fett(installiert.as_deref().unwrap_or("unbekannt")));
                if update.is_none() && installiert.is_some() && neueste.is_some() {
                    hinweis(ui, "aktuell");
                }
            });
            // ComfyUI gibt kleine Nachtraege ohne eigene Veroeffentlichung heraus; dann ist das Installierte neuer
            if let Some(f) = neueste.filter(|_| update.is_some()) {
                zeile(ui, "Neueste", |ui| {
                    ui.label(fett(&f.version));
                    hinweis(ui, format!("vom {}", f.datum));
                    ui.hyperlink_to("Neuerungen", &f.seite);
                });
            }
            let Some(n) = update else { return };
            ui.add_space(4.0);
            let vorgang = &self.comfy.vorgang;
            if hauptknopf(ui, vorgang.frei(), symbol::HERUNTERLADEN, &format!("Auf {n} aktualisieren")).clicked() {
                let z = self.z.clone();
                vorgang.starten("ComfyUI wird aktualisiert …", move |v| comfy::aktualisieren(v, &z));
            }
            hinweis(
                ui,
                "Benutzt den Updater von ComfyUI. Deine Modelle, Bilder und Erweiterungen bleiben. Einzelne Erweiterungen können \
                 nach einem großen Versionssprung Probleme machen; der alte Stand bleibt als Sicherungszweig erhalten.",
            );
        });
    }

    /// Installieren oder einen Ordner angeben; auch im Schritt der Einrichtung
    pub fn comfy_einrichten(&mut self, ui: &mut egui::Ui, haupt: bool) {
        let b = comfy::einstellungen_laden();
        if b.eingerichtet() {
            hinweis(ui, format!("ComfyUI {} in {}", b.version().unwrap_or_default(), b.comfy_ordner));
        } else {
            let frei = self.comfy.vorgang.frei() && self.ordner.frei();
            let angebot = sperren(&self.comfy.neueste).as_ref().map(|f| {
                let groesse = f.paket.as_ref().map_or("nur für NVIDIA-Karten".into(), |p| format!("{} MB", p.groesse / 1_048_576));
                format!("{}, {groesse}", f.version)
            });
            let w = installzeile(ui, frei, haupt, &self.comfy.ziel.join(comfy::ORDNER), &angebot.unwrap_or_default());
            if w.installieren {
                let (z, ziel) = (self.z.clone(), self.comfy.ziel.clone());
                self.entwuerfe.comfy = Default::default();
                self.comfy.dateien_vergessen();
                self.comfy.vorgang.starten("ComfyUI wird vorbereitet …", move |v| {
                    let ergebnis = comfy::installieren(&ziel, v)?;
                    litellm::aktualisieren(&z);
                    Ok(ergebnis)
                });
            }
            if w.anderer_ordner {
                self.ordner.oeffnen(Zweck::ComfyUI);
            }
        }
        vorgang_zeile(ui, &self.comfy.vorgang);
    }

    /// Gewaehlter Ordner: vorhandenes ComfyUI benutzen, sonst (wenn noch keins da ist) als Ziel merken
    pub fn comfy_ordner_gewaehlt(&mut self, pfad: PathBuf) {
        let ergebnis = match comfy::uebernehmen(&pfad) {
            Ok(m) => {
                self.entwuerfe.comfy = Default::default();
                self.comfy.dateien_vergessen();
                litellm::aktualisieren_im_hintergrund(&self.z);
                Ok(m)
            }
            Err(e) if comfy::eingerichtet() => Err(e),
            Err(_) => {
                self.comfy.ziel = pfad;
                Ok("Dort liegt noch kein ComfyUI, „Installieren“ legt es dort an.".into())
            }
        };
        self.comfy.vorgang.melden(ergebnis);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn erst_bereit_wenn_es_geantwortet_hat() {
        let e = |ja, bereit| Erreichbar { ja, bereit, ..Default::default() };
        assert_eq!(e(false, None).lage(None), Lage::Aus);
        assert_eq!(e(false, None).lage(Some(7)), Lage::Startet, "der Prozess allein genuegt nicht");
        assert_eq!(e(true, Some(7)).lage(Some(7)), Lage::Bereit);
        assert_eq!(e(false, Some(7)).lage(Some(7)), Lage::Bereit, "rechnet gerade und antwortet nicht");
        assert_eq!(e(false, Some(7)).lage(Some(8)), Lage::Startet, "neu gestartet");
        assert_eq!(e(true, None).lage(None), Lage::Bereit, "ausserhalb gestartet");
    }
}
