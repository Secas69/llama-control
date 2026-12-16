//! Was immer zu sehen ist: oben die Hauptreiter mit Zustand und Speicheranzeige, unten Meldungen und Protokoll.

use super::dienste::{Dienst, Lage};
use super::elemente::*;
use super::{Ansicht, App, hilfe};
use crate::kern::{self, Art, Zustand};
use crate::{comfy, konfig, litellm, system, weiche};
use eframe::egui::{self, RichText, Vec2};

// Platz in der Kopfzeile: Name, eine Speicheranzeige und die beiden Knoepfe, je mit Abstand
const ABSTAND: f32 = 20.0;
const NAME: f32 = 140.0;
const SPEICHER: f32 = SPEICHER_BREITE + ABSTAND;
const KNOEPFE: f32 = 110.0;

impl App {
    /// Eine Zeile: Name, Hauptreiter mit Zustand, Speicheranzeigen, Hilfe, Hell/Dunkel
    pub(super) fn kopf(&mut self, ui: &mut egui::Ui, z: &Zustand) {
        ui.horizontal(|ui| {
            ui.set_min_height(52.0);
            ui.spacing_mut().item_spacing.x = 4.0;
            let reiter = self.reiter(z).map(|(a, stand)| (a, Hauptreiter::neu(ui, a.name(), self.ansicht == a, &stand)));
            // Was neben Reiter und Knoepfe nicht passt, faellt weg: erst der Name, dann RAM, dann GPU
            let frei = ui.available_width() - reiter.iter().map(|(_, r)| r.breite + 4.0).sum::<f32>() - KNOEPFE;
            if frei > 2.0 * SPEICHER + NAME {
                ui.label(fett(konfig::NAME).size(18.0));
                ui.add_space(16.0);
            }
            for (ansicht, r) in reiter {
                if r.zeigen(ui).clicked() {
                    self.ansicht = ansicht;
                    self.dienste.auffrischen();
                }
            }
            rechts(ui, |ui| {
                ui.spacing_mut().item_spacing.x = ABSTAND;
                let (zeichen, name) = if self.einst.dunkel { (symbol::SONNE, "Helles Design") } else { (symbol::MOND, "Dunkles Design") };
                if symbolknopf(ui, true, zeichen, name).clicked() {
                    self.dunkel_umschalten(ui.ctx());
                }
                let f = farben(ui);
                let (name, farbe) =
                    if self.einst.hilfe { ("Hilfe ausblenden", f.akzent) } else { ("Hilfe und Einführungen zeigen", f.text_leise) };
                if symbolknopf_farbig(ui, true, symbol::HILFE, name, farbe).clicked() {
                    self.einstellen(|e| {
                        e.hilfe = !e.hilfe;
                        // wieder eingeschaltet: auch die Einfuehrungen noch einmal
                        e.hilfe_gelesen.clear();
                    });
                }
                let s = &z.speicher;
                if frei > 2.0 * SPEICHER {
                    speicher_anzeige(ui, "RAM", z.modell_ram, s.ram_gesamt - s.ram_frei, s.ram_gesamt);
                }
                if frei > SPEICHER {
                    speicher_anzeige(ui, "GPU", z.modell_gpu, s.gpu_belegt, s.gpu_gesamt);
                }
            });
        });
    }

    /// Die Hauptreiter mit dem Zustand, der unter ihrem Namen steht
    fn reiter(&self, z: &Zustand) -> [(Ansicht, ReiterStand); 4] {
        let stand = |ton, text: &str, update| ReiterStand { ton: Some(ton), text: text.into(), update };
        let modell = match (z.laeuft, z.bereit) {
            (true, true) if z.schlaeft => stand(Ton::Aus, "schläft, GPU frei", None),
            (true, true) => stand(Ton::Gut, z.modell_name.as_deref().unwrap_or("Modell"), None),
            (true, false) => stand(Ton::Warnung, &format!("lädt {} %", z.fortschritt), None),
            _ => stand(Ton::Aus, "keins geladen", None),
        };
        let dienst = |laeuft: bool, installiert: bool, update| match (laeuft, installiert) {
            (true, _) => stand(Ton::Gut, "läuft", update),
            (false, true) => stand(Ton::Aus, "gestoppt", update),
            (false, false) => ReiterStand { ton: None, text: "nicht installiert".into(), update: None },
        };
        let llamacpp = ReiterStand { ton: None, text: format!("llama.cpp {}", self.llamacpp.version()), update: self.llamacpp.update() };
        let litellm = dienst(litellm::pid().is_some(), litellm::eingerichtet(), self.dienste.litellm.update());
        let update = self.dienste.comfy.update();
        let comfy = match self.dienste.comfy.lage() {
            Lage::Startet => stand(Ton::Warnung, "startet …", None),
            Lage::Bereit => match weiche::comfy_modell(&z.speicher) {
                Some((name, _)) => stand(Ton::Gut, &name, update),
                None => stand(Ton::Gut, "läuft, kein Modell", update),
            },
            Lage::Aus => dienst(false, comfy::eingerichtet(), update),
        };
        [
            (Ansicht::Modelle, modell),
            (Ansicht::Dienst(Dienst::LiteLLM), litellm),
            (Ansicht::Dienst(Dienst::ComfyUI), comfy),
            (Ansicht::Einstellungen, llamacpp),
        ]
    }

    /// Einfuehrung des Reiters, solange Hilfe an und noch nicht „Verstanden“
    pub(super) fn einfuehrung(&mut self, ui: &mut egui::Ui) {
        let reiter = self.ansicht.name();
        let gelesen = self.einst.hilfe_gelesen.iter().any(|r| r == reiter);
        if self.einst.hilfe && !gelesen && hilfe::einfuehrung(ui, reiter) {
            self.einstellen(|e| e.hilfe_gelesen.push(reiter.to_string()));
        }
    }

    /// Schmale Statusleiste: letzte Meldung, auf Klick das ganze Protokoll
    pub(super) fn fuss(&mut self, ui: &mut egui::Ui, z: &Zustand) {
        let f = farben(ui);
        let farbe_von = |art: Art| match art {
            Art::Ok => f.gut,
            Art::Warn => f.warnung,
            Art::Fehler => f.fehler,
            Art::Info => f.text_leise,
        };
        if self.protokoll_offen {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                titel(ui, "Protokoll");
                rechts(ui, |ui| {
                    if knopf(ui, true, None, "Startprotokoll öffnen").clicked() {
                        system::im_editor(&kern::log_pfad());
                    }
                    if knopf(ui, !z.befehl.is_empty(), None, "Letzten Befehl kopieren").clicked() {
                        ui.ctx().copy_text(z.befehl.clone());
                    }
                });
            });
            egui::ScrollArea::vertical().id_salt("log").max_height(180.0).auto_shrink([false, true]).stick_to_bottom(true).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for (text, art) in &z.protokoll {
                    ui.label(fest(text).color(farbe_von(*art)));
                }
            });
        }
        for m in konfig::unlesbare() {
            meldung(ui, Ton::Fehler, m);
        }
        ui.horizontal(|ui| {
            let pfeil = if self.protokoll_offen { symbol::RUNTER } else { symbol::HOCH };
            if symbolknopf(ui, true, pfeil, "Protokoll").clicked() {
                self.protokoll_offen = !self.protokoll_offen;
            }
            let frische_meldung = self.meldung.as_ref().filter(|(_, seit)| seit.elapsed().as_secs() < 6);
            // bei offenem Protokoll steht seine letzte Zeile schon darueber
            let letzte_zeile = z.protokoll.back().filter(|_| !self.protokoll_offen);
            let (text, farbe) = match (frische_meldung, letzte_zeile) {
                (Some((text, _)), _) => (text.as_str(), f.akzent),
                (None, Some((text, art))) => (text.as_str(), farbe_von(*art)),
                _ => ("", f.text_leise),
            };
            let breite = (ui.available_width() - 230.0).max(100.0);
            ui.allocate_ui(Vec2::new(breite, 32.0), |ui| {
                ui.add(egui::Label::new(RichText::new(text).small().color(farbe)).truncate());
            });
            rechts(ui, |ui| {
                if let Some(m) = &z.api_meldung {
                    return meldung(ui, Ton::Warnung, m);
                }
                hinweis(ui, format!("Weiche {} · API {}", self.einst.weiche_port, z.api_port))
                    .on_hover_text("Ports auf diesem PC: Weiche für OpenAI-kompatible Programme, API zum Steuern von Llama Control")
            });
        });
    }
}
