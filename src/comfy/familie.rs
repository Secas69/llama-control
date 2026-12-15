//! Welche Bildmodelle liegen im Modellordner? Anders als ein Sprachmodell braucht ein Bildmodell meist passende Dateien dazu
//! (Text-Encoder, VAE) und je Familie einen eigenen Rechenweg. Die Familie verraten die Namen der Tensoren, nicht der Dateiname.

use super::{BildEinstellungen, BildModell};
use crate::gguf::Gguf;
use crate::system;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::io::Read;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Familie {
    #[default]
    Flux3,
    /// nur Klein; die grosse Fassung braucht einen anderen Text-Encoder
    Flux2,
    Flux1,
    /// SDXL und alles, was darauf aufbaut (Pony, Illustrious, Animagine …); eine Datei enthaelt alles
    Sdxl,
    Qwen21,
}

impl Familie {
    pub fn name(self) -> &'static str {
        match self {
            Familie::Flux3 => "FLUX 3",
            Familie::Flux2 => "FLUX 2",
            Familie::Flux1 => "FLUX 1",
            Familie::Sdxl => "SDXL",
            Familie::Qwen21 => "Qwen-Image 2.1",
        }
    }

    fn aus_tensoren<'a>(mut namen: impl Iterator<Item = &'a str>) -> Option<Familie> {
        let mut qwen = (false, false);
        namen.find_map(|n| {
            let n = n.strip_prefix("model.diffusion_model.").unwrap_or(n);
            qwen.0 |= n.starts_with("modulation.");
            qwen.1 |= n.starts_with("transformer_blocks.0.");
            match n {
                _ if n.starts_with("conditioner.embedders.1.") => Some(Familie::Sdxl),
                _ if n.starts_with("content_mode_blocks.") => Some(Familie::Flux3),
                // was FLUX 1 je Block hat, hat FLUX 2 nur einmal fuer alle
                _ if n.starts_with("double_stream_modulation_img.") => Some(Familie::Flux2),
                _ if n.starts_with("double_blocks.0.img_mod.") => Some(Familie::Flux1),
                _ if qwen == (true, true) => Some(Familie::Qwen21),
                _ => None,
            }
        })
    }

    /// None, wenn Llama Control mit dieser Datei nicht rechnen kann
    pub fn erkennen(pfad: &Path) -> Option<Familie> {
        if pfad.extension()?.eq_ignore_ascii_case("gguf") {
            let g = Gguf::einzeln(pfad).ok()?;
            return Self::aus_tensoren(g.tensoren.iter().map(|t| t.name.as_str()));
        }
        Self::aus_tensoren(safetensors_kopf(pfad)?.keys().map(String::as_str))
    }
}

/// Kopf einer safetensors-Datei: Laenge (8 Byte), dann JSON
fn safetensors_kopf(pfad: &Path) -> Option<Map<String, Value>> {
    let mut datei = std::fs::File::open(pfad).ok()?;
    let mut laenge = [0u8; 8];
    datei.read_exact(&mut laenge).ok()?;
    let laenge = u64::from_le_bytes(laenge);
    if laenge > 100 * 1024 * 1024 {
        return None;
    }
    let mut kopf = Vec::new();
    datei.take(laenge).read_to_end(&mut kopf).ok()?;
    serde_json::from_slice(&kopf).ok()
}

/// Dateien je Unterordner, so benannt, wie ComfyUI sie nennt
#[derive(Debug, Clone, Default)]
pub struct Modelldateien {
    pub checkpoints: Vec<String>,
    pub unet: Vec<String>,
    pub clip: Vec<String>,
    pub vae: Vec<String>,
    pub loras: Vec<String>,
    /// Erweiterung ComfyUI-GGUF ist da
    pub gguf: bool,
}

#[derive(Debug, Default)]
pub struct Fund {
    pub neu: Vec<BildModell>,
    /// Datei und was ihr fehlt
    pub unvollstaendig: Vec<(String, String)>,
}

const UNET: [&str; 2] = ["unet", "diffusion_models"];

/// Ordner, in denen ComfyUI sucht: der Modellordner und die aus extra_model_paths.yaml
fn wurzeln(b: &BildEinstellungen) -> Vec<PathBuf> {
    let yaml = Path::new(&b.comfy_ordner).join("ComfyUI").join("extra_model_paths.yaml");
    let yaml = std::fs::read_to_string(yaml).unwrap_or_default();
    let weitere = yaml.lines().filter_map(|z| z.trim().strip_prefix("base_path:"));
    let mut wurzeln = vec![b.modelle_pfad()];
    wurzeln.extend(weitere.map(|p| PathBuf::from(p.trim().trim_matches('"'))));
    wurzeln
}

pub fn dateien_suchen(b: &BildEinstellungen) -> Modelldateien {
    let wurzeln = wurzeln(b);
    let unter = |ordner: &[&str]| {
        let alle = wurzeln.iter().flat_map(|w| ordner.iter().flat_map(|o| modelldateien(&w.join(o))));
        let mut namen: Vec<String> = alle.collect();
        namen.sort_by_key(|s| s.to_lowercase());
        namen.dedup();
        namen
    };
    Modelldateien {
        checkpoints: unter(&["checkpoints"]),
        unet: unter(&UNET),
        clip: unter(&["clip", "text_encoders"]),
        vae: unter(&["vae"]),
        loras: unter(&["loras"]),
        gguf: Path::new(&b.comfy_ordner).join("ComfyUI").join("custom_nodes").join("ComfyUI-GGUF").is_dir(),
    }
}

/// Sieht in jede Datei, die noch nicht eingetragen ist
pub fn neue_bildmodelle(b: &BildEinstellungen, vorhandene: &[BildModell]) -> Fund {
    let wurzeln = wurzeln(b);
    finden(&dateien_suchen(b), vorhandene, |ordner, datei| {
        let ordner: &[&str] = if ordner == "unet" { &UNET } else { &["checkpoints"] };
        let pfad = wurzeln.iter().flat_map(|w| ordner.iter().map(|o| w.join(o).join(datei))).find(|p| p.is_file())?;
        Familie::erkennen(&pfad)
    })
}

/// Modelldateien unter einem Ordner, relativ mit „\“
fn modelldateien(ordner: &Path) -> Vec<String> {
    const ENDUNGEN: [&str; 6] = ["safetensors", "gguf", "ckpt", "pt", "pth", "sft"];
    let mut dateien = system::dateien_unter(ordner);
    dateien.retain(|p| p.extension().is_some_and(|e| ENDUNGEN.contains(&e.to_string_lossy().to_lowercase().as_str())));
    dateien.iter().filter_map(|p| Some(p.strip_prefix(ordner).ok()?.to_string_lossy().into_owned())).collect()
}

/// Bildmodelle, die noch nicht eingetragen sind. `familie` sieht in die Datei (Unterordner, Name).
fn finden(dateien: &Modelldateien, vorhandene: &[BildModell], familie: impl Fn(&str, &str) -> Option<Familie>) -> Fund {
    let mut fund = Fund::default();
    let kandidaten = dateien.checkpoints.iter().map(|d| ("checkpoints", d)).chain(dateien.unet.iter().map(|d| ("unet", d)));
    for (ordner, datei) in kandidaten {
        let klein = datei.to_lowercase();
        // diese veraendern ein Bild, statt eins zu erzeugen
        let bearbeitet = ["fill", "kontext", "inpaint", "edit", "refiner", "canny", "depth"].iter().any(|w| klein.contains(w));
        if bearbeitet || vorhandene.iter().any(|m| m.unet == *datei) {
            continue;
        }
        let Some(f) = familie(ordner, datei) else { continue };
        if (f == Familie::Sdxl) != (ordner == "checkpoints") {
            continue; // liegt dort, wo ComfyUI sie fuer diese Familie nicht sucht
        }
        if klein.ends_with(".gguf") && !dateien.gguf {
            fund.unvollstaendig.push((datei.clone(), "die Erweiterung ComfyUI-GGUF".into()));
            continue;
        }
        match eintrag(f, datei, dateien) {
            Ok(mut m) => {
                let ids: Vec<&str> = vorhandene.iter().chain(&fund.neu).map(|m| m.id.as_str()).collect();
                if ids.contains(&m.id.as_str()) {
                    m.id = (2..).map(|n| format!("{}-{n}", m.id)).find(|id| !ids.contains(&id.as_str())).unwrap_or_default();
                }
                fund.neu.push(m);
            }
            Err(fehlt) => fund.unvollstaendig.push((datei.clone(), fehlt)),
        }
    }
    fund
}

/// Eintrag mit passenden Zusatzdateien und ueblichen Werten; `Err` nennt, was fehlt
fn eintrag(familie: Familie, datei: &str, d: &Modelldateien) -> Result<BildModell, String> {
    let suchen = |liste: &[String], teile: &[&str], was: &str| {
        let passt = |n: &&String| teile.iter().all(|t| n.to_lowercase().contains(t));
        liste.iter().find(passt).cloned().ok_or(was.to_string())
    };
    let stamm = Path::new(datei).file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let klein = stamm.to_lowercase();
    let teile: Vec<&str> = klein.split(|c: char| !c.is_ascii_alphanumeric()).filter(|t| !t.is_empty()).collect();
    let mut m = BildModell {
        id: teile.join("-"),
        name: stamm.clone(),
        art: familie,
        unet: datei.into(),
        sampler: "euler".into(),
        scheduler: "simple".into(),
        cfg: 1.0,
        schritte: 20,
        lora_staerke: 0.75,
        breite: 1024,
        hoehe: 1024,
        ..Default::default()
    };
    match familie {
        Familie::Sdxl => {
            (m.sampler, m.scheduler) = ("euler_ancestral".into(), "normal".into());
            (m.schritte, m.cfg) = (28, 6.0);
            if klein.contains("pony") {
                m.vorspann = "score_9, score_8_up, score_7_up".into();
            } else if ["animagine", "illustrious", "noobai"].iter().any(|n| klein.contains(n)) {
                m.vorspann = "masterpiece, best quality".into();
            }
        }
        Familie::Flux1 => {
            m.clip = suchen(&d.clip, &["clip_l"], "der Text-Encoder clip_l")?;
            m.clip2 = suchen(&d.clip, &["t5xxl"], "der Text-Encoder t5xxl")?;
            m.vae = d
                .vae
                .iter()
                .find(|v| v.to_lowercase().ends_with("ae.safetensors") && Path::new(v).file_stem().is_some_and(|s| s == "ae"))
                .cloned()
                .ok_or("die VAE ae.safetensors")?;
            m.clip_typ = "flux".into();
            if klein.contains("schnell") {
                m.schritte = 4;
            }
        }
        Familie::Qwen21 => {
            m.clip = suchen(&d.clip, &["qwen3vl_8b"], "der Text-Encoder qwen3vl_8b")?;
            m.vae = suchen(&d.vae, &["qwen_image_2.1"], "die VAE qwen_image_2.1")?;
            m.clip_typ = "qwen_image".into();
            m.schritte = 25;
        }
        Familie::Flux2 => {
            // Der Text-Encoder muss zur Groesse passen; ComfyUI nimmt auch die Fassung, die Bilder versteht (VL)
            let groesse = match () {
                _ if klein.contains("9b") => "8b",
                _ if klein.contains("4b") => "4b",
                _ => return Err("die Angabe 4B oder 9B im Dateinamen; nur FLUX 2 Klein wird unterstützt".into()),
            };
            let passt = |n: &&String| {
                let n = n.to_lowercase().replace('_', "");
                n.contains(&format!("qwen3{groesse}")) || n.contains(&format!("qwen3vl{groesse}"))
            };
            m.clip = d.clip.iter().find(passt).cloned().ok_or(format!("der Text-Encoder qwen_3_{groesse}"))?;
            m.vae = suchen(&d.vae, &["flux2-vae"], "die VAE flux2-vae")?;
            m.clip_typ = "flux2".into();
            (m.schritte, m.cfg) = if klein.contains("base") { (20, 5.0) } else { (4, 1.0) };
        }
        Familie::Flux3 => {
            m.clip = suchen(&d.clip, &["qwen3vl_4b"], "der Text-Encoder qwen3vl_4b")?;
            m.vae = suchen(&d.vae, &["flux2-vae"], "die VAE flux2-vae")?;
            m.clip_typ = "flux3".into();
            m.schritte = 16;
        }
    }
    Ok(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn familie_aus_den_tensoren() {
        let f = |namen: &[&str]| Familie::aus_tensoren(namen.iter().copied());
        assert_eq!(f(&["model.diffusion_model.input_blocks.0.0.weight", "conditioner.embedders.1.model.x"]), Some(Familie::Sdxl));
        assert_eq!(f(&["model.diffusion_model.double_blocks.0.img_mod.lin.weight"]), Some(Familie::Flux1));
        assert_eq!(f(&["double_stream_modulation_img.lin.weight", "double_blocks.0.img_attn.qkv.weight"]), Some(Familie::Flux2));
        assert_eq!(f(&["content_mode_blocks.image.0.x"]), Some(Familie::Flux3));
        assert_eq!(f(&["modulation.linear.weight", "transformer_blocks.0.attn.to_q.weight"]), Some(Familie::Qwen21));
        assert_eq!(f(&["transformer_blocks.0.img_mod.1.weight"]), None, "aelteres Qwen-Image");
    }

    #[test]
    fn nur_vollstaendige_neue_modelle() {
        let l = |n: &[&str]| n.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let mut d = Modelldateien {
            checkpoints: l(&["pony XL.safetensors", "flux.safetensors"]),
            unet: l(&["flux1-dev.gguf", "flux1-fill-dev.gguf", "qwen.safetensors", "schon_da.safetensors"]),
            clip: l(&["clip_l.safetensors", "t5xxl_fp8.safetensors"]),
            vae: l(&["animevae.safetensors", "ae.safetensors"]),
            gguf: true,
            ..Default::default()
        };
        let familie = |_: &str, n: &str| match n {
            n if n.starts_with("pony") => Some(Familie::Sdxl),
            n if n.starts_with("qwen") => Some(Familie::Qwen21),
            _ => Some(Familie::Flux1),
        };
        let da = [BildModell { id: "pony-xl".into(), unet: "schon_da.safetensors".into(), ..Default::default() }];
        let fund = finden(&d, &da, familie);
        let neu: Vec<_> = fund.neu.iter().map(|m| (m.id.as_str(), m.art, m.vae.as_str())).collect();
        assert_eq!(neu, [("pony-xl-2", Familie::Sdxl, ""), ("flux1-dev", Familie::Flux1, "ae.safetensors")]);
        assert!(fund.neu[0].vorspann.starts_with("score_9"));
        assert_eq!(fund.unvollstaendig, [("qwen.safetensors".to_string(), "der Text-Encoder qwen3vl_8b".to_string())]);
        // FLUX 2 nimmt den Encoder seiner Groesse
        d.unet = l(&["flux-2-klein-9b-Q4.gguf", "flux-2-klein-base-4b.safetensors"]);
        d.clip = l(&["qwen3vl_4b_int8.safetensors", "qwen_3_8b.safetensors"]);
        d.vae = l(&["flux2-vae.safetensors"]);
        let fund = finden(&d, &da, |_, n| Some(if n.starts_with("flux-2") { Familie::Flux2 } else { Familie::Sdxl }));
        let zwei: Vec<_> = fund.neu.iter().filter(|m| m.art == Familie::Flux2).map(|m| (m.clip.as_str(), m.schritte)).collect();
        assert_eq!(zwei, [("qwen_3_8b.safetensors", 4), ("qwen3vl_4b_int8.safetensors", 20)]);
        d.unet = l(&["flux1-dev.gguf"]);
        d.gguf = false;
        assert!(finden(&d, &da, familie).unvollstaendig.iter().any(|(n, _)| n == "flux1-dev.gguf"));
    }
}
