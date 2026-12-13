//! GGUF-Kopf lesen: Metadaten und Tensorliste, ohne die Gewichte zu laden.
//! Tensorgroessen ergeben sich aus den Abstaenden der Offsets im Datenteil,
//! damit auch neue Quantisierungstypen ohne Tabelle richtig gezaehlt werden.

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub enum Wert {
    Zahl(f64),
    Text(String),
    Bool(bool),
    Liste(Vec<Wert>),
}

impl Wert {
    pub fn zahl(&self) -> Option<f64> {
        match self {
            Wert::Zahl(z) => Some(*z),
            Wert::Liste(l) => l.iter().filter_map(|w| w.zahl()).reduce(f64::max),
            _ => None,
        }
    }
    pub fn text(&self) -> Option<&str> {
        match self {
            Wert::Text(t) => Some(t),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct Tensor {
    pub name: String,
    pub typ: u32,
    pub bytes: u64,
    pub datei: usize,
}

#[derive(Debug, Clone, Default)]
pub struct Gguf {
    pub dateien: Vec<PathBuf>,
    pub meta: HashMap<String, Wert>,
    pub tensoren: Vec<Tensor>,
}

/// Teile die eine Split-Datei mitbringt (00001-of-00003 -> alle drei Pfade)
pub fn split_teile(erste: &Path) -> Vec<PathBuf> {
    let name = erste.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let re = regex::Regex::new(r"^(.*)-00001-of-(\d{5})\.gguf$").unwrap();
    if let Some(c) = re.captures(name) {
        let basis = &c[1];
        let anzahl: usize = c[2].parse().unwrap_or(1);
        let ordner = erste.parent().unwrap_or(Path::new("."));
        return (1..=anzahl)
            .map(|i| ordner.join(format!("{basis}-{i:05}-of-{anzahl:05}.gguf")))
            .collect();
    }
    vec![erste.to_path_buf()]
}

fn lies_u32<R: Read>(r: &mut R) -> std::io::Result<u32> {
    let mut b = [0u8; 4];
    r.read_exact(&mut b)?;
    Ok(u32::from_le_bytes(b))
}
fn lies_u64<R: Read>(r: &mut R) -> std::io::Result<u64> {
    let mut b = [0u8; 8];
    r.read_exact(&mut b)?;
    Ok(u64::from_le_bytes(b))
}
fn lies_text<R: Read>(r: &mut R) -> std::io::Result<String> {
    let n = lies_u64(r)? as usize;
    if n > 64 * 1024 * 1024 {
        return Err(std::io::Error::other("Text zu lang"));
    }
    let mut b = vec![0u8; n];
    r.read_exact(&mut b)?;
    Ok(String::from_utf8_lossy(&b).into_owned())
}

fn lies_wert<R: Read>(r: &mut R, typ: u32, behalten: bool) -> std::io::Result<Wert> {
    let mut b = [0u8; 8];
    Ok(match typ {
        0 | 1 | 7 => {
            r.read_exact(&mut b[..1])?;
            match typ {
                0 => Wert::Zahl(b[0] as f64),
                1 => Wert::Zahl(b[0] as i8 as f64),
                _ => Wert::Bool(b[0] != 0),
            }
        }
        2 | 3 => {
            r.read_exact(&mut b[..2])?;
            let v = u16::from_le_bytes([b[0], b[1]]);
            Wert::Zahl(if typ == 2 { v as f64 } else { v as i16 as f64 })
        }
        4 | 5 | 6 => {
            r.read_exact(&mut b[..4])?;
            let a = [b[0], b[1], b[2], b[3]];
            Wert::Zahl(match typ {
                4 => u32::from_le_bytes(a) as f64,
                5 => i32::from_le_bytes(a) as f64,
                _ => f32::from_le_bytes(a) as f64,
            })
        }
        10 | 11 | 12 => {
            r.read_exact(&mut b)?;
            Wert::Zahl(match typ {
                10 => u64::from_le_bytes(b) as f64,
                11 => i64::from_le_bytes(b) as f64,
                _ => f64::from_le_bytes(b),
            })
        }
        8 => Wert::Text(lies_text(r)?),
        9 => {
            let inner = lies_u32(r)?;
            let n = lies_u64(r)?;
            // grosse Listen (Tokenizer) nur ueberlesen
            let merken = behalten && n <= 4096;
            let mut liste = Vec::new();
            for _ in 0..n {
                let w = lies_wert(r, inner, merken)?;
                if merken {
                    liste.push(w);
                }
            }
            Wert::Liste(liste)
        }
        _ => return Err(std::io::Error::other(format!("unbekannter Werttyp {typ}"))),
    })
}

fn lies_datei(pfad: &Path, index: usize, gguf: &mut Gguf) -> std::io::Result<()> {
    let datei = File::open(pfad)?;
    let laenge = datei.metadata()?.len();
    let mut r = BufReader::with_capacity(1 << 20, datei);
    let mut magic = [0u8; 4];
    r.read_exact(&mut magic)?;
    if &magic != b"GGUF" {
        return Err(std::io::Error::other("keine GGUF-Datei"));
    }
    let _version = lies_u32(&mut r)?;
    let n_tensoren = lies_u64(&mut r)?;
    let n_kv = lies_u64(&mut r)?;
    let mut ausrichtung = 32u64;
    for _ in 0..n_kv {
        let schluessel = lies_text(&mut r)?;
        let typ = lies_u32(&mut r)?;
        let wert = lies_wert(&mut r, typ, true)?;
        if schluessel == "general.alignment" {
            if let Some(z) = wert.zahl() {
                ausrichtung = z as u64;
            }
        }
        gguf.meta.entry(schluessel).or_insert(wert);
    }
    let mut infos = Vec::with_capacity(n_tensoren as usize);
    for _ in 0..n_tensoren {
        let name = lies_text(&mut r)?;
        let n_dims = lies_u32(&mut r)?;
        for _ in 0..n_dims {
            lies_u64(&mut r)?;
        }
        let typ = lies_u32(&mut r)?;
        let offset = lies_u64(&mut r)?;
        infos.push((name, typ, offset));
    }
    let kopf_ende = r.stream_position()?;
    let daten_start = kopf_ende.div_ceil(ausrichtung) * ausrichtung;
    let daten_laenge = laenge.saturating_sub(daten_start);
    let mut sortiert: Vec<usize> = (0..infos.len()).collect();
    sortiert.sort_by_key(|&i| infos[i].2);
    let mut groessen = vec![0u64; infos.len()];
    for (k, &i) in sortiert.iter().enumerate() {
        let ende = sortiert
            .get(k + 1)
            .map(|&j| infos[j].2)
            .unwrap_or(daten_laenge);
        groessen[i] = ende.saturating_sub(infos[i].2);
    }
    let _ = r.seek(SeekFrom::Start(0));
    for (i, (name, typ, _)) in infos.into_iter().enumerate() {
        gguf.tensoren.push(Tensor { name, typ, bytes: groessen[i], datei: index });
    }
    Ok(())
}

impl Gguf {
    /// Liest eine GGUF-Datei samt allen Split-Teilen, die vorhanden sind.
    pub fn lesen(erste: &Path) -> Result<Gguf, String> {
        let mut g = Gguf::default();
        if !erste.exists() {
            return Err(format!("Datei fehlt (Download noch nicht fertig?): {}", erste.display()));
        }
        for (i, teil) in split_teile(erste).iter().enumerate() {
            if !teil.exists() {
                continue;
            }
            lies_datei(teil, i, &mut g).map_err(|e| format!("{}: {e}", teil.display()))?;
            g.dateien.push(teil.clone());
        }
        if g.dateien.is_empty() {
            return Err(format!("Datei fehlt: {}", erste.display()));
        }
        Ok(g)
    }

    /// Nur eine einzelne Datei (z. B. eine externe Engram-Tabelle)
    pub fn einzeln(pfad: &Path) -> Result<Gguf, String> {
        let mut g = Gguf::default();
        lies_datei(pfad, 0, &mut g).map_err(|e| format!("{}: {e}", pfad.display()))?;
        g.dateien.push(pfad.to_path_buf());
        Ok(g)
    }

    pub fn architektur(&self) -> String {
        self.meta
            .get("general.architecture")
            .and_then(|w| w.text())
            .unwrap_or("?")
            .to_string()
    }

    pub fn arch_zahl(&self, schluessel: &str) -> Option<f64> {
        let a = self.architektur();
        self.meta.get(&format!("{a}.{schluessel}")).and_then(|w| w.zahl())
    }

    pub fn ist_nur_ple(&self) -> bool {
        self.tensoren.len() == 1 && self.tensoren[0].name.starts_with("per_layer_token_embd")
    }
}

pub fn ist_ple(name: &str) -> bool {
    name.starts_with("per_layer_token_embd")
}

pub fn ist_experte(name: &str) -> bool {
    name.contains("_exps")
}

pub fn typ_name(typ: u32) -> &'static str {
    match typ {
        0 => "F32",
        1 => "F16",
        2 => "Q4_0",
        3 => "Q4_1",
        6 => "Q5_0",
        7 => "Q5_1",
        8 => "Q8_0",
        10 => "Q2_K",
        11 => "Q3_K",
        12 => "Q4_K",
        13 => "Q5_K",
        14 => "Q6_K",
        15 => "Q8_K",
        16 => "IQ2_XXS",
        17 => "IQ2_XS",
        18 => "IQ3_XXS",
        19 => "IQ1_S",
        20 => "IQ4_NL",
        21 => "IQ3_S",
        22 => "IQ2_S",
        23 => "IQ4_XS",
        29 => "IQ1_M",
        30 => "BF16",
        39 => "MXFP4",
        _ => "?",
    }
}
