//! Modellanalyse (aus dem GGUF-Kopf), Engram-Fassungen, Speicherplan und Startbefehl.
//! Gilt fuer jedes Modell; die Werte kommen aus GGUF-Kopf, Messung und Profil.

use crate::gguf::{self, Gguf};
use crate::konfig::{self, Modell, Profil};
use crate::system;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const MIB: f64 = 1048576.0;
/// Treiber, Fragmentierung, CUDA-Graphs. Qwen4 am 05.12. real ~21,6 GB = Gewichte 19,1 + KV + Puffer + Bild;
/// die 1,6 GB aus qwen4.ps1 glichen nur zu klein angesetzte Gewichte aus.
pub const RESERVE_MIB: f64 = 512.0;

#[derive(Debug, Clone, Default)]
pub struct Analyse {
    pub architektur: String,
    pub dateien: Vec<PathBuf>,
    pub dicht_mib: f64,
    pub experten_mib: f64,
    pub ple_mib: f64,
    pub ple_typ: String,
    pub hat_mtp: bool,
    pub attn_schichten: u32,
    pub schichten: u32,
    pub kv_kib_q8_geschaetzt: f64,
    /// Sliding-Window-Schichten: KiB je Fenster-Token (q8_0) und Fenstergroesse
    pub kv_swa_kib_q8: f64,
    pub fenster: u32,
    pub kontext_max: u32,
    pub mmproj_mib: f64,
    pub haupt_typ: String,
    /// laut Chat-Template: kennt Werkzeugaufrufe / Denken (Reasoning)
    pub werkzeuge: bool,
    pub denken: bool,
}

impl Analyse {
    pub fn gewichte_mib(&self) -> f64 {
        self.dicht_mib + self.experten_mib
    }
    pub fn ist_moe(&self) -> bool {
        self.experten_mib > 0.0
    }
}

pub fn analysieren(modell: &Modell) -> Result<Analyse, String> {
    let g = Gguf::lesen(Path::new(&modell.datei))?;
    let mut a = Analyse { architektur: g.architektur(), dateien: g.dateien.clone(), ..Analyse::default() };
    let mut typ_zaehler: BTreeMap<u32, f64> = BTreeMap::new();
    let mut attn = std::collections::BTreeSet::new();
    for t in &g.tensoren {
        let mib = t.bytes as f64 / MIB;
        if gguf::ist_ple(&t.name) {
            a.ple_mib += mib;
            a.ple_typ = gguf::typ_name(t.typ).to_string();
        } else if gguf::ist_experte(&t.name) {
            a.experten_mib += mib;
            *typ_zaehler.entry(t.typ).or_default() += mib;
        } else {
            a.dicht_mib += mib;
            if t.name.starts_with("blk.") {
                *typ_zaehler.entry(t.typ).or_default() += mib;
            }
        }
        if t.name.ends_with(".attn_k.weight")
            && let Some(n) = t.name.split('.').nth(1).and_then(|s| s.parse::<u32>().ok())
        {
            attn.insert(n);
        }
    }
    if let Some((typ, _)) = typ_zaehler.iter().max_by(|a, b| a.1.total_cmp(b.1)) {
        a.haupt_typ = gguf::typ_name(*typ).to_string();
    }
    a.schichten = g.arch_zahl("block_count").unwrap_or(0.0) as u32;
    a.hat_mtp = g.arch_zahl("nextn_predict_layers").unwrap_or(0.0) > 0.0;
    a.kontext_max = g.arch_zahl("context_length").unwrap_or(0.0) as u32;
    if let Some(vorlage) = g.meta.get("tokenizer.chat_template").and_then(|w| w.text()) {
        a.werkzeuge = vorlage.contains("tools") || vorlage.contains("tool_call");
        a.denken = ["<think>", "reasoning_content", "enable_thinking", "<|channel|>"].iter().any(|s| vorlage.contains(s));
    }
    if attn.is_empty() {
        attn = (0..a.schichten).collect();
    }
    a.attn_schichten = attn.len() as u32;
    let koepfe = g.arch_zahl("attention.head_count").unwrap_or(1.0).max(1.0);
    let kv_koepfe = g.arch_zahl("attention.head_count_kv").unwrap_or(koepfe);
    let breite = g.arch_zahl("embedding_length").unwrap_or(4096.0);
    let k_len = g.arch_zahl("attention.key_length").unwrap_or(breite / koepfe);
    let v_len = g.arch_zahl("attention.value_length").unwrap_or(k_len);
    let k_swa = g.arch_zahl("attention.key_length_swa").unwrap_or(k_len);
    let v_swa = g.arch_zahl("attention.value_length_swa").unwrap_or(v_len);
    // Sliding Window: Muster je Schicht (1 = lokal) oder bei Gemma 3 fest 5 lokal : 1 global
    a.fenster = g.arch_zahl("attention.sliding_window").unwrap_or(0.0) as u32;
    let arch = a.architektur.clone();
    let muster: Option<Vec<bool>> = g.meta.get(&format!("{arch}.attention.sliding_window_pattern")).and_then(|w| match w {
        gguf::Wert::Liste(l) => Some(
            l.iter()
                .map(|x| match x {
                    gguf::Wert::Bool(b) => *b,
                    other => other.zahl().unwrap_or(0.0) != 0.0,
                })
                .collect(),
        ),
        _ => None,
    });
    let ist_lokal = |n: u32| -> bool {
        if a.fenster == 0 {
            return false;
        }
        match &muster {
            Some(m) => m.get(n as usize).copied().unwrap_or(false),
            None if arch.starts_with("gemma3") => n % 6 != 5,
            None => false,
        }
    };
    // Schleifen-Modelle (Inkling): Schichten [start, end) laufen count-mal
    let schleife = (
        g.arch_zahl("loop.start").unwrap_or(0.0) as u32,
        g.arch_zahl("loop.end").unwrap_or(0.0) as u32,
        g.arch_zahl("loop.count").unwrap_or(1.0).max(1.0),
    );
    // q8_0: 34 Byte je 32 Werte
    let (mut global, mut lokal) = (0.0, 0.0);
    for &n in &attn {
        let mal = if n >= schleife.0 && n < schleife.1 { schleife.2 } else { 1.0 };
        if ist_lokal(n) {
            lokal += mal * kv_koepfe * (k_swa + v_swa) * 34.0 / 32.0;
        } else {
            global += mal * kv_koepfe * (k_len + v_len) * 34.0 / 32.0;
        }
    }
    a.kv_kib_q8_geschaetzt = global / 1024.0;
    a.kv_swa_kib_q8 = lokal / 1024.0;
    if let Some(m) = &modell.mmproj {
        a.mmproj_mib = std::fs::metadata(m).map(|x| x.len() as f64 / MIB).unwrap_or(0.0);
    }
    Ok(a)
}

/// Faktor gegenueber q8_0 fuer den KV-Cache
pub fn kv_faktor(kv: &str) -> f64 {
    match kv {
        "f16" => 2.0 / (34.0 / 32.0),
        "q4_0" => (18.0 / 32.0) / (34.0 / 32.0),
        _ => 1.0,
    }
}

// ---------------------------------------------------------------- Messwerte

/// Werte aus dem llama-server-Protokoll des letzten Starts je Modell
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Messung {
    pub kontext: u32,
    pub kv: String,
    pub ubatch: i32,
    /// KV-Cache; bei alten Messungen (ohne rs_mib) samt Zustandspuffer
    pub kv_mib: f64,
    /// Zustandspuffer der rekurrenten Schichten (RS): haengt nicht von der Kontextlaenge ab
    pub rs_mib: Option<f64>,
    pub rechen_mib: f64,
    pub gpu_modell_mib: f64,
    pub gpu_gesamt_mib: f64,
    pub datum: String,
}

impl Messung {
    /// (KiB je Token bei q8_0, fester Anteil in MiB) fuer die globalen Schichten; der Fensteranteil ist abgezogen
    pub fn kv_anteile(&self, a: &Analyse) -> Option<(f64, f64)> {
        if self.kontext == 0 || self.kv_mib <= 0.0 {
            return None;
        }
        let faktor = kv_faktor(&self.kv);
        let kontext = self.kontext as f64;
        let kv = (self.kv_mib - swa_mib(a, self.kontext, self.ubatch) * faktor).max(0.0);
        let (kv, fest) = match self.rs_mib {
            Some(rs) => (kv, rs),
            // Alte Messung eines Modells mit rekurrenten Schichten: was ueber die Schaetzung aus dem GGUF
            // hinausgeht, ist deren Zustandspuffer
            None if a.attn_schichten < a.schichten && a.kv_kib_q8_geschaetzt > 0.0 => {
                let geschaetzt = a.kv_kib_q8_geschaetzt * faktor * kontext / 1024.0;
                (kv.min(geschaetzt), (kv - geschaetzt).max(0.0))
            }
            None => (kv, 0.0),
        };
        Some((kv * 1024.0 / kontext / faktor, fest))
    }
}

/// fester KV-Anteil der Sliding-Window-Schichten (q8_0, MiB)
pub fn swa_mib(a: &Analyse, kontext: u32, ubatch: i32) -> f64 {
    if a.fenster == 0 || a.kv_swa_kib_q8 <= 0.0 {
        return 0.0;
    }
    let token = (a.fenster as f64 + ubatch.max(1) as f64).min(kontext as f64);
    a.kv_swa_kib_q8 * token / 1024.0
}

pub fn messungen_laden() -> BTreeMap<String, Messung> {
    konfig::json_laden(&konfig::daten_pfad("messwerte.json")).unwrap_or_default()
}

pub fn messung_speichern(modell_id: &str, m: Messung) {
    let mut alle = messungen_laden();
    alle.insert(modell_id.to_string(), m);
    let _ = konfig::json_speichern(&konfig::daten_pfad("messwerte.json"), &alle);
}

/// Puffergroessen in MiB, nur GPU
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Puffer {
    pub modell: f64,
    pub kv: f64,
    pub rs: f64,
    pub rechen: f64,
}

/// Puffergroessen aus dem Startprotokoll
pub fn protokoll_auswerten(text: &str) -> Option<Puffer> {
    let re = regex::Regex::new(r"(?i)(CUDA\d+)[^\n]*?\b(model|KV|compute|RS)\b[^\n]*?buffer size\s*=\s*([\d.]+)\s*MiB").ok()?;
    let mut p = Puffer::default();
    let mut treffer = false;
    for c in re.captures_iter(text) {
        let wert: f64 = c[3].parse().unwrap_or(0.0);
        treffer = true;
        match c[2].to_lowercase().as_str() {
            "model" => p.modell += wert,
            "kv" => p.kv += wert,
            "rs" => p.rs += wert,
            _ => p.rechen += wert,
        }
    }
    treffer.then_some(p)
}

// ---------------------------------------------------------------- Engram

#[derive(Debug, Clone, PartialEq)]
pub struct EngramFassung {
    /// "eingebaut" oder Dateipfad
    pub schluessel: String,
    pub typ: String,
    pub mib: f64,
    pub pfad: Option<PathBuf>,
}

impl EngramFassung {
    pub fn titel(&self) -> String {
        match &self.pfad {
            None => format!("{} (im Modell)", self.typ),
            Some(p) => format!("{} · {}", self.typ, p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
        }
    }
}

/// KLD laut Unsloth (Qwen4, gemessen mit UD-Q4_K_XL) – nur als Anhaltspunkt
pub fn engram_kld(typ: &str) -> Option<f64> {
    match typ {
        "IQ4_NL" => Some(0.0375),
        "Q5_1" => Some(0.0358),
        "Q8_0" => Some(0.0352),
        "BF16" | "F16" => Some(0.0352),
        _ => None,
    }
}

pub fn engram_fassungen(modell: &Modell, a: &Analyse) -> Vec<EngramFassung> {
    let mut liste = Vec::new();
    if a.ple_mib > 0.0 {
        liste.push(EngramFassung { schluessel: "eingebaut".into(), typ: a.ple_typ.clone(), mib: a.ple_mib, pfad: None });
    }
    let Some(ordner) = Path::new(&modell.datei).parent() else { return liste };
    let mut kandidaten = Vec::new();
    for o in [ordner.to_path_buf(), ordner.join("engram")] {
        for e in std::fs::read_dir(&o).into_iter().flatten().flatten() {
            let p = e.path();
            let name = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
            if name.ends_with(".gguf_file") || (name.contains("engram") && name.ends_with(".gguf")) {
                kandidaten.push(p);
            }
        }
    }
    // zusaetzlich in modelle.json genannte Engram-Dateien (z. B. aus einem anderen Modellordner)
    for extra in &modell.engram_dateien {
        let p = PathBuf::from(extra);
        if p.exists() && !kandidaten.contains(&p) {
            kandidaten.push(p);
        }
    }
    for p in kandidaten {
        if a.dateien.iter().any(|d| d == &p) {
            continue;
        }
        if let Ok(g) = Gguf::einzeln(&p)
            && g.ist_nur_ple()
        {
            let t = &g.tensoren[0];
            liste.push(EngramFassung {
                schluessel: p.to_string_lossy().into_owned(),
                typ: gguf::typ_name(t.typ).to_string(),
                mib: t.bytes as f64 / MIB,
                pfad: Some(p),
            });
        }
    }
    liste
}

pub fn engram_waehlen<'a>(liste: &'a [EngramFassung], wunsch: &str) -> Option<&'a EngramFassung> {
    if liste.is_empty() {
        return None;
    }
    if wunsch == "auto" {
        // genaueste Fassung = groesste Datei
        return liste.iter().max_by(|a, b| a.mib.total_cmp(&b.mib));
    }
    liste.iter().find(|f| f.schluessel == wunsch).or_else(|| liste.first())
}

// ---------------------------------------------------------------- Plan

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Ampel {
    #[default]
    Gruen,
    Gelb,
    Rot,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Teil {
    Dicht,
    Experten,
    Cache,
    Kv,
    Rechen,
    Bild,
    Reserve,
    Engram,
}

impl Teil {
    pub fn name(self) -> &'static str {
        match self {
            Teil::Dicht => "Gewichte",
            Teil::Experten => "Experten",
            Teil::Cache => "Experten-Cache",
            Teil::Kv => "Kontext (KV)",
            Teil::Rechen => "Rechenpuffer",
            Teil::Bild => "Bildteil",
            Teil::Reserve => "Reserve",
            Teil::Engram => "Engram",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Plan {
    pub modus: String,
    pub gpu: Vec<(Teil, f64)>,
    pub ram: Vec<(Teil, f64)>,
    pub ssd: Vec<(Teil, f64)>,
    pub gpu_frei: f64,
    pub gpu_gesamt: f64,
    pub ram_frei: f64,
    pub ram_gesamt: f64,
    pub cache_mib: f64,
    pub mtp_an: bool,
    pub bild_an: bool,
    pub bild_gpu: bool,
    pub engram: Option<EngramFassung>,
    pub kv_kib: f64,
    pub kv_quelle: &'static str,
    pub rechen_quelle: &'static str,
    /// laengster Kontext, mit dem das Modell zurzeit ganz auf die GPU passt; 0 = gar nicht
    pub kontext_gpu: u32,
    /// was dafuer beim gewuenschten Kontext fehlt (MiB)
    pub fehlt_gpu: f64,
    pub hinweise: Vec<String>,
}

impl Plan {
    pub fn summe(teile: &[(Teil, f64)]) -> f64 {
        teile.iter().map(|t| t.1).sum()
    }
    pub fn gpu_bedarf(&self) -> f64 {
        Self::summe(&self.gpu)
    }
    pub fn ram_bedarf(&self) -> f64 {
        Self::summe(&self.ram)
    }
    pub fn ampel(&self) -> Ampel {
        let g = self.gpu_bedarf();
        let r = self.ram_bedarf();
        // eingeblendete Experten (mmap) darf Windows verdraengen: nur "knapp", nie "passt nicht"
        let weich: f64 = self.ram.iter().filter(|t| t.0 == Teil::Experten).map(|t| t.1).sum();
        let hart = r - weich;
        if g > self.gpu_frei * 1.03 || hart > self.ram_frei * 1.05 {
            Ampel::Rot
        } else if g > self.gpu_frei || r > self.ram_frei * 0.9 {
            Ampel::Gelb
        } else {
            Ampel::Gruen
        }
    }
}

pub struct Umgebung {
    pub gpu_frei: f64,
    pub gpu_gesamt: f64,
    pub ram_frei: f64,
    pub ram_gesamt: f64,
}

impl Umgebung {
    /// Speicherlage in diesem Augenblick
    pub fn jetzt() -> Umgebung {
        let gpu = system::gpu();
        let (ram_gesamt, ram_frei) = system::ram_mib();
        Umgebung {
            gpu_frei: gpu.as_ref().map_or(0.0, |g| g.frei),
            gpu_gesamt: gpu.as_ref().map_or(0.0, |g| g.gesamt),
            ram_frei,
            ram_gesamt,
        }
    }
}

pub fn planen(modell: &Modell, a: &Analyse, p: &Profil, engramme: &[EngramFassung], messung: Option<&Messung>, u: &Umgebung) -> Plan {
    let mut plan =
        Plan { gpu_frei: u.gpu_frei, gpu_gesamt: u.gpu_gesamt, ram_frei: u.ram_frei, ram_gesamt: u.ram_gesamt, ..Plan::default() };
    // KV je Token: Messung > Eintrag in modelle.json > Schaetzung aus dem GGUF
    let ((kib_q8, kv_fest), quelle) = if let Some(k) = messung.and_then(|m| m.kv_anteile(a)) {
        (k, "gemessen")
    } else if let Some(k) = modell.kv_kib_je_token {
        ((k, 0.0), "modelle.json")
    } else {
        ((a.kv_kib_q8_geschaetzt, 0.0), "geschätzt")
    };
    plan.kv_kib = kib_q8 * kv_faktor(&p.kv);
    plan.kv_quelle = quelle;
    let kv_kontext = p.kontext as f64 * plan.kv_kib / 1024.0;
    let kv = kv_kontext + kv_fest + swa_mib(a, p.kontext, p.parameter.ubatch) * kv_faktor(&p.kv);
    let ub = p.parameter.ubatch.max(64) as f64;
    let rechen = match messung {
        Some(m) if m.rechen_mib > 0.0 && m.ubatch > 0 => {
            plan.rechen_quelle = "gemessen";
            m.rechen_mib * ub / m.ubatch as f64
        }
        _ => {
            plan.rechen_quelle = "geschätzt";
            (950.0 * ub / 2048.0).max(250.0)
        }
    };
    plan.bild_an = !p.ohne_bild && a.mmproj_mib > 0.0;
    let bild = if plan.bild_an { a.mmproj_mib } else { 0.0 };

    let mut rechen = rechen;
    let mut reserve = RESERVE_MIB;
    // Gibt es eine Messung, bei der alles auf der GPU lag, gilt deren Gesamtsumme (auf den Kontext
    // hochgerechnet). Das Protokoll listet MTP-Puffer doppelt; der Rest wird zur Reserve.
    let gemessen_voll = messung
        .filter(|m| m.gpu_modell_mib >= 0.9 * a.gewichte_mib() && m.gpu_gesamt_mib > 0.0)
        .map(|m| m.gpu_gesamt_mib + (p.kontext as f64 - m.kontext as f64) * plan.kv_kib / 1024.0);
    if let Some(g) = gemessen_voll {
        let rest = g - (a.gewichte_mib() + kv + rechen);
        if rest >= 0.0 {
            reserve = rest;
        } else {
            rechen = (rechen + rest).max(0.0);
            reserve = 0.0;
        }
        plan.rechen_quelle = "aus Gesamtmessung";
    }
    let voll = a.gewichte_mib() + kv + rechen + reserve;
    plan.fehlt_gpu = (voll - u.gpu_frei).max(0.0);
    // wie viel Kontext ganz auf die GPU passt, wenn alles andere bleibt (der Bildteil darf auf die CPU)
    if plan.kv_kib > 0.0 {
        let token = (u.gpu_frei - (voll - kv_kontext)) * 1024.0 / plan.kv_kib;
        let grenze = if a.kontext_max > 0 { a.kontext_max } else { u32::MAX };
        plan.kontext_gpu = ((token.max(0.0) as u64).min(grenze as u64) / 1024 * 1024) as u32;
    }
    let modus = match p.modus.as_str() {
        "gpu" => "gpu",
        "cache" if a.ist_moe() => "cache",
        "cache" => "gpu",
        _ => {
            let bild_gpu = if p.bild_ort == "cpu" { 0.0 } else { bild };
            // lieber den Bildteil auf die CPU als in den (viel langsameren) Experten-Cache
            if voll + bild_gpu <= u.gpu_frei || voll <= u.gpu_frei || !a.ist_moe() { "gpu" } else { "cache" }
        }
    };
    plan.modus = modus.into();
    plan.bild_gpu = plan.bild_an
        && match p.bild_ort.as_str() {
            "gpu" => true,
            "cpu" => false,
            _ => modus == "gpu" && (p.modus != "auto" || voll + bild <= u.gpu_frei),
        };
    plan.mtp_an = a.hat_mtp
        && match p.mtp.as_str() {
            "an" => true,
            "aus" => false,
            _ => modus == "gpu",
        };

    if modus == "gpu" {
        plan.gpu.push((Teil::Dicht, a.dicht_mib));
        if a.ist_moe() {
            plan.gpu.push((Teil::Experten, a.experten_mib));
        }
        if !a.ist_moe() && voll > u.gpu_frei {
            plan.hinweise
                .push("Das Modell passt nicht ganz in den freien Grafikspeicher. Kontext verkleinern oder GPU-Layer senken.".into());
        }
    } else {
        let mut fest = a.dicht_mib + kv + rechen + reserve.max(RESERVE_MIB);
        if plan.bild_gpu {
            fest += bild;
        }
        let mut cache = if p.cache_mib > 0 { p.cache_mib as f64 } else { (u.gpu_frei - fest).min(a.experten_mib) };
        if cache < 2000.0 {
            plan.hinweise.push(format!(
                "Nur {} GB Grafikspeicher frei: der Experten-Cache wird sehr klein, das Modell wird langsam.",
                system::gb(u.gpu_frei)
            ));
            cache = 2000.0;
        }
        plan.cache_mib = cache.floor();
        plan.gpu.push((Teil::Dicht, a.dicht_mib));
        plan.gpu.push((Teil::Cache, plan.cache_mib));
        plan.ram.push((Teil::Experten, a.experten_mib));
        if a.experten_mib > u.ram_frei {
            plan.hinweise.push(format!(
                "Die Experten ({} GB) passen nicht in den freien RAM ({} GB) und werden teils von der SSD nachgelesen. Das wird langsam.",
                system::gb(a.experten_mib),
                system::gb(u.ram_frei)
            ));
        }
    }
    plan.gpu.push((Teil::Kv, kv));
    plan.gpu.push((Teil::Rechen, rechen));
    if plan.bild_an {
        if plan.bild_gpu {
            plan.gpu.push((Teil::Bild, bild));
        } else {
            plan.ram.push((Teil::Bild, bild));
        }
    }
    plan.gpu.push((Teil::Reserve, if modus == "gpu" { reserve } else { reserve.max(RESERVE_MIB) }));

    plan.engram = engram_waehlen(engramme, &p.engram).cloned();
    if let Some(e) = &plan.engram {
        if p.engram_ablage == "ram" {
            plan.ram.push((Teil::Engram, e.mib));
        } else {
            plan.ssd.push((Teil::Engram, e.mib));
        }
    }
    if p.kontext > a.kontext_max && a.kontext_max > 0 {
        plan.hinweise.push(format!("Kontext über dem Trainingswert des Modells ({}).", a.kontext_max));
    }
    plan
}

/// Argumente fuer llama-server (ohne den Programmnamen)
pub fn argumente(modell: &Modell, a: &Analyse, p: &Profil, plan: &Plan) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    let mut add = |teile: &[&str]| v.extend(teile.iter().map(|s| s.to_string()));
    let pa = &p.parameter;
    add(&["-m", &modell.datei]);
    if let Some(e) = &plan.engram {
        if let Some(pfad) = &e.pfad {
            add(&["--ple", &pfad.to_string_lossy()]);
        }
        add(&["--lazy-mode", if p.engram_ablage == "ram" { "off" } else { "on" }]);
        add(&["-ot", "per_layer_token_embd=CPU"]);
    }
    // Ganz auf der GPU: ohne mmap laden, sonst bleibt die Modelldatei im RAM eingeblendet.
    // Im Cache-Modus liegen die Experten bewusst eingeblendet im RAM (mmap).
    let lade = if plan.modus == "cache" || pa.ngl < 999 { "mmap" } else { "none" };
    add(&["--load-mode", lade]);
    let cram = p.cache_ram_mib.to_string();
    add(&["--cache-ram", &cram, "-lv", "4"]);
    let ngl = pa.ngl.to_string();
    let ctx = p.kontext.to_string();
    let b = pa.batch.to_string();
    let ub = pa.ubatch.to_string();
    let t = pa.threads.to_string();
    let tb = pa.threads_batch.to_string();
    let port = p.port.to_string();
    add(&["-ngl", &ngl, "--fit", "off", "-np", "1", "-fa", &pa.flash]);
    add(&["-ctk", &p.kv, "-ctv", &p.kv, "-c", &ctx, "-b", &b, "-ub", &ub, "-t", &t, "-tb", &tb]);
    add(&["--host", "127.0.0.1", "--port", &port, "--alias", &modell.id, "--jinja", "--metrics"]);
    if plan.modus == "cache" {
        let cache = format!("{}", plan.cache_mib as u64);
        // faellt fast alles in den Cache, soll jeder Fehlgriff ihn fuellen (Anteil 0)
        let anteil = if plan.cache_mib >= 0.9 * a.experten_mib { 0.0 } else { p.cpu_share };
        let share = format!("{anteil:.2}");
        add(&["-cmoe", "--moe-cache-mib", &cache, "--moe-cache-cpu-share", &share]);
    }
    if plan.bild_an
        && let Some(m) = &modell.mmproj
    {
        add(&["--mmproj", m]);
        if !plan.bild_gpu {
            add(&["--no-mmproj-offload"]);
        }
    }
    if plan.mtp_an {
        let n = p.mtp_n.max(1).to_string();
        add(&["--spec-type", "draft-mtp", "--spec-draft-n-max", &n]);
    }
    let zahl = |x: f32| format!("{x}");
    if p.denken {
        let (temp, top_p, top_k, min_p) = (zahl(pa.temp), zahl(pa.top_p), pa.top_k.to_string(), zahl(pa.min_p));
        add(&["--temp", &temp, "--top-p", &top_p, "--top-k", &top_k, "--min-p", &min_p]);
        let (rep, pres, freq) = (zahl(pa.repeat_penalty), zahl(pa.presence_penalty), zahl(pa.frequency_penalty));
        add(&["--repeat-penalty", &rep, "--presence-penalty", &pres, "--frequency-penalty", &freq]);
    } else {
        let s = &p.ohne_denken;
        let (temp, top_p, top_k, min_p, pres) = (zahl(s.temp), zahl(s.top_p), s.top_k.to_string(), zahl(s.min_p), zahl(s.presence_penalty));
        add(&["--reasoning", "off", "--temp", &temp, "--top-p", &top_p, "--top-k", &top_k, "--min-p", &min_p]);
        add(&["--presence-penalty", &pres]);
    }
    let seed = pa.seed.to_string();
    let n = pa.n_predict.to_string();
    add(&["--seed", &seed, "-n", &n]);
    v.extend(p.extra.split_whitespace().map(str::to_string));
    v
}

pub fn befehl_text(server: &Path, args: &[String]) -> String {
    let mut s = format!("\"{}\"", server.display());
    for a in args {
        if a.contains(' ') {
            s.push_str(&format!(" \"{a}\""));
        } else {
            s.push(' ');
            s.push_str(a);
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    /// wie Qwen4: 11 von 41 Schichten mit KV-Cache, MoE
    fn analyse() -> Analyse {
        Analyse {
            dicht_mib: 2_300.0,
            experten_mib: 17_200.0,
            attn_schichten: 11,
            schichten: 41,
            kv_kib_q8_geschaetzt: 11.7,
            kontext_max: 1_048_576,
            ..Default::default()
        }
    }

    fn rechnen(kontext: u32, gpu_frei: f64, m: &Messung) -> Plan {
        let u = Umgebung { gpu_frei, gpu_gesamt: 24_576.0, ram_frei: 25_000.0, ram_gesamt: 32_700.0 };
        let p = Profil { kontext, ..Default::default() };
        planen(&Modell::default(), &analyse(), &p, &[], Some(m), &u)
    }

    fn kv(p: &Plan) -> f64 {
        p.gpu.iter().find(|t| t.0 == Teil::Kv).unwrap().1
    }

    fn alt() -> Messung {
        Messung { kontext: 65_536, kv: "q8_0".into(), ubatch: 2048, kv_mib: 913.0, rechen_mib: 675.0, ..Default::default() }
    }

    #[test]
    fn fester_puffer_waechst_nicht_mit_dem_kontext() {
        let neu = Messung { kv_mib: 749.0, rs_mib: Some(164.0), ..alt() };
        for m in [alt(), neu] {
            // beim gemessenen Kontext kommt genau die Messung heraus
            assert!((kv(&rechnen(65_536, 24_000.0, &m)) - 913.0).abs() < 1.0);
            // viermal so viel Kontext: nur der KV-Cache vervierfacht sich
            assert!((kv(&rechnen(262_144, 24_500.0, &m)) - (4.0 * 749.0 + 164.0)).abs() < 5.0);
            assert!((kv(&rechnen(8_192, 24_000.0, &m)) - (749.0 / 8.0 + 164.0)).abs() < 5.0);
        }
    }

    #[test]
    fn genannter_kontext_passt_wirklich_ganz_auf_die_gpu() {
        for frei in [21_500.0, 22_500.0, 23_500.0] {
            let k = rechnen(65_536, frei, &alt()).kontext_gpu;
            assert!(k >= 2048, "{frei}: {k}");
            assert_eq!(rechnen(k, frei, &alt()).modus, "gpu", "{k} muss passen");
            assert_eq!(rechnen(k + 2048, frei, &alt()).modus, "cache", "{k} + 2048 darf nicht mehr passen");
        }
        let p = rechnen(65_536, 18_000.0, &alt());
        assert_eq!((p.modus.as_str(), p.kontext_gpu), ("cache", 0));
        assert!(p.fehlt_gpu > 2_500.0);
    }

    #[test]
    fn protokoll_trennt_kv_und_zustand() {
        let t = "load_tensors: CUDA0 model buffer size = 19000.00 MiB\nx: CUDA0 KV buffer size = 748.00 MiB\n\
                 y: CUDA0 RS buffer size = 164.00 MiB\nz: CUDA0 compute buffer size = 674.50 MiB\nCPU KV buffer size = 9.00 MiB";
        assert_eq!(protokoll_auswerten(t), Some(Puffer { modell: 19000.0, kv: 748.0, rs: 164.0, rechen: 674.5 }));
        assert_eq!(protokoll_auswerten("nichts"), None);
    }
}
