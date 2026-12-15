//! Modelle (modelle.json), Profile (profile\<id>\<Name>.json) und Einstellungen.
//! Alle JSON-Dateien laufen ueber `json_laden`/`json_speichern`.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, RwLock};

/// Name des Programms (Fenstertitel, Infobereich, Autostart)
pub const NAME: &str = "Llama Control";

/// Wo alles liegt. Ohne eigene Angabe unterhalb von Llama Control selbst.
#[derive(Debug, Clone)]
struct Ordner {
    llama: PathBuf,
    modelle: PathBuf,
    litellm: PathBuf,
}

impl Ordner {
    fn aus(e: &Einstellungen) -> Ordner {
        let modelle = if e.modell_ordner.is_empty() { daten_pfad("modelle") } else { PathBuf::from(&e.modell_ordner) };
        Ordner {
            llama: ordner_finden(&e.llama_ordner, daten_pfad("llama.cpp")),
            modelle,
            litellm: ordner_finden(&e.litellm_ordner, daten_pfad("litellm")),
        }
    }
}

/// Eigener Ordner oder der uebliche neben der exe. Gibt es den eigenen nicht mehr, den ueblichen aber
/// schon, wurde alles zusammen verschoben.
fn ordner_finden(eigener: &str, ueblich: PathBuf) -> PathBuf {
    let eigener = Path::new(eigener);
    if eigener.as_os_str().is_empty() || (!eigener.exists() && ueblich.exists()) { ueblich } else { eigener.to_path_buf() }
}

/// im Fenster aenderbar, deshalb nicht fest
static ORDNER: LazyLock<RwLock<Ordner>> = LazyLock::new(|| RwLock::new(Ordner::aus(&einstellungen_laden())));

fn ordner() -> Ordner {
    ORDNER.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Ordner mit llama-server.exe
pub fn llama_ordner() -> PathBuf {
    ordner().llama
}

/// Wurzel der GGUF-Sammlung
pub fn modell_ordner() -> PathBuf {
    ordner().modelle
}

/// venv, Konfiguration und Schluessel von LiteLLM
pub fn litellm_ordner() -> PathBuf {
    ordner().litellm
}

/// Ordner in den Einstellungen aendern; gilt sofort
pub fn ordner_setzen(aendern: impl FnOnce(&mut Einstellungen)) -> Einstellungen {
    let e = einstellungen_aendern(aendern);
    *ORDNER.write().unwrap_or_else(|e| e.into_inner()) = Ordner::aus(&e);
    e
}

/// Ordner mit modelle.json usw.: neben der exe; beim Entwickeln (target\...) das Projekt.
pub fn daten_ordner() -> PathBuf {
    // zum Testen mit leerem Ordner
    #[cfg(debug_assertions)]
    if let Some(o) = std::env::var_os("LLAMA_CONTROL_DATEN") {
        return o.into();
    }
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

/// Datei im Datenordner
pub fn daten_pfad(name: &str) -> PathBuf {
    daten_ordner().join(name)
}

/// Protokolldatei im Ordner logs
pub fn log_pfad(name: &str) -> PathBuf {
    daten_ordner().join("logs").join(name)
}

// ---------------------------------------------------------------- JSON-Dateien

/// Dateien, die es gibt, die sich aber nicht lesen lassen: Pfad -> Fehler (das Fenster zeigt sie an)
static UNLESBAR: Mutex<BTreeMap<PathBuf, String>> = Mutex::new(BTreeMap::new());
/// nur ein Schreibvorgang zur selben Zeit
static SCHREIBEN: Mutex<()> = Mutex::new(());

/// Meldungen zu unlesbaren Dateien
pub fn unlesbare() -> Vec<String> {
    UNLESBAR.lock().unwrap().iter().map(|(p, e)| format!("{} ist nicht lesbar: {e}", p.display())).collect()
}

/// `None`, wenn die Datei fehlt oder unlesbar ist; Letzteres wird gemerkt und gemeldet
pub fn json_laden<T: DeserializeOwned>(pfad: &Path) -> Option<T> {
    let ergebnis = std::fs::read_to_string(pfad).ok().map(|t| serde_json::from_str(&t).map_err(|e| e.to_string()));
    let mut unlesbar = UNLESBAR.lock().unwrap();
    match ergebnis {
        Some(Err(e)) => {
            unlesbar.insert(pfad.to_path_buf(), e);
            None
        }
        sonst => {
            unlesbar.remove(pfad);
            sonst.and_then(Result::ok)
        }
    }
}

/// Schreibt erst in eine Nebendatei und benennt sie um: ein Absturz hinterlaesst nie eine halbe Datei.
/// Eine unlesbare Vorgaengerdatei bleibt als `.defekt` liegen.
pub fn json_speichern<T: Serialize>(pfad: &Path, wert: &T) -> Result<(), String> {
    text_speichern(pfad, &serde_json::to_string_pretty(wert).map_err(|e| e.to_string())?)
}

pub fn text_speichern(pfad: &Path, text: &str) -> Result<(), String> {
    let _sperre = SCHREIBEN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(o) = pfad.parent() {
        std::fs::create_dir_all(o).map_err(|e| e.to_string())?;
    }
    let mit_endung = |endung: String| {
        let mut p = pfad.as_os_str().to_owned();
        p.push(endung);
        PathBuf::from(p)
    };
    if UNLESBAR.lock().unwrap().remove(pfad).is_some() {
        let _ = std::fs::copy(pfad, mit_endung(".defekt".into()));
    }
    let neben = mit_endung(format!(".{}.neu", std::process::id()));
    let schreiben = || -> std::io::Result<()> {
        let mut f = std::fs::File::create(&neben)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        std::fs::rename(&neben, pfad)
    };
    schreiben().map_err(|e| {
        let _ = std::fs::remove_file(&neben);
        e.to_string()
    })
}

// ---------------------------------------------------------------- Modelle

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
    /// weitere Engram-Dateien ausserhalb des Modellordners (z. B. die eines verwandten Modells)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub engram_dateien: Vec<String>,
    /// Name in LiteLLM/OpenCode; leer = lokal/<Anzeigename>
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub litellm_name: Option<String>,
    /// false = nicht in LiteLLM/OpenCode anbieten
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub litellm: Option<bool>,
    /// Fähigkeiten fuer LiteLLM/OpenCode; leer = aus dem Chat-Template der GGUF
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub werkzeuge: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub denken: Option<bool>,
    /// Sampling-Empfehlung des Herstellers (mit Denken); Startwert neuer Profile
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sampling: Option<Empfehlung>,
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
    json_laden(&daten_pfad("modelle.json")).unwrap_or(ModellDatei { api_port: std_api_port(), modelle: Vec::new() })
}

pub fn modelle_speichern(d: &ModellDatei) -> Result<(), String> {
    json_speichern(&daten_pfad("modelle.json"), d)
}

// ---------------------------------------------------------------- Profile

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

/// Profil, mit dem jedes Modell anfaengt
pub const STANDARD: &str = "Standard";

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
    namen.sort_by_key(|n| (n != STANDARD, n.to_lowercase()));
    if namen.is_empty() {
        namen.push(STANDARD.into());
    }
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

// ---------------------------------------------------------------- Einstellungen

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Einstellungen {
    pub dunkel: bool,
    pub modell: Option<String>,
    /// zuletzt benutztes Profil je Modell (auch fuer API-Starts)
    pub profil_je_modell: BTreeMap<String, String>,
    /// OpenAI-kompatibler Eingang fuer LiteLLM (Chat mit Modellwechsel, Bilder ueber ComfyUI)
    pub weiche_port: u16,
    /// Anfragen an die Weiche duerfen Modelle laden und wechseln (Schalter im Fenster und im Infobereich)
    pub auto_wechsel: bool,
    /// Modell nach so vielen Minuten ohne Anfrage entladen; 0 = nie
    pub entladen_nach_min: u32,
    /// LiteLLM mit der Steuerung starten
    pub litellm: bool,
    pub litellm_port: u16,
    /// Info-Symbole und Einfuehrungen zeigen
    pub hilfe: bool,
    /// Reiter, deren Einfuehrung mit „Verstanden“ geschlossen wurde
    pub hilfe_gelesen: Vec<String>,
    /// eigene Ordner; leer = unterhalb von Llama Control
    pub llama_ordner: String,
    pub modell_ordner: String,
    pub litellm_ordner: String,
}

impl Default for Einstellungen {
    fn default() -> Self {
        Einstellungen {
            dunkel: true,
            modell: None,
            profil_je_modell: BTreeMap::new(),
            weiche_port: 8098,
            auto_wechsel: true,
            entladen_nach_min: 30,
            litellm: true,
            litellm_port: 4000,
            hilfe: true,
            hilfe_gelesen: Vec::new(),
            llama_ordner: String::new(),
            modell_ordner: String::new(),
            litellm_ordner: String::new(),
        }
    }
}

pub fn einstellungen_laden() -> Einstellungen {
    json_laden(&daten_pfad("einstellungen.json")).unwrap_or_default()
}

/// Aendert einzelne Einstellungen in der frisch gelesenen Datei und gibt den neuen Stand zurueck.
/// Fenster, Kern und API schreiben alle hierher; so ueberschreibt keiner die Werte der anderen.
pub fn einstellungen_aendern(aendern: impl FnOnce(&mut Einstellungen)) -> Einstellungen {
    static AENDERN: Mutex<()> = Mutex::new(());
    let _sperre = AENDERN.lock().unwrap_or_else(|e| e.into_inner());
    let mut e = einstellungen_laden();
    aendern(&mut e);
    let _ = json_speichern(&daten_pfad("einstellungen.json"), &e);
    e
}

// ---------------------------------------------------------------- Bibliothek

/// GGUF-Dateien unter der Modellwurzel, die noch nicht in der Liste stehen
pub fn bibliothek_durchsuchen(bekannt: &[Modell]) -> Vec<PathBuf> {
    let bekannte: Vec<String> = bekannt.iter().map(|m| m.datei.to_lowercase()).collect();
    let mut gefunden = Vec::new();
    let mut stapel = vec![modell_ordner()];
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
            if name.contains("engram") {
                continue;
            }
            let pfad = p.to_string_lossy().to_lowercase();
            if !bekannte.contains(&pfad) && ist_sprachmodell(&p) {
                gefunden.push(p);
            }
        }
    }
    gefunden.sort();
    gefunden
}

/// Bildmodelle (Flux …), Text-Encoder, Embeddings und Reranker gibt es auch als GGUF; als Chat-Modell starten sie nicht
fn ist_sprachmodell(pfad: &Path) -> bool {
    let Ok(g) = crate::gguf::Gguf::einzeln(pfad) else { return false };
    let arch = g.meta.get("general.architecture").and_then(|w| w.text()).unwrap_or("").to_string();
    g.meta.contains_key("tokenizer.ggml.model")
        && !g.meta.contains_key(&format!("{arch}.pooling_type"))
        && !arch.contains("bert")
        && !arch.starts_with("t5")
}

/// Neues Modell aus einer GGUF-Datei: id aus dem Dateinamen, mmproj im selben Ordner
pub fn modell_aus_datei(pfad: &Path, vorhandene: &[Modell]) -> Modell {
    let stamm = pfad.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ohne_teil = regex::Regex::new(r"-00001-of-\d{5}$").unwrap().replace(&stamm, "").into_owned();
    let basis = ohne_teil.to_lowercase().replace([' ', '.'], "-");
    // gleicher Dateiname in zwei Ordnern: zweite id bekommt eine Nummer
    let frei = |id: &String| !vorhandene.iter().any(|m| m.id == *id);
    let id = std::iter::once(basis.clone()).chain((2..).map(|n| format!("{basis}-{n}"))).find(frei).unwrap_or(basis);
    let mmproj = pfad.parent().and_then(|o| {
        std::fs::read_dir(o)
            .ok()?
            .flatten()
            .map(|e| e.path())
            .find(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase().starts_with("mmproj")).unwrap_or(false))
    });
    let mut m = Modell {
        id,
        name: ohne_teil,
        datei: pfad.to_string_lossy().into_owned(),
        mmproj: mmproj.map(|p| p.to_string_lossy().into_owned()),
        kontext: std_kontext(),
        ..Modell::default()
    };
    if let Ok(a) = crate::plan::analysieren(&m)
        && a.kontext_max > 0
    {
        m.kontext = m.kontext.min(a.kontext_max);
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verschobene_ordner_werden_gefunden() {
        let da = std::env::temp_dir();
        let weg = da.join("gibt_es_nicht_llama_control");
        let finden = |eigener: &Path, ueblich: &Path| ordner_finden(&eigener.to_string_lossy(), ueblich.to_path_buf());
        assert_eq!(finden(Path::new(""), &weg), weg);
        assert_eq!(finden(&weg, &da), da);
        assert_eq!(finden(&da, &weg), da);
        // beide fehlen: bei der Wahl bleiben, sie ist das Ziel der Installation
        assert_eq!(finden(&weg, &weg.join("x")), weg);
    }

    #[test]
    fn json_schreiben_lesen_und_defekte_aufheben() {
        let ordner = std::env::temp_dir().join(format!("llama_control_test_{}", std::process::id()));
        let pfad = ordner.join("werte.json");
        assert_eq!(json_laden::<Vec<u32>>(&pfad), None);
        json_speichern(&pfad, &vec![1u32, 2]).unwrap();
        assert_eq!(json_laden::<Vec<u32>>(&pfad), Some(vec![1, 2]));

        std::fs::write(&pfad, "\0\0\0").unwrap();
        assert_eq!(json_laden::<Vec<u32>>(&pfad), None);
        assert!(unlesbare().iter().any(|m| m.contains("werte.json")));
        json_speichern(&pfad, &vec![3u32]).unwrap();
        assert_eq!(json_laden::<Vec<u32>>(&pfad), Some(vec![3]));
        assert!(ordner.join("werte.json.defekt").exists());
        assert_eq!(std::fs::read_dir(&ordner).unwrap().count(), 2, "Nebendatei blieb liegen");
        std::fs::remove_dir_all(&ordner).unwrap();
    }

    #[test]
    fn profilnamen() {
        assert!(profilname_gueltig("Standard 2"));
        assert!(!profilname_gueltig(" "));
        assert!(!profilname_gueltig(r"..\fremd"));
    }
}
