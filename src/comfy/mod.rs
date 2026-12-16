//! ComfyUI, das die Bilder rechnet. Hier: seine Einstellungen und die Bildmodelle (bilder.json).
//! Daneben `installation` (Version, Installation, Update), `dienst` (starten, beenden, Speicher freigeben) und
//! `rechnen` (aus einem Prompt ein Bild).

mod dienst;
mod familie;
mod installation;
mod rechnen;

pub use dienst::*;
pub use familie::*;
pub use installation::*;
pub use rechnen::*;

use crate::{argumente, konfig};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Name des Ordners, den ComfyUI portable mitbringt
pub const ORDNER: &str = "ComfyUI_windows_portable";
/// Startoption fuer den Modellordner
const MODELLE: &str = "--models-directory";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct BildEinstellungen {
    pub comfy_url: String,
    /// ComfyUI portable; leer = nicht selbst starten
    pub comfy_ordner: String,
    pub comfy_argumente: Vec<String>,
    /// Ordner mit allen Bildmodellen; leer = ComfyUI\models
    pub modell_ordner: String,
    pub bildmodelle: Vec<BildModell>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct BildModell {
    pub id: String,
    /// Name in LiteLLM/OpenCode; leer = bild/<id>
    pub litellm_name: String,
    pub name: String,
    /// bestimmt den Rechenweg; fehlt sie in alten Dateien, ist es FLUX 3
    pub art: Familie,
    /// bei SDXL der Checkpoint, der alles enthaelt
    pub unet: String,
    pub clip: String,
    /// zweiter Text-Encoder (FLUX 1)
    pub clip2: String,
    pub clip_typ: String,
    pub vae: String,
    pub schritte: u32,
    pub cfg: f32,
    pub sampler: String,
    pub scheduler: String,
    /// LoRA-Datei in ComfyUI/models/loras; leer = ohne
    pub lora: String,
    pub lora_staerke: f32,
    /// vor jeden Prompt gesetzt, wenn er fehlt (z. B. Ausloesewort des LoRA)
    pub vorspann: String,
    pub breite: u32,
    pub hoehe: u32,
}

impl Default for BildEinstellungen {
    fn default() -> Self {
        let flux = BildModell {
            id: "flux3-klein".into(),
            litellm_name: String::new(),
            name: "FLUX 3 Klein (int8, ComfyUI)".into(),
            art: Familie::Flux3,
            unet: "flux3-image-klein-int8-convrot.safetensors".into(),
            clip: "qwen3vl_4b_int8_convrot.safetensors".into(),
            clip2: String::new(),
            clip_typ: "flux3".into(),
            vae: "flux2-vae.safetensors".into(),
            schritte: 16,
            cfg: 1.0,
            sampler: "euler".into(),
            scheduler: "simple".into(),
            lora: String::new(),
            lora_staerke: 0.75,
            vorspann: String::new(),
            breite: 1024,
            hoehe: 1024,
        };
        BildEinstellungen {
            comfy_url: "http://127.0.0.1:8188".into(),
            comfy_ordner: String::new(),
            comfy_argumente: argumente_vorgabe(),
            modell_ordner: String::new(),
            bildmodelle: vec![flux],
        }
    }
}

pub fn argumente_vorgabe() -> Vec<String> {
    argumente::teilen(r"-s ComfyUI\main.py --windows-standalone-build --disable-pinned-memory --disable-auto-launch")
}

impl BildEinstellungen {
    /// Ordner, in dem ComfyUI seine Modelle sucht
    pub fn modelle_pfad(&self) -> PathBuf {
        if !self.modell_ordner.is_empty() {
            return PathBuf::from(&self.modell_ordner);
        }
        let aus_optionen = argumente::wert(&self.comfy_argumente, MODELLE).map(PathBuf::from);
        aus_optionen.unwrap_or_else(|| Path::new(&self.comfy_ordner).join("ComfyUI").join("models"))
    }

    /// Port aus der Adresse
    fn port(&self) -> u16 {
        self.comfy_url.trim_end_matches('/').rsplit(':').next().and_then(|p| p.parse().ok()).unwrap_or(8188)
    }

    /// Argumente fuer den Start: die eingestellten, dazu Modellordner und Port aus der Adresse
    pub fn startargumente(&self) -> Vec<String> {
        let mut a = self.comfy_argumente.clone();
        if !self.modell_ordner.is_empty() {
            argumente::wert_setzen(&mut a, MODELLE, Some(&self.modell_ordner));
        }
        if self.port() != 8188 && !argumente::hat(&a, "--port") {
            argumente::wert_setzen(&mut a, "--port", Some(&self.port().to_string()));
        }
        a
    }
}

fn bilder_pfad() -> PathBuf {
    konfig::daten_pfad("bilder.json")
}

/// bilder.json; beim ersten Mal mit den Vorgaben angelegt
pub fn einstellungen_laden() -> BildEinstellungen {
    let pfad = bilder_pfad();
    if !pfad.exists() {
        let _ = einstellungen_speichern(&BildEinstellungen::default());
    }
    let mut b: BildEinstellungen = konfig::json_laden(&pfad).unwrap_or_default();
    if !b.comfy_ordner.is_empty() {
        b.comfy_ordner = konfig::ordner_finden(&b.comfy_ordner, ORDNER).to_string_lossy().into_owned();
    }
    b
}

pub fn einstellungen_speichern(b: &BildEinstellungen) -> Result<(), String> {
    konfig::json_speichern(&bilder_pfad(), b)
}

/// Bildmodelle, die andere Programme sehen: nur, wenn ComfyUI eingerichtet ist
pub fn angebotene_modelle() -> Vec<BildModell> {
    let b = einstellungen_laden();
    if b.comfy_ordner.is_empty() { Vec::new() } else { b.bildmodelle }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startargumente() {
        let mut b = BildEinstellungen { comfy_ordner: r"D:\c".into(), ..Default::default() };
        assert_eq!(b.startargumente(), argumente_vorgabe());
        assert_eq!(b.modelle_pfad(), Path::new(r"D:\c\ComfyUI\models"));
        b.modell_ordner = r"D:\meine modelle".into();
        b.comfy_url = "http://127.0.0.1:8190/".into();
        assert!(argumente::text(&b.startargumente()).ends_with(r#"--models-directory "D:\meine modelle" --port 8190"#));
        assert_eq!(b.modelle_pfad(), Path::new(r"D:\meine modelle"));
    }
}
