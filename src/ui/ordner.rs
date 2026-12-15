//! Ordner mit dem Windows-Dialog auswaehlen. Der Dialog laeuft in einem eigenen Thread, das Fenster bleibt bedienbar.

use super::App;
use crate::threads::sperren;
use crate::{comfy, konfig};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

/// Wofuer ein Ordner gesucht wird
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Zweck {
    /// Ordner mit den GGUF-Dateien
    Modelle,
    /// vorhandene oder kuenftige llama.cpp-Installation
    LlamaCpp,
    /// vorhandenes oder kuenftiges LiteLLM
    LiteLLM,
    /// vorhandenes ComfyUI (portable) oder Ordner, in den es installiert wird
    ComfyUI,
    /// Ordner mit allen Bildmodellen
    ComfyModelle,
    /// darin darf der Chat lesen und schreiben
    Arbeitsordner,
}

impl Zweck {
    fn titel(self) -> &'static str {
        match self {
            Zweck::Modelle => "Ordner mit deinen GGUF-Modellen",
            Zweck::LlamaCpp => "Ordner für llama.cpp",
            Zweck::LiteLLM => "Ordner für LiteLLM",
            Zweck::ComfyUI => "Ordner mit ComfyUI portable, oder wohin es installiert werden soll",
            Zweck::Arbeitsordner => "Arbeitsordner für den Chat: Darin darf das Modell lesen und schreiben",
            Zweck::ComfyModelle => "Ordner mit den Bildmodellen (darin checkpoints, loras, vae …)",
        }
    }

    /// Der jetzige Ordner; damit faengt der Dialog an
    fn bisher(self) -> PathBuf {
        match self {
            Zweck::Modelle => konfig::modell_ordner(),
            Zweck::LlamaCpp => konfig::llama_ordner(),
            Zweck::LiteLLM => konfig::litellm_ordner(),
            Zweck::ComfyUI => comfy::einstellungen_laden().comfy_ordner.into(),
            Zweck::Arbeitsordner => konfig::arbeitsordner(&konfig::einstellungen_laden()),
            Zweck::ComfyModelle => comfy::einstellungen_laden().modelle_pfad(),
        }
    }
}

/// Der offene Dialog; sein Thread endet mit der Wahl
type Dialog = (Zweck, JoinHandle<Option<PathBuf>>);

/// Den einen Dialog teilen sich alle Ansichten
#[derive(Clone, Default)]
pub struct OrdnerWahl(Arc<Mutex<Option<Dialog>>>);

impl OrdnerWahl {
    /// Ist gerade kein Dialog offen?
    pub fn frei(&self) -> bool {
        sperren(&self.0).is_none()
    }

    pub fn oeffnen(&self, zweck: Zweck) {
        let mut offen = sperren(&self.0);
        if offen.is_some() {
            return;
        }
        let dialog = std::thread::spawn(move || {
            let dialog = rfd::FileDialog::new().set_title(zweck.titel());
            let bisher = zweck.bisher();
            if bisher.is_dir() { dialog.set_directory(bisher) } else { dialog }.pick_folder()
        });
        *offen = Some((zweck, dialog));
    }

    /// Die Wahl abholen, sobald der Dialog zu ist (None auch bei „Abbrechen“)
    fn abholen(&self) -> Option<(Zweck, PathBuf)> {
        let (zweck, dialog) = sperren(&self.0).take_if(|(_, dialog)| dialog.is_finished())?;
        Some((zweck, dialog.join().ok()??))
    }
}

impl App {
    /// Antwort des Ordnerdialogs umsetzen, sobald sie da ist
    pub(super) fn ordner_uebernehmen(&mut self) {
        let Some((zweck, pfad)) = self.ordner.abholen() else { return };
        let text = pfad.to_string_lossy().into_owned();
        match zweck {
            Zweck::Modelle => {
                self.einst = konfig::ordner_setzen(|e| e.modell_ordner = text);
                self.modelle_suchen();
            }
            Zweck::LlamaCpp => {
                self.einst = konfig::ordner_setzen(|e| e.llama_ordner = text);
                self.llamacpp.ordner_gewaehlt();
            }
            Zweck::LiteLLM => {
                self.einst = konfig::ordner_setzen(|e| e.litellm_ordner = text);
                self.dienste.litellm_ordner_gewaehlt();
            }
            Zweck::ComfyUI => self.dienste.comfy_ordner_gewaehlt(pfad),
            Zweck::Arbeitsordner => self.einstellen(|e| e.arbeitsordner = text),
            Zweck::ComfyModelle => self.dienste.comfy_modelle_gewaehlt(text),
        }
    }
}
