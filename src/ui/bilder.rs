//! Nur in Debug-Builds: `LlamaControl.exe --bilder <Ordner> [BxH]` rendert alle Ansichten ausserhalb des
//! Bildschirms und speichert sie als Rohdaten (`name_BxH.rgba`). So laesst sich die Gestaltung pruefen, ohne dass
//! ein Fenster aufgeht. Startet weder Dienste noch Modelle; der gezeigte Betriebszustand ist ein Beispiel.
//!
//! Umgebungsvariablen: BILDER_OHNE_HILFE zeigt alles wie nach „Verstanden“, BILDER_FREMD belegt 4,5 GB Grafikspeicher.

use super::dialoge::Dialog;
use super::dienste::Dienst;
use super::{Ansicht, App, hilfe, stil};
use crate::kern::{Art, Geteilt, Steuerung, Zustand};
use crate::speicher::Speicher;
use crate::{hilfsmodelle, konfig, litellm, nutzung};
use eframe::egui;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Ein Bild: Dateiname und was darauf zu sehen ist
struct Motiv {
    name: &'static str,
    ansicht: Ansicht,
    /// Unterreiter; in der Modellansicht die Nummer des Modells
    nr: usize,
    /// ein Modell laeuft
    laeuft: bool,
    dunkel: bool,
    /// statt des Modells das erste Hilfsmodell
    hilfsmodell: bool,
    /// Mausklick an dieser Stelle
    klick: Option<(f32, f32)>,
    dialog: Option<fn() -> Dialog>,
}

const MOTIV: Motiv =
    Motiv { name: "", ansicht: Ansicht::Modelle, nr: 0, laeuft: false, dunkel: true, hilfsmodell: false, klick: None, dialog: None };
const LITELLM: Motiv = Motiv { ansicht: Ansicht::Dienst(Dienst::LiteLLM), ..MOTIV };
const COMFY: Motiv = Motiv { ansicht: Ansicht::Dienst(Dienst::ComfyUI), ..MOTIV };

const MOTIVE: &[Motiv] = &[
    Motiv { name: "1_modelle", ..MOTIV },
    Motiv { name: "2_modelle_laeuft", laeuft: true, ..MOTIV },
    Motiv { name: "3_modelle_hell", laeuft: true, dunkel: false, ..MOTIV },
    Motiv { name: "4_einstellungen", ansicht: Ansicht::Einstellungen, ..MOTIV },
    Motiv { name: "5_litellm_uebersicht", ..LITELLM },
    Motiv { name: "6_litellm_modelle", nr: 1, ..LITELLM },
    Motiv { name: "14_litellm_verbrauch", nr: 3, ..LITELLM },
    Motiv { name: "15_litellm_verbrauch_hell", nr: 3, dunkel: false, ..LITELLM },
    Motiv { name: "7_litellm_anbieter", nr: 2, ..LITELLM },
    Motiv { name: "9_comfy_uebersicht", ..COMFY },
    Motiv { name: "10_comfy_bildmodelle", nr: 1, ..COMFY },
    Motiv { name: "19_comfy_startoptionen", nr: 2, ..COMFY },
    Motiv { name: "12_anderes_modell", nr: 2, laeuft: true, ..MOTIV },
    Motiv { name: "16_startfrage", nr: 3, dialog: Some(|| Dialog::PasstNicht { kontext: 24_576 }), ..MOTIV },
    Motiv { name: "20_neues_profil", dialog: Some(|| Dialog::NeuesProfil("Lange Texte".into())), ..MOTIV },
    Motiv { name: "21_profil_loeschen", dunkel: false, dialog: Some(|| Dialog::ProfilLoeschen), ..MOTIV },
    Motiv { name: "17_klick_info_profil", klick: Some((368.0, 176.0)), ..MOTIV },
    Motiv { name: "18_klick_klappkarte", klick: Some((413.0, 487.0)), ..MOTIV },
    Motiv { name: "22_hilfsmodell", hilfsmodell: true, ..MOTIV },
    Motiv { name: "13_protokoll", nr: 4, ..LITELLM },
    Motiv { name: "11_litellm_modelle_hell", nr: 1, dunkel: false, ..LITELLM },
];

pub struct Bilderlauf {
    ordner: PathBuf,
    beginn: Instant,
    motiv: usize,
    /// so viele Bilder ist das Motiv schon zu sehen
    bilder: u8,
    gespeichert: Arc<AtomicBool>,
}

pub fn rendern(ordner: &str, groesse: &str) -> eframe::Result {
    let (b, h) = groesse.split_once('x').and_then(|(b, h)| Some((b.parse().ok()?, h.parse().ok()?))).unwrap_or((1200.0, 780.0));
    let ansicht = egui::ViewportBuilder::default()
        .with_title("Llama Control Bilder")
        .with_position([-32000.0, -32000.0])
        .with_inner_size([b, h])
        .with_taskbar(false)
        .with_active(false);
    nutzung::beispiel();
    // Modelllisten der Anbieter holen, ohne etwas zu schreiben oder zu starten
    std::thread::spawn(|| litellm::konfiguration(konfig::einstellungen_laden().weiche_port));
    let (beginn, gespeichert) = (Instant::now(), Default::default());
    let lauf = Bilderlauf { ordner: ordner.into(), beginn, motiv: 0, bilder: 0, gespeichert };
    let erzeugen = move |cc: &eframe::CreationContext| {
        let (_, wuensche) = std::sync::mpsc::channel();
        let z = Geteilt::default();
        z.aendern(|z| *z = beispiel(false));
        let mut app = App::neu(&cc.egui_ctx, z, Steuerung::ohne_kern(), wuensche, false);
        app.bilder = Some(lauf);
        app
    };
    let optionen = eframe::NativeOptions { viewport: ansicht, ..Default::default() };
    eframe::run_native("llama_control_bilder", optionen, Box::new(|cc| Ok(Box::new(erzeugen(cc)))))
}

/// Beispielzustand statt des echten Kerns
fn beispiel(laeuft: bool) -> Zustand {
    let (gpu_belegt, gpu_frei, ram_frei) = if laeuft { (23_900.0, 676.0, 17_000.0) } else { (1_500.0, 23_076.0, 21_000.0) };
    let mut z = Zustand {
        laeuft,
        bereit: laeuft,
        port: 8080,
        api_port: 8099,
        speicher: Speicher { gpu_gesamt: 24_576.0, gpu_belegt, gpu_frei, ram_gesamt: 32_700.0, ram_frei },
        ..Zustand::default()
    };
    if std::env::var_os("BILDER_FREMD").is_some() {
        z.speicher.gpu_belegt += 4_500.0;
        z.speicher.gpu_frei -= 4_500.0;
        z.speicher.ram_frei = 7_800.0;
    }
    if laeuft {
        z.modell_id = Some("qwen4".into());
        z.modell_name = Some("Qwen4 35B-A3B (IQ4_XS)".into());
        (z.modell_gpu, z.modell_ram) = (22_400.0, 2_100.0);
        z.schlaeft = std::env::var_os("BILDER_SCHLAF").is_some();
        (z.tok_prompt, z.tok_ausgabe) = (1_940.0, 108.3);
        z.entladen_in = Some(430);
    }
    z.log("LiteLLM gestartet auf Port 4000 (20 Modelle)", Art::Info);
    z
}

impl App {
    /// Klick des laufenden Motivs einspeisen: hinzeigen, druecken, loslassen
    pub(super) fn klick_einspeisen(&self, eingabe: &mut egui::RawInput) {
        let Some(b) = &self.bilder else { return };
        let Some((x, y)) = MOTIVE.get(b.motiv).and_then(|m| m.klick) else { return };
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

    /// Am Anfang jedes Bildes: naechstes Motiv einstellen, nach ein paar Bildern aufnehmen
    pub(super) fn bilderlauf(&mut self, ctx: &egui::Context) {
        let Some(b) = self.bilder.as_mut() else { return };
        ctx.request_repaint();
        // GGUF-Koepfe, Modelllisten und Versionen brauchen einen Moment
        if b.beginn.elapsed() < Duration::from_secs(12) {
            return;
        }
        if b.gespeichert.swap(false, Ordering::Relaxed) {
            b.motiv += 1;
            b.bilder = 0;
        }
        let Some(motiv) = MOTIVE.get(b.motiv) else { std::process::exit(0) };
        b.bilder = b.bilder.saturating_add(1);
        if b.bilder == 8 {
            let (ordner, fertig) = (b.ordner.clone(), b.gespeichert.clone());
            ctx.request_screenshot(move |bild| {
                let rohdaten: Vec<u8> = bild.pixels().iter().flat_map(|p| p.to_array()).collect();
                let [breite, hoehe] = bild.resolution();
                std::fs::write(ordner.join(format!("{}_{breite}x{hoehe}.rgba", motiv.name)), rohdaten).expect("Bild speichern");
                fertig.store(true, Ordering::Relaxed);
            });
        }
        if b.bilder == 1 {
            self.motiv_einstellen(ctx, motiv);
        }
    }

    fn motiv_einstellen(&mut self, ctx: &egui::Context, m: &Motiv) {
        if std::env::var_os("BILDER_OHNE_HILFE").is_some() || m.klick.is_some() {
            self.einst.hilfe_gelesen = hilfe::EINFUEHRUNGEN.iter().map(|e| e.0.to_string()).collect();
        }
        stil::anwenden(ctx, m.dunkel);
        self.z.aendern(|z| *z = beispiel(m.laeuft));
        self.ansicht = m.ansicht;
        let erstes = || hilfsmodelle::alle().first().map(|h| h.id.clone());
        self.hilfsmodell = m.hilfsmodell.then(erstes).flatten();
        self.dialog = m.dialog.map(|d| d());
        self.protokoll_offen = false;
        match m.ansicht {
            Ansicht::Dienst(d) => self.dienste.reiter_waehlen(d, m.nr),
            Ansicht::Modelle => {
                self.gewaehlt = m.nr;
                self.protokoll_offen = m.nr > 0;
                // ungespeicherte Aenderung, damit „Speichern“ zu sehen ist
                self.profil.kontext = self.profil_gespeichert.kontext + if m.nr > 0 { 1024 } else { 0 };
            }
            Ansicht::Einstellungen => {}
        }
    }
}
