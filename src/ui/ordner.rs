//! Ordner mit dem Windows-Dialog auswaehlen. Der Dialog laeuft in einem eigenen Thread, das Fenster bleibt bedienbar.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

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
}

#[derive(Default)]
pub struct OrdnerWahl(Option<(Zweck, Receiver<Option<PathBuf>>)>);

impl OrdnerWahl {
    /// Ist gerade kein Dialog offen?
    pub fn frei(&self) -> bool {
        self.0.is_none()
    }

    pub fn oeffnen(&mut self, zweck: Zweck) {
        if !self.frei() {
            return;
        }
        let titel = match zweck {
            Zweck::Modelle => "Ordner mit deinen GGUF-Modellen",
            Zweck::LlamaCpp => "Ordner für llama.cpp",
            Zweck::LiteLLM => "Ordner für LiteLLM",
            Zweck::ComfyUI => "Ordner mit ComfyUI portable, oder wohin es installiert werden soll",
            Zweck::ComfyModelle => "Ordner mit den Bildmodellen (darin checkpoints, loras, vae …)",
        };
        let start = match zweck {
            Zweck::Modelle => crate::konfig::modell_ordner(),
            Zweck::LlamaCpp => crate::konfig::llama_ordner(),
            Zweck::LiteLLM => crate::konfig::litellm_ordner(),
            Zweck::ComfyUI => crate::comfy::bilder_laden().comfy_ordner.into(),
            Zweck::ComfyModelle => crate::comfy::bilder_laden().modelle_pfad(),
        };
        let (tx, rx) = channel();
        self.0 = Some((zweck, rx));
        std::thread::spawn(move || {
            let mut dialog = rfd::FileDialog::new().set_title(titel);
            if start.is_dir() {
                dialog = dialog.set_directory(&start);
            }
            let _ = tx.send(dialog.pick_folder());
        });
    }

    /// Ergebnis abholen, sobald der Dialog zu ist (None auch bei „Abbrechen“)
    pub fn abholen(&mut self) -> Option<(Zweck, PathBuf)> {
        let (zweck, rx) = self.0.as_ref()?;
        let zweck = *zweck;
        match rx.try_recv() {
            Err(TryRecvError::Empty) => None,
            r => {
                self.0 = None;
                r.ok().flatten().map(|p| (zweck, p))
            }
        }
    }
}
