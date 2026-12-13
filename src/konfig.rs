//! Modelle (modelle.json), Profile (profile\<id>\<Name>.json) und Einstellungen.
//! Das Format stammt aus der früheren Python-Fassung; neue Felder haben Standardwerte.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Name des Programms (Fenstertitel, Infobereich, Autostart)
pub const NAME: &str = "Llama Control";

pub const LLAMA_ORDNER: &str = r"D:\ai\llamacpp";
pub const MODELL_WURZEL: &str = r"D:\ai\ai_models";

/// Ordner mit modelle.json usw.: neben der exe; beim Entwickeln (target\...) das Projekt.
pub fn daten_ordner() -> PathBuf {
    let exe = std::env::current_exe().unwrap_or_default();
    let mut ordner = exe.parent().map(Path::to_path_buf).unwrap_or_default();
    let text = ordner.to_string_lossy().to_lowercase();
    if text.contains(r"\target\") {
        while let Some(p) = ordner.parent() {
            let ende = ordner.file_name().map(|n| n.to_string_lossy().to_lowercase());
            ordner = p.to_path_buf();
            if ende.as_deref() == Some("target") {
                break;
            }
        }
    }
    ordner
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Modell {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub datei: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mmproj: Option<String>,
    #[serde(default = "std_kontext")]
    pub kontext: u32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub beschreibung: String,
    /// gemessener oder bekannter KV-Bedarf (KiB je Token bei q8_0); sonst aus dem GGUF geschaetzt
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kv_kib_je_token: Option<f64>,
    /// Altlasten der früheren Python-Fassung, werden mitgeschleppt
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skript: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engram_q8: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engram_std: Option<String>,
    /// Sampling-Empfehlung des Herstellers (mit Denken); Startwert neuer Profile
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sampling: Option<Empfehlung>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub profile: Vec<serde_json::Value>,
}

/// Sampling-Empfehlung eines Modells (in modelle.json unter "sampling")
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Empfehlung {
    pub temp: f32,
    pub top_p: f32,
    pub top_k: i32,
    pub min_p: f32,
    #[serde(default)]
    pub presence_penalty: f32,
    #[serde(default = "eins")]
    pub repeat_penalty: f32,
}

fn eins() -> f32 {
    1.0
}

impl Empfehlung {
    pub fn anwenden(&self, q: &mut Parameter) {
        q.temp = self.temp;
        q.top_p = self.top_p;
        q.top_k = self.top_k;
        q.min_p = self.min_p;
        q.presence_penalty = self.presence_penalty;
        q.repeat_penalty = self.repeat_penalty;
    }

    pub fn kurz(&self) -> String {
        format!("Temperatur {} · Top-P {} · Top-K {} · Min-P {}", self.temp, self.top_p, self.top_k, self.min_p)
    }
}

impl Modell {
    pub fn anzeige(&self) -> &str {
        if self.name.is_empty() { &self.id } else { &self.name }
    }
}

fn std_kontext() -> u32 {
    32768
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModellDatei {
    #[serde(default = "std_api_port")]
    pub api_port: u16,
    #[serde(default)]
    pub modelle: Vec<Modell>,
}

fn std_api_port() -> u16 {
    8099
}

pub fn modelle_laden() -> ModellDatei {
    let pfad = daten_ordner().join("modelle.json");
    std::fs::read_to_string(&pfad)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or(ModellDatei { api_port: 8099, modelle: Vec::new() })
}

pub fn modelle_speichern(d: &ModellDatei) -> Result<(), String> {
    let pfad = daten_ordner().join("modelle.json");
    let text = serde_json::to_string_pretty(d).map_err(|e| e.to_string())?;
    std::fs::write(&pfad, text).map_err(|e| e.to_string())
}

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
    pub kv: String,
    pub denken: bool,
    pub ohne_bild: bool,
    /// auto | gpu | cache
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
    /// zusaetzliche Argumente, Leerzeichen-getrennt
    pub extra: String,
}

impl Default for Profil {
    fn default() -> Self {
        Profil {
            name: "Standard".into(),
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

pub fn profil_ordner(modell_id: &str) -> PathBuf {
    daten_ordner().join("profile").join(modell_id)
}

pub fn profile_liste(modell: &Modell) -> Vec<String> {
    let mut namen: Vec<String> = std::fs::read_dir(profil_ordner(&modell.id))
        .map(|it| {
            it.filter_map(|e| e.ok())
                .filter_map(|e| {
                    let p = e.path();
                    if p.extension().and_then(|x| x.to_str()) == Some("json") {
                        p.file_stem().map(|s| s.to_string_lossy().into_owned())
                    } else {
                        None
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    namen.sort_by_key(|n| (n != "Standard", n.to_lowercase()));
    if namen.is_empty() {
        namen.push("Standard".into());
    }
    namen
}

pub fn profil_laden(modell: &Modell, name: &str) -> Profil {
    let pfad = profil_ordner(&modell.id).join(format!("{name}.json"));
    let mut p = std::fs::read_to_string(&pfad)
        .ok()
        .and_then(|t| serde_json::from_str::<Profil>(&t).ok())
        .unwrap_or_else(|| Profil::fuer(modell));
    p.name = name.to_string();
    p
}

pub fn profil_speichern(modell: &Modell, profil: &Profil) -> Result<(), String> {
    let ordner = profil_ordner(&modell.id);
    std::fs::create_dir_all(&ordner).map_err(|e| e.to_string())?;
    let text = serde_json::to_string_pretty(profil).map_err(|e| e.to_string())?;
    std::fs::write(ordner.join(format!("{}.json", profil.name)), text).map_err(|e| e.to_string())
}

pub fn profil_loeschen(modell: &Modell, name: &str) -> Result<(), String> {
    std::fs::remove_file(profil_ordner(&modell.id).join(format!("{name}.json")))
        .map_err(|e| e.to_string())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Einstellungen {
    pub dunkel: bool,
    pub modell: Option<String>,
    /// zuletzt benutztes Profil je Modell (auch fuer API-Starts)
    pub profil_je_modell: BTreeMap<String, String>,
    pub hinweis_gezeigt: bool,
}

impl Default for Einstellungen {
    fn default() -> Self {
        Einstellungen {
            dunkel: true,
            modell: None,
            profil_je_modell: BTreeMap::new(),
            hinweis_gezeigt: false,
        }
    }
}

pub fn einstellungen_laden() -> Einstellungen {
    std::fs::read_to_string(daten_ordner().join("einstellungen.json"))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

pub fn einstellungen_speichern(e: &Einstellungen) {
    if let Ok(t) = serde_json::to_string_pretty(e) {
        let _ = std::fs::write(daten_ordner().join("einstellungen.json"), t);
    }
}

/// GGUF-Dateien unter der Modellwurzel, die noch nicht in der Liste stehen
pub fn bibliothek_durchsuchen(bekannt: &[Modell]) -> Vec<PathBuf> {
    let bekannte: Vec<String> = bekannt.iter().map(|m| m.datei.to_lowercase()).collect();
    let mut gefunden = Vec::new();
    let mut stapel = vec![PathBuf::from(MODELL_WURZEL)];
    let teil = regex::Regex::new(r"-0000[2-9]-of-\d{5}\.gguf$").unwrap();
    while let Some(ordner) = stapel.pop() {
        let Ok(it) = std::fs::read_dir(&ordner) else { continue };
        for e in it.flatten() {
            let p = e.path();
            if p.is_dir() {
                stapel.push(p);
                continue;
            }
            let name = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
            if !name.ends_with(".gguf") || name.starts_with("mmproj") || teil.is_match(&name) {
                continue;
            }
            if name.contains("engram") || name.contains("embed") && name.contains("bge") {
                continue;
            }
            let pfad = p.to_string_lossy().to_lowercase();
            if !bekannte.contains(&pfad) {
                gefunden.push(p);
            }
        }
    }
    gefunden.sort();
    gefunden
}

/// Neues Modell aus einer GGUF-Datei: id aus dem Dateinamen, mmproj im selben Ordner
pub fn modell_aus_datei(pfad: &Path) -> Modell {
    let stamm = pfad.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ohne_teil = regex::Regex::new(r"-00001-of-\d{5}$").unwrap().replace(&stamm, "").into_owned();
    let id = ohne_teil.to_lowercase().replace([' ', '.'], "-");
    let mmproj = pfad.parent().and_then(|o| {
        std::fs::read_dir(o).ok()?.flatten().map(|e| e.path()).find(|p| {
            p.file_name()
                .map(|n| n.to_string_lossy().to_lowercase().starts_with("mmproj"))
                .unwrap_or(false)
        })
    });
    Modell {
        id,
        name: ohne_teil,
        datei: pfad.to_string_lossy().into_owned(),
        mmproj: mmproj.map(|p| p.to_string_lossy().into_owned()),
        kontext: 32768,
        ..Modell::default()
    }
}
