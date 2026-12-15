//! Ansichten von LiteLLM und ComfyUI. Hier: der gemeinsame Rahmen mit Unterreitern, Speichern und Protokoll.
//! `litellm` und `comfy` zeigen Zustand, Version und Installation; jeder weitere Reiter hat seine eigene Datei.
//! Formulare bearbeiten einen Entwurf (`entwuerfe`), bis jemand „Speichern“ klickt.

mod anbieter;
mod bildmodelle;
mod comfy;
mod entwuerfe;
mod litellm;
mod modelle;
mod schluessel;
mod startoptionen;
mod verbrauch;

use self::comfy::ComfyUi;
use self::entwuerfe::Entwuerfe;
use self::litellm::LiteLlm;
use super::elemente::*;
use super::ordner::OrdnerWahl;
use crate::kern::Geteilt;
use crate::konfig::Einstellungen;
use crate::{comfy as comfyui, litellm as proxy, prozess, system};
use eframe::egui;
use std::path::{Path, PathBuf};
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Dienst {
    LiteLLM,
    ComfyUI,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Reiter {
    Uebersicht,
    Modelle,
    Verbrauch,
    Anbieter,
    Schluessel,
    Bildmodelle,
    Startoptionen,
    Protokoll,
    Konfiguration,
}

impl Dienst {
    pub fn name(self) -> &'static str {
        match self {
            Dienst::LiteLLM => "LiteLLM",
            Dienst::ComfyUI => "ComfyUI",
        }
    }

    fn reiter(self) -> &'static [Reiter] {
        use Reiter::*;
        match self {
            Dienst::LiteLLM => &[Uebersicht, Modelle, Verbrauch, Anbieter, Schluessel, Protokoll, Konfiguration],
            Dienst::ComfyUI => &[Uebersicht, Bildmodelle, Startoptionen, Protokoll],
        }
    }
}

impl Reiter {
    fn name(self) -> &'static str {
        match self {
            Reiter::Uebersicht => "Übersicht",
            Reiter::Modelle => "Modelle",
            Reiter::Verbrauch => "Verbrauch",
            Reiter::Anbieter => "Anbieter",
            Reiter::Schluessel => "Schlüssel",
            Reiter::Bildmodelle => "Bildmodelle",
            Reiter::Startoptionen => "Startoptionen",
            Reiter::Protokoll => "Protokoll",
            Reiter::Konfiguration => "config.yaml",
        }
    }
}

pub struct Dienste {
    z: Geteilt,
    ordner: OrdnerWahl,
    reiter: Reiter,
    pub litellm: LiteLlm,
    pub comfy: ComfyUi,
    entwuerfe: Entwuerfe,
    /// Zeitraum im Reiter „Verbrauch“
    verbrauch_tage: i64,
    /// Protokoll: Lesezeit, Datei und Text
    log: Option<(Instant, PathBuf, String)>,
}

impl Dienste {
    pub fn neu(z: Geteilt, ordner: OrdnerWahl) -> Dienste {
        Dienste {
            litellm: LiteLlm::neu(&z),
            comfy: ComfyUi::neu(&z),
            z,
            ordner,
            reiter: Reiter::Uebersicht,
            entwuerfe: Entwuerfe::default(),
            verbrauch_tage: 30,
            log: None,
        }
    }

    /// Jemand hat einen Reiter angeklickt: zeigen, was jetzt auf der Platte steht. Ungespeichertes bleibt.
    pub fn auffrischen(&mut self) {
        self.entwuerfe.auffrischen();
        self.comfy.dateien_vergessen();
    }

    #[cfg(debug_assertions)]
    pub fn reiter_waehlen(&mut self, dienst: Dienst, nr: usize) {
        self.reiter = dienst.reiter()[nr];
    }

    pub fn zeigen(&mut self, ui: &mut egui::Ui, dienst: Dienst, einst: &mut Einstellungen) {
        // ein laufendes ComfyUI woanders ist auch recht
        let da = match dienst {
            Dienst::LiteLLM => proxy::eingerichtet(),
            Dienst::ComfyUI => comfyui::eingerichtet() || self.comfy.laeuft(),
        };
        if !da {
            return self.installation(ui, dienst);
        }
        if !dienst.reiter().contains(&self.reiter) {
            self.reiter = Reiter::Uebersicht;
        }
        match dienst {
            Dienst::LiteLLM => self.litellm_kopf(ui, einst),
            Dienst::ComfyUI => self.comfy_kopf(ui),
        }
        self.reiterzeile(ui, dienst);
        // der Kopf bleibt stehen, nur der Inhalt scrollt
        egui::ScrollArea::vertical().id_salt(("dienst", self.reiter.name())).auto_shrink([false, false]).show(ui, |ui| {
            match (self.reiter, dienst) {
                (Reiter::Uebersicht, Dienst::LiteLLM) => self.litellm_uebersicht(ui, einst),
                (Reiter::Uebersicht, Dienst::ComfyUI) => self.comfy_uebersicht(ui),
                (Reiter::Protokoll, Dienst::LiteLLM) => self.protokoll(ui, &proxy::log_pfad()),
                (Reiter::Protokoll, Dienst::ComfyUI) => self.protokoll(ui, &comfyui::log_pfad()),
                (Reiter::Modelle, _) => self.modelle(ui),
                (Reiter::Verbrauch, _) => self.verbrauch(ui),
                (Reiter::Anbieter, _) => self.anbieter(ui),
                (Reiter::Schluessel, _) => self.schluessel(ui),
                (Reiter::Bildmodelle, _) => self.bildmodelle(ui),
                (Reiter::Startoptionen, _) => self.startoptionen(ui),
                (Reiter::Konfiguration, _) => {
                    hinweis(ui, "Von Llama Control erzeugt, nur zum Lesen. Ändern geht über „Modelle“, „Anbieter“ und „Schlüssel“.");
                    nur_lesen(ui, &std::fs::read_to_string(proxy::config_pfad()).unwrap_or_default(), false);
                }
            }
            ui.add_space(12.0);
        });
    }

    /// Fehlt der Dienst noch, erscheint statt der Reiter die Installation
    fn installation(&mut self, ui: &mut egui::Ui, dienst: Dienst) {
        ui.horizontal(|ui| {
            ui.heading(dienst.name());
            hinweis(ui, "nicht installiert");
        });
        ui.add_space(8.0);
        karte(ui, |ui| match dienst {
            Dienst::LiteLLM => {
                hinweis(ui, "Eine gemeinsame Adresse für lokale und Cloud-Modelle, etwa für OpenCode.");
                self.litellm_einrichten(ui, true);
            }
            Dienst::ComfyUI => {
                hinweis(ui, "Erzeugt Bilder, auf Anfrage auch für andere Programme.");
                self.comfy_einrichten(ui, true);
            }
        });
    }

    /// Unterreiter; rechts daneben „Speichern“, solange es Ungespeichertes gibt
    fn reiterzeile(&mut self, ui: &mut egui::Ui, dienst: Dienst) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 24.0;
            for r in dienst.reiter() {
                if unterreiter(ui, self.reiter == *r, r.name()).clicked() {
                    self.reiter = *r;
                    self.auffrischen();
                }
            }
            if !self.entwuerfe.geaendert() {
                return;
            }
            ui.spacing_mut().item_spacing.x = 8.0;
            rechts(ui, |ui| {
                let speichern = hauptknopf(ui, self.litellm.vorgang.frei(), symbol::SPEICHERN, "Speichern");
                if speichern.on_hover_text("LiteLLM startet neu, wenn sich dort etwas ändert").clicked() {
                    self.speichern();
                }
                if knopf(ui, true, None, "Verwerfen").clicked() {
                    self.entwuerfe = Entwuerfe::default();
                }
                hinweis(ui, "nicht gespeichert");
                punkt(ui, Ton::Warnung);
            });
        });
        ui.add_space(8.0);
    }

    fn speichern(&mut self) {
        let neue_schluessel = self.entwuerfe.schluessel.geaendert();
        let fuer_comfy = self.entwuerfe.comfy.geaendert() && self.comfy.laeuft();
        if let Err(e) = self.entwuerfe.schreiben() {
            return self.litellm.vorgang.melden(Err(format!("Nicht gespeichert: {e}")));
        }
        let z = self.z.clone();
        self.litellm.vorgang.starten("Wird gespeichert …", move |_| {
            // Schluessel liest LiteLLM nur beim Start; alles andere steht in seiner Konfiguration
            if neue_schluessel && proxy::pid().is_some() {
                proxy::neu_starten(&z);
            } else {
                proxy::aktualisieren(&z);
            }
            Ok(if fuer_comfy { "Gespeichert. Startoptionen gelten ab dem nächsten Start von ComfyUI." } else { "Gespeichert." }.into())
        });
    }

    fn protokoll(&mut self, ui: &mut egui::Ui, pfad: &Path) {
        ui.horizontal(|ui| {
            pfadtext(ui, pfad, 170.0);
            rechts(ui, |ui| {
                if knopf(ui, true, None, "Im Editor öffnen").clicked() {
                    system::im_editor(pfad);
                }
            });
        });
        // alle zwei Sekunden neu lesen
        let frisch = self.log.take().filter(|(seit, p, _)| p == pfad && seit.elapsed().as_secs() < 2);
        let lesen = || (Instant::now(), pfad.to_path_buf(), prozess::letzte_zeilen(pfad, 400, |_| true).join("\n"));
        let log = self.log.insert(frisch.unwrap_or_else(lesen));
        nur_lesen(ui, &log.2, true);
    }
}

/// Langer Text zum Lesen
fn nur_lesen(ui: &mut egui::Ui, mut text: &str, ans_ende: bool) {
    let hoehe = (ui.ctx().content_rect().height() - 290.0).max(200.0);
    egui::ScrollArea::vertical().id_salt("nur_lesen").max_height(hoehe).stick_to_bottom(ans_ende).show(ui, |ui| {
        ui.add(egui::TextEdit::multiline(&mut text).code_editor().interactive(false).desired_width(f32::INFINITY));
    });
}
