//! profile\<Modell-id>\<Name>.json: mit welchen Werten ein Modell startet.

use super::{Modell, daten_ordner, einstellungen_laden, json_laden, json_speichern};
use crate::system;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Profil, mit dem jedes Modell anfaengt
pub const STANDARD: &str = "Standard";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Parameter {
    pub ngl: i32,
    pub threads: i32,
    pub threads_batch: i32,
    pub batch: i32,
    pub ubatch: i32,
    pub flash: String,
    pub temp: f32,
    pub top_p: f32,
    pub top_k: i32,
    pub min_p: f32,
    pub repeat_penalty: f32,
    pub presence_penalty: f32,
    pub frequency_penalty: f32,
    pub seed: i64,
    pub n_predict: i32,
}

impl Default for Parameter {
    fn default() -> Self {
        Parameter {
            ngl: 999,
            threads: 8,
            threads_batch: 16,
            batch: 2048,
            ubatch: 2048,
            flash: "on".into(),
            temp: 0.8,
            top_p: 0.95,
            top_k: 40,
            min_p: 0.05,
            repeat_penalty: 1.0,
            presence_penalty: 0.0,
            frequency_penalty: 0.0,
            seed: -1,
            n_predict: -1,
        }
    }
}

/// Sampling ohne Denken (Qwen-Empfehlung 0.7 / 0.8 / 20 / 0 / presence 1.5)
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SamplingOhneDenken {
    pub temp: f32,
    pub top_p: f32,
    pub top_k: i32,
    pub min_p: f32,
    pub presence_penalty: f32,
}

impl Default for SamplingOhneDenken {
    fn default() -> Self {
        SamplingOhneDenken { temp: 0.7, top_p: 0.8, top_k: 20, min_p: 0.0, presence_penalty: 1.5 }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Profil {
    pub name: String,
    pub kontext: u32,
    /// q8_0 | f16 | q4_0
    pub kv: String,
    pub denken: bool,
    pub ohne_bild: bool,
    /// auto | gpu | cache | cpu
    pub modus: String,
    /// auto | an | aus
    pub mtp: String,
    pub mtp_n: u32,
    pub port: u16,
    pub parameter: Parameter,
    pub ohne_denken: SamplingOhneDenken,
    /// "auto" = beste vorhandene Fassung, "eingebaut" = die im Modell, sonst Dateipfad
    pub engram: String,
    /// ssd = bei Bedarf lesen (--lazy-mode on), ram = ganz laden (--lazy-mode off)
    pub engram_ablage: String,
    /// 0 = automatisch aus dem freien Grafikspeicher
    pub cache_mib: u32,
    pub cpu_share: f32,
    /// Prompt-Cache im RAM (MiB); llama.cpp nimmt sonst 8192
    pub cache_ram_mib: i32,
    /// auto | gpu | cpu
    pub bild_ort: String,
    /// zusaetzliche Argumente als Text
    pub extra: String,
}

impl Default for Profil {
    fn default() -> Self {
        Profil {
            name: STANDARD.into(),
            kontext: 32768,
            kv: "q8_0".into(),
            denken: true,
            ohne_bild: false,
            modus: "auto".into(),
            mtp: "auto".into(),
            mtp_n: 2,
            port: 8080,
            parameter: Parameter::default(),
            ohne_denken: SamplingOhneDenken::default(),
            engram: "auto".into(),
            engram_ablage: "ssd".into(),
            cache_mib: 0,
            cpu_share: 0.9,
            cache_ram_mib: 2048,
            bild_ort: "auto".into(),
            extra: String::new(),
        }
    }
}

impl Profil {
    /// Startwerte fuer ein Modell ohne gespeichertes Profil
    pub fn fuer(modell: &Modell) -> Profil {
        let mut p = Profil { kontext: modell.kontext, ..Profil::default() };
        if let Some(e) = &modell.sampling {
            e.anwenden(&mut p.parameter);
        }
        p
    }
}

fn profil_ordner(modell_id: &str) -> PathBuf {
    daten_ordner().join("profile").join(modell_id)
}

fn profil_pfad(modell_id: &str, name: &str) -> PathBuf {
    profil_ordner(modell_id).join(format!("{name}.json"))
}

/// Taugt der Name als Dateiname?
pub fn profilname_gueltig(name: &str) -> bool {
    !name.trim().is_empty() && !name.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|'])
}

/// Namen aller Profile eines Modells, zuerst „Standard“. Das gibt es immer, auch ohne Datei (dann mit den Vorgaben).
pub fn profile_liste(modell: &Modell) -> Vec<String> {
    let json = system::dateien_in(&profil_ordner(&modell.id)).filter(|p| p.extension().is_some_and(|e| e == "json"));
    let mut namen: Vec<String> = json.filter_map(|p| Some(p.file_stem()?.to_string_lossy().into_owned())).collect();
    if !namen.iter().any(|n| n == STANDARD) {
        namen.push(STANDARD.into());
    }
    namen.sort_by_key(|n| (n != STANDARD, n.to_lowercase()));
    namen
}

pub fn profil_laden(modell: &Modell, name: &str) -> Profil {
    let mut p = json_laden(&profil_pfad(&modell.id, name)).unwrap_or_else(|| Profil::fuer(modell));
    p.name = name.to_string();
    p
}

/// Das zuletzt benutzte Profil des Modells
pub fn profil_zuletzt(modell: &Modell) -> Profil {
    let name = einstellungen_laden().profil_je_modell.get(&modell.id).cloned();
    profil_laden(modell, name.as_deref().unwrap_or(STANDARD))
}

/// Kontext, mit dem eine Anfrage das Modell startet: der aus dem zuletzt benutzten Profil
pub fn kontext_beim_start(modell: &Modell) -> u32 {
    profil_zuletzt(modell).kontext
}

pub fn profil_speichern(modell: &Modell, profil: &Profil) -> Result<(), String> {
    json_speichern(&profil_pfad(&modell.id, &profil.name), profil)
}

pub fn profil_loeschen(modell: &Modell, name: &str) -> Result<(), String> {
    std::fs::remove_file(profil_pfad(&modell.id, name)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profilnamen() {
        assert!(profilname_gueltig("Standard 2"));
        assert!(!profilname_gueltig(" "));
        assert!(!profilname_gueltig(r"..\fremd"));
    }
}
