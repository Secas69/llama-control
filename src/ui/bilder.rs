//! Nur in Debug-Builds: `LlamaControl.exe --bilder <Ordner> [BxH]` rendert alle Ansichten ausserhalb des
//! Bildschirms und speichert sie als Rohdaten (`name_BxH.rgba`). So laesst sich die Gestaltung pruefen, ohne dass
//! ein Fenster aufgeht. Startet weder Dienste noch Modelle; der gezeigte Betriebszustand ist ein Beispiel.

use super::dienste::Dienst;
use super::{Ansicht, App};
use crate::kern::{Art, Geteilt, Zustand};
use eframe::egui;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub struct Bilderlauf {
    ordner: PathBuf,
    beginn: Instant,
    schritt: usize,
    bilder: u8,
    gespeichert: Arc<AtomicBool>,
}

/// Name, Ansicht, Nummer des Unterreiters, Modell laeuft, dunkel
const SCHRITTE: &[(&str, Ansicht, usize, bool, bool)] = &[
    ("1_modelle", Ansicht::Modelle, 0, false, true),
    ("2_modelle_laeuft", Ansicht::Modelle, 0, true, true),
    ("3_modelle_hell", Ansicht::Modelle, 0, true, false),
    ("4_llamacpp", Ansicht::LlamaCpp, 0, false, true),
    ("5_litellm_uebersicht", Ansicht::Dienst(Dienst::LiteLLM), 0, false, true),
    ("6_litellm_modelle", Ansicht::Dienst(Dienst::LiteLLM), 1, false, true),
    ("14_litellm_verbrauch", Ansicht::Dienst(Dienst::LiteLLM), 2, false, true),
    ("15_litellm_verbrauch_hell", Ansicht::Dienst(Dienst::LiteLLM), 2, false, false),
    ("7_litellm_anbieter", Ansicht::Dienst(Dienst::LiteLLM), 3, false, true),
    ("8_litellm_schluessel", Ansicht::Dienst(Dienst::LiteLLM), 4, false, true),
    ("9_comfy_uebersicht", Ansicht::Dienst(Dienst::ComfyUI), 0, false, true),
    ("10_comfy_bildmodelle", Ansicht::Dienst(Dienst::ComfyUI), 1, false, true),
    ("19_comfy_startoptionen", Ansicht::Dienst(Dienst::ComfyUI), 2, false, true),
    ("12_anderes_modell", Ansicht::Modelle, 2, true, true),
    ("16_startfrage", Ansicht::Modelle, 3, false, true),
    ("17_klick_info_profil", Ansicht::Modelle, 0, false, true),
    ("18_klick_klappkarte", Ansicht::Modelle, 0, false, true),
    ("13_protokoll", Ansicht::Dienst(Dienst::LiteLLM), 5, false, true),
    ("11_litellm_modelle_hell", Ansicht::Dienst(Dienst::LiteLLM), 1, false, false),
];

/// Beispielzustand statt des echten Kerns; mit Umgebungsvariable BILDER_SPIEL belegt ein Spiel 6 GB
pub fn beispiel(laeuft: bool) -> Zustand {
    let mut z = Zustand {
        laeuft,
        bereit: laeuft,
        port: 8080,
        api_port: 8099,
        ram_gesamt: 32_700.0,
        ram_frei: if laeuft { 17_000.0 } else { 21_000.0 },
        modell_ram: if laeuft { 2_100.0 } else { 0.0 },
        gpu_gesamt: 24_576.0,
        gpu_belegt: if laeuft { 23_900.0 } else { 1_500.0 },
        gpu_frei: if laeuft { 676.0 } else { 23_076.0 },
        modell_gpu: if laeuft { 22_400.0 } else { 0.0 },
        tok_ausgabe: if laeuft { 108.3 } else { 0.0 },
        entladen_in: laeuft.then_some(430),
        tok_prompt: if laeuft { 1_940.0 } else { 0.0 },
        ..Zustand::default()
    };
    if std::env::var_os("BILDER_SPIEL").is_some() {
        z.gpu_belegt += 4_500.0;
        z.gpu_frei -= 4_500.0;
        z.ram_frei = 7_800.0;
    }
    if laeuft {
        z.modell_id = Some("qwen4".into());
        z.modell_name = Some("Qwen4 35B-A3B (IQ4_XS)".into());
    }
    z.log("LiteLLM gestartet auf Port 4000 (20 Modelle)", Art::Info);
    z
}

impl Bilderlauf {
    pub fn neu(ordner: PathBuf) -> Bilderlauf {
        crate::nutzung::beispiel();
        Bilderlauf { ordner, beginn: Instant::now(), schritt: 0, bilder: 0, gespeichert: Default::default() }
    }
}

/// Echte Mausklicks fuer einzelne Bilder, mit geschlossener Einfuehrung
const KLICKS: &[(&str, f32, f32)] = &[("17_klick_info_profil", 368.0, 176.0), ("18_klick_klappkarte", 600.0, 503.0)];

impl App {
    /// Klick des laufenden Bilds einspeisen: hinzeigen, druecken, loslassen
    pub(super) fn klick_einspeisen(&self, eingabe: &mut egui::RawInput) {
        let Some(b) = &self.bilder else { return };
        let Some(&(_, x, y)) = SCHRITTE.get(b.schritt).and_then(|s| KLICKS.iter().find(|k| k.0 == s.0)) else { return };
        let pos = egui::pos2(x, y);
        let taste =
            |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        match b.bilder {
            2 => eingabe.events.push(egui::Event::PointerMoved(pos)),
            3 => eingabe.events.push(taste(true)),
            4 => eingabe.events.push(taste(false)),
            _ => {}
        }
    }

    /// Am Anfang jedes Bildes: naechste Ansicht einstellen, nach ein paar Bildern aufnehmen
    pub(super) fn bilderlauf(&mut self, ctx: &egui::Context) {
        let Some(b) = self.bilder.as_mut() else { return };
        ctx.request_repaint();
        // mit leerem Datenordner (LLAMA_CONTROL_DATEN) nur die Ansichten eines neuen PCs
        // GGUF-Koepfe, Modelllisten und Versionen brauchen einen Moment
        if b.beginn.elapsed() < Duration::from_secs(12) {
            return;
        }
        if b.gespeichert.swap(false, Ordering::Relaxed) {
            b.schritt += 1;
            b.bilder = 0;
        }
        let Some(&(name, ansicht, reiter, laeuft, dunkel)) = SCHRITTE.get(b.schritt) else {
            std::process::exit(0);
        };
        b.bilder = b.bilder.saturating_add(1);
        if b.bilder == 8 {
            let (ordner, fertig) = (b.ordner.clone(), b.gespeichert.clone());
            ctx.request_screenshot(move |bild| {
                let rohdaten: Vec<u8> = bild.pixels().iter().flat_map(|p| p.to_array()).collect();
                let datei = ordner.join(format!("{name}_{}x{}.rgba", bild.resolution()[0], bild.resolution()[1]));
                std::fs::write(datei, rohdaten).expect("Bild speichern");
                fertig.store(true, Ordering::Relaxed);
            });
        }
        if b.bilder == 1 {
            // BILDER_OHNE_HILFE: wie nach „Verstanden“
            if std::env::var_os("BILDER_OHNE_HILFE").is_some() || name.contains("klick") {
                self.einst.hilfe_gelesen = super::hilfe::EINFUEHRUNGEN.iter().map(|e| e.0.to_string()).collect();
            }
            self.ansicht = ansicht;
            self.dienste.reiter_waehlen(ansicht, reiter);
            if ansicht == Ansicht::Modelle {
                self.gewaehlt = reiter;
                self.protokoll_offen = reiter > 0;
                // ungespeicherte Aenderung, damit „Speichern“ zu sehen ist
                self.profil.kontext = self.profil_gespeichert.kontext + if reiter > 0 { 1024 } else { 0 };
            } else {
                self.protokoll_offen = false;
            }
            self.startfrage = (name == "16_startfrage").then_some((crate::kern::Befehl::Ende, 24_576));
            super::stil(ctx, dunkel);
            let z: &Geteilt = &self.z;
            *z.lock().unwrap() = beispiel(laeuft);
        }
    }
}
