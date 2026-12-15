//! Was der GGUF-Kopf ueber ein Modell verraet: Gewichte, Experten, Kontext, Bedarf des KV-Cache,
//! Engram-Tabellen und Faehigkeiten. Gilt fuer jedes Modell, nichts ist auf eines zugeschnitten.

use crate::gguf::{Gguf, Wert, typ_name};
use crate::konfig::Modell;
use crate::speicher::{self, MIB};
use crate::{system, threads};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

#[derive(Debug, Clone, Default)]
pub struct Analyse {
    pub architektur: String,
    /// Quantisierung, die den groessten Teil des Modells ausmacht
    pub haupt_typ: String,
    pub dateien: Vec<PathBuf>,
    /// Gewichte ausser Experten und Engram
    pub dicht_mib: f64,
    pub experten_mib: f64,
    /// eingebaute Engram-Tabelle
    pub ple_mib: f64,
    pub ple_typ: String,
    /// die eingebaute und alle Engram-Dateien neben dem Modell
    pub engramme: Vec<EngramFassung>,
    /// Bildteil (mmproj)
    pub mmproj_mib: f64,
    pub hat_mtp: bool,
    pub schichten: u32,
    /// Schichten mit KV-Cache; die uebrigen sind rekurrent
    pub attn_schichten: u32,
    pub kontext_max: u32,
    /// KV-Cache: geschaetzte KiB je Token bei q8_0
    pub kv_kib_q8: f64,
    /// dasselbe fuer Schichten, die nur ein Fenster von `fenster` Token sehen (Sliding Window)
    pub kv_swa_kib_q8: f64,
    pub fenster: u32,
    /// laut Chat-Template
    pub faehigkeiten: Faehigkeiten,
}

impl Analyse {
    /// Liest den Kopf der Modelldateien (unter 0,1 s)
    pub fn lesen(modell: &Modell) -> Result<Analyse, String> {
        let g = Gguf::lesen(Path::new(&modell.datei))?;
        let ganz = |name: &str| g.arch_zahl(name).unwrap_or(0.0) as u32;
        let mut a = Analyse {
            architektur: g.architektur().to_string(),
            dateien: g.dateien.clone(),
            schichten: ganz("block_count"),
            kontext_max: ganz("context_length"),
            fenster: ganz("attention.sliding_window"),
            hat_mtp: ganz("nextn_predict_layers") > 0,
            mmproj_mib: modell.mmproj.as_ref().map_or(0.0, |m| speicher::von_datei(Path::new(m))),
            faehigkeiten: Faehigkeiten::aus_vorlage(g.meta.get("tokenizer.chat_template").and_then(Wert::text).unwrap_or("")),
            ..Analyse::default()
        };
        a.gewichte_zaehlen(&g);
        a.kv_schaetzen(&g);
        a.engramme = engramme_finden(modell, &a);
        Ok(a)
    }

    pub fn gewichte_mib(&self) -> f64 {
        self.dicht_mib + self.experten_mib
    }

    pub fn ist_moe(&self) -> bool {
        self.experten_mib > 0.0
    }

    fn gewichte_zaehlen(&mut self, g: &Gguf) {
        let mut je_typ: BTreeMap<u32, f64> = BTreeMap::new();
        for t in &g.tensoren {
            let mib = t.bytes as f64 / MIB;
            if t.ist_engram() {
                self.ple_mib += mib;
                self.ple_typ = typ_name(t.typ).to_string();
                continue;
            }
            if t.ist_experte() {
                self.experten_mib += mib;
            } else {
                self.dicht_mib += mib;
            }
            if t.ist_experte() || t.name.starts_with("blk.") {
                *je_typ.entry(t.typ).or_default() += mib;
            }
        }
        if let Some((typ, _)) = je_typ.iter().max_by(|a, b| a.1.total_cmp(b.1)) {
            self.haupt_typ = typ_name(*typ).to_string();
        }
    }

    /// KV-Cache je Token: Koepfe mal Laenge von Schluessel und Wert, ueber alle Schichten mit Attention
    fn kv_schaetzen(&mut self, g: &Gguf) {
        let zahl = |name: &str| g.arch_zahl(name);
        let mut attn: BTreeSet<u32> = g
            .tensoren
            .iter()
            .filter(|t| t.name.ends_with(".attn_k.weight"))
            .filter_map(|t| t.name.split('.').nth(1)?.parse().ok())
            .collect();
        if attn.is_empty() {
            attn = (0..self.schichten).collect();
        }
        self.attn_schichten = attn.len() as u32;

        let koepfe = zahl("attention.head_count").unwrap_or(1.0).max(1.0);
        let kv_koepfe = zahl("attention.head_count_kv").unwrap_or(koepfe);
        let breite = zahl("embedding_length").unwrap_or(4096.0);
        let k = zahl("attention.key_length").unwrap_or(breite / koepfe);
        let v = zahl("attention.value_length").unwrap_or(k);
        let k_fenster = zahl("attention.key_length_swa").unwrap_or(k);
        let v_fenster = zahl("attention.value_length_swa").unwrap_or(v);
        // Schleifen-Modelle (Inkling): Schichten [start, ende) laufen mehrmals
        let schleife = zahl("loop.start").unwrap_or(0.0) as u32..zahl("loop.end").unwrap_or(0.0) as u32;
        let durchlaeufe = zahl("loop.count").unwrap_or(1.0).max(1.0);

        // q8_0: 34 Byte je 32 Werte
        let (mut global, mut lokal) = (0.0, 0.0);
        for &n in &attn {
            let mal = if schleife.contains(&n) { durchlaeufe } else { 1.0 };
            if self.sieht_nur_fenster(g, n) {
                lokal += mal * kv_koepfe * (k_fenster + v_fenster) * 34.0 / 32.0;
            } else {
                global += mal * kv_koepfe * (k + v) * 34.0 / 32.0;
            }
        }
        self.kv_kib_q8 = global / 1024.0;
        self.kv_swa_kib_q8 = lokal / 1024.0;
    }

    /// Sliding Window: Muster je Schicht (1 = lokal) oder bei Gemma 3 fest 5 lokal : 1 global
    fn sieht_nur_fenster(&self, g: &Gguf, schicht: u32) -> bool {
        if self.fenster == 0 {
            return false;
        }
        match g.arch_wert("attention.sliding_window_pattern") {
            Some(Wert::Liste(muster)) => muster.get(schicht as usize).is_some_and(Wert::ja),
            _ => self.architektur.starts_with("gemma3") && schicht % 6 != 5,
        }
    }
}

// ---------------------------------------------------------------- Engram

/// Eine Fassung der Engram-Tabelle: im Modell oder als eigene Datei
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

    /// KLD laut Unsloth (Qwen4, gemessen mit UD-Q4_K_XL) – nur als Anhaltspunkt
    pub fn kld(&self) -> Option<f64> {
        match self.typ.as_str() {
            "IQ4_NL" => Some(0.0375),
            "Q5_1" => Some(0.0358),
            "Q8_0" | "BF16" | "F16" => Some(0.0352),
            _ => None,
        }
    }
}

/// Die eingebaute Tabelle und Dateien im Modellordner, in `engram` darunter und aus modelle.json
fn engramme_finden(modell: &Modell, a: &Analyse) -> Vec<EngramFassung> {
    let mut liste = Vec::new();
    if a.ple_mib > 0.0 {
        liste.push(EngramFassung { schluessel: "eingebaut".into(), typ: a.ple_typ.clone(), mib: a.ple_mib, pfad: None });
    }
    let ordner = Path::new(&modell.datei).parent().unwrap_or(Path::new("."));
    let mut kandidaten: Vec<PathBuf> =
        [ordner.to_path_buf(), ordner.join("engram")].iter().flat_map(|o| system::dateien_in(o)).filter(|p| heisst_engram(p)).collect();
    for p in modell.engram_dateien.iter().map(PathBuf::from) {
        if p.exists() && !kandidaten.contains(&p) {
            kandidaten.push(p);
        }
    }
    for p in kandidaten.into_iter().filter(|p| !a.dateien.contains(p)) {
        let Ok(g) = Gguf::einzeln(&p) else { continue };
        if let [t] = &g.tensoren[..]
            && t.ist_engram()
        {
            liste.push(EngramFassung {
                schluessel: p.to_string_lossy().into_owned(),
                typ: typ_name(t.typ).to_string(),
                mib: t.bytes as f64 / MIB,
                pfad: Some(p),
            });
        }
    }
    liste
}

fn heisst_engram(pfad: &Path) -> bool {
    let name = system::name_klein(pfad);
    name.ends_with(".gguf_file") || (name.contains("engram") && name.ends_with(".gguf"))
}

/// Die gewuenschte Fassung: "auto" nimmt die genaueste, also die groesste
pub fn engram_waehlen<'a>(liste: &'a [EngramFassung], wunsch: &str) -> Option<&'a EngramFassung> {
    if wunsch == "auto" {
        return liste.iter().max_by(|a, b| a.mib.total_cmp(&b.mib));
    }
    liste.iter().find(|f| f.schluessel == wunsch).or(liste.first())
}

// ---------------------------------------------------------------- Faehigkeiten

/// Was ein Modell ausser Text kann
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Faehigkeiten {
    /// Werkzeugaufrufe (Tools)
    pub werkzeuge: bool,
    /// Denken vor der Antwort (Reasoning)
    pub denken: bool,
}

impl Faehigkeiten {
    fn aus_vorlage(vorlage: &str) -> Faehigkeiten {
        let nennt = |woerter: &[&str]| woerter.iter().any(|w| vorlage.contains(w));
        Faehigkeiten {
            werkzeuge: nennt(&["tools", "tool_call"]),
            denken: nennt(&["<think>", "reasoning_content", "enable_thinking", "<|channel|>"]),
        }
    }
}

/// je Modell-id aus der GGUF, einmal gelesen
static GELESEN: LazyLock<Mutex<HashMap<String, Faehigkeiten>>> = LazyLock::new(Default::default);

/// Faehigkeiten eines Modells: Angaben in modelle.json gehen vor dem Chat-Template der GGUF
pub fn faehigkeiten(m: &Modell) -> Faehigkeiten {
    let gguf = faehigkeiten_gguf(&m.id).unwrap_or_else(|| match Analyse::lesen(m) {
        Ok(a) => {
            threads::sperren(&GELESEN).insert(m.id.clone(), a.faehigkeiten);
            a.faehigkeiten
        }
        // nicht merken: nach dem Download neu lesen
        Err(_) => Faehigkeiten::default(),
    });
    Faehigkeiten { werkzeuge: m.werkzeuge.unwrap_or(gguf.werkzeuge), denken: m.denken.unwrap_or(gguf.denken) }
}

/// Was die GGUF sagt, nur aus dem Zwischenspeicher (fuer das Fenster)
pub fn faehigkeiten_gguf(id: &str) -> Option<Faehigkeiten> {
    threads::sperren(&GELESEN).get(id).copied()
}

pub fn faehigkeiten_vergessen() {
    threads::sperren(&GELESEN).clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engram_wahl() {
        let f = |schluessel: &str, mib| EngramFassung { schluessel: schluessel.into(), typ: String::new(), mib, pfad: None };
        let liste = [f("eingebaut", 1.0), f("b", 3.0), f("c", 2.0)];
        let wahl = |wunsch: &str| engram_waehlen(&liste, wunsch).map(|e| e.schluessel.as_str());
        assert_eq!((wahl("auto"), wahl("c")), (Some("b"), Some("c")));
        assert_eq!(wahl("geloescht"), Some("eingebaut"), "Datei weg: die erste nehmen");
        assert_eq!(engram_waehlen(&[], "auto"), None);
    }

    #[test]
    fn faehigkeiten_aus_der_vorlage() {
        let f = |vorlage| Faehigkeiten::aus_vorlage(vorlage);
        assert_eq!(f("{% if tools %} <think>"), Faehigkeiten { werkzeuge: true, denken: true });
        assert_eq!(f("{{ messages }}"), Faehigkeiten::default());
    }
}
