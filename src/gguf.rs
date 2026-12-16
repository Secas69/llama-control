//! GGUF-Kopf lesen: Metadaten und Tensorliste, ohne die Gewichte zu laden.
//! Tensorgroessen ergeben sich aus den Abstaenden der Offsets im Datenteil,
//! damit auch neue Quantisierungstypen ohne Tabelle richtig gezaehlt werden.

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufReader, Error, Read, Result as IoErgebnis, Seek};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub enum Wert {
    Zahl(f64),
    Text(String),
    Bool(bool),
    Liste(Vec<Wert>),
}

impl Wert {
    /// Zahl; bei einer Liste die groesste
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

    /// Wahrheitswert; Zahlen gelten ab 1 als wahr
    pub fn ja(&self) -> bool {
        match self {
            Wert::Bool(b) => *b,
            sonst => sonst.zahl().unwrap_or(0.0) != 0.0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Tensor {
    pub name: String,
    pub typ: u32,
    pub bytes: u64,
}

impl Tensor {
    /// Engram-Tabelle (n-Gramm-Embeddings je Schicht)
    pub fn ist_engram(&self) -> bool {
        self.name.starts_with("per_layer_token_embd")
    }

    /// Gehoert zu den Experten eines MoE-Modells
    pub fn ist_experte(&self) -> bool {
        self.name.contains("_exps")
    }
}

#[derive(Debug, Clone, Default)]
pub struct Gguf {
    pub dateien: Vec<PathBuf>,
    pub meta: HashMap<String, Wert>,
    pub tensoren: Vec<Tensor>,
}

impl Gguf {
    /// Liest eine GGUF-Datei samt allen Split-Teilen, die vorhanden sind.
    pub fn lesen(erste: &Path) -> Result<Gguf, String> {
        if !erste.exists() {
            return Err(format!("Datei fehlt (Download noch nicht fertig?): {}", erste.display()));
        }
        let mut g = Gguf::default();
        for teil in split_teile(erste).into_iter().filter(|t| t.exists()) {
            g.dazu(teil)?;
        }
        Ok(g)
    }

    /// Nur eine einzelne Datei (z. B. eine externe Engram-Tabelle)
    pub fn einzeln(pfad: &Path) -> Result<Gguf, String> {
        let mut g = Gguf::default();
        g.dazu(pfad.to_path_buf())?;
        Ok(g)
    }

    fn dazu(&mut self, pfad: PathBuf) -> Result<(), String> {
        lies_datei(&pfad, self).map_err(|e| format!("{}: {e}", pfad.display()))?;
        self.dateien.push(pfad);
        Ok(())
    }

    pub fn architektur(&self) -> &str {
        self.meta.get("general.architecture").and_then(Wert::text).unwrap_or("?")
    }

    /// Wert, dessen Name mit der Architektur beginnt, z. B. „qwen4.context_length“
    pub fn arch_wert(&self, name: &str) -> Option<&Wert> {
        self.meta.get(&format!("{}.{name}", self.architektur()))
    }

    pub fn arch_zahl(&self, name: &str) -> Option<f64> {
        self.arch_wert(name).and_then(Wert::zahl)
    }
}

/// Teile die eine Split-Datei mitbringt (00001-of-00003 -> alle drei Pfade)
fn split_teile(erste: &Path) -> Vec<PathBuf> {
    let name = erste.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let re = regex::Regex::new(r"^(.*)-00001-of-(\d{5})\.gguf$").unwrap();
    let Some(c) = re.captures(name) else { return vec![erste.to_path_buf()] };
    let anzahl: usize = c[2].parse().unwrap_or(1);
    let ordner = erste.parent().unwrap_or(Path::new("."));
    (1..=anzahl).map(|i| ordner.join(format!("{}-{i:05}-of-{anzahl:05}.gguf", &c[1]))).collect()
}

// ---------------------------------------------------------------- Dateiformat

/// Die naechsten N Bytes
fn lies<const N: usize>(r: &mut impl Read) -> IoErgebnis<[u8; N]> {
    let mut b = [0u8; N];
    r.read_exact(&mut b)?;
    Ok(b)
}

fn lies_u32(r: &mut impl Read) -> IoErgebnis<u32> {
    Ok(u32::from_le_bytes(lies(r)?))
}

fn lies_u64(r: &mut impl Read) -> IoErgebnis<u64> {
    Ok(u64::from_le_bytes(lies(r)?))
}

fn lies_text(r: &mut impl Read) -> IoErgebnis<String> {
    let n = lies_u64(r)? as usize;
    if n > 64 * 1024 * 1024 {
        return Err(Error::other("Text zu lang"));
    }
    let mut b = vec![0u8; n];
    r.read_exact(&mut b)?;
    Ok(String::from_utf8_lossy(&b).into_owned())
}

fn lies_wert(r: &mut impl Read, typ: u32) -> IoErgebnis<Wert> {
    Ok(match typ {
        0 => Wert::Zahl(u8::from_le_bytes(lies(r)?) as f64),
        1 => Wert::Zahl(i8::from_le_bytes(lies(r)?) as f64),
        2 => Wert::Zahl(u16::from_le_bytes(lies(r)?) as f64),
        3 => Wert::Zahl(i16::from_le_bytes(lies(r)?) as f64),
        4 => Wert::Zahl(u32::from_le_bytes(lies(r)?) as f64),
        5 => Wert::Zahl(i32::from_le_bytes(lies(r)?) as f64),
        6 => Wert::Zahl(f32::from_le_bytes(lies(r)?) as f64),
        7 => Wert::Bool(u8::from_le_bytes(lies(r)?) != 0),
        8 => Wert::Text(lies_text(r)?),
        9 => {
            let inhalt = lies_u32(r)?;
            let n = lies_u64(r)?;
            let mut liste = Vec::new();
            for _ in 0..n {
                let w = lies_wert(r, inhalt)?;
                // grosse Listen (Tokenizer) nur ueberlesen
                if n <= 4096 {
                    liste.push(w);
                }
            }
            Wert::Liste(liste)
        }
        10 => Wert::Zahl(u64::from_le_bytes(lies(r)?) as f64),
        11 => Wert::Zahl(i64::from_le_bytes(lies(r)?) as f64),
        12 => Wert::Zahl(f64::from_le_bytes(lies(r)?)),
        _ => return Err(Error::other(format!("unbekannter Werttyp {typ}"))),
    })
}

/// Kopf einer Datei lesen und ihre Metadaten und Tensoren zu `gguf` nehmen
fn lies_datei(pfad: &Path, gguf: &mut Gguf) -> IoErgebnis<()> {
    let datei = File::open(pfad)?;
    let laenge = datei.metadata()?.len();
    let mut r = BufReader::with_capacity(1 << 20, datei);
    if &lies::<4>(&mut r)? != b"GGUF" {
        return Err(Error::other("keine GGUF-Datei"));
    }
    let _version = lies_u32(&mut r)?;
    let n_tensoren = lies_u64(&mut r)?;
    let n_werte = lies_u64(&mut r)?;
    let mut ausrichtung = 32u64;
    for _ in 0..n_werte {
        let name = lies_text(&mut r)?;
        let typ = lies_u32(&mut r)?;
        let wert = lies_wert(&mut r, typ)?;
        if name == "general.alignment"
            && let Some(z) = wert.zahl()
        {
            ausrichtung = z as u64;
        }
        gguf.meta.entry(name).or_insert(wert);
    }
    // (Name, Typ, Beginn im Datenteil)
    let mut infos = Vec::with_capacity(n_tensoren as usize);
    for _ in 0..n_tensoren {
        let name = lies_text(&mut r)?;
        for _ in 0..lies_u32(&mut r)? {
            lies_u64(&mut r)?; // Abmessungen, hier nicht gebraucht
        }
        infos.push((name, lies_u32(&mut r)?, lies_u64(&mut r)?));
    }
    let daten_start = r.stream_position()?.div_ceil(ausrichtung) * ausrichtung;
    let daten_laenge = laenge.saturating_sub(daten_start);
    // jeder Tensor reicht bis zum Beginn des naechsten
    infos.sort_by_key(|i| i.2);
    let enden: Vec<u64> = infos.iter().skip(1).map(|i| i.2).chain([daten_laenge]).collect();
    let tensoren = infos.into_iter().zip(enden);
    gguf.tensoren.extend(tensoren.map(|((name, typ, beginn), ende)| Tensor { name, typ, bytes: ende.saturating_sub(beginn) }));
    Ok(())
}

/// Name einer Quantisierung, wie llama.cpp sie nennt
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

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Eine winzige GGUF-Datei eines Sprachmodells mit Experten und Engram-Tabelle
    pub fn beispiel() -> Vec<u8> {
        datei(false)
    }

    /// Dieselbe Datei als Embedding-Modell
    pub fn embedding() -> Vec<u8> {
        datei(true)
    }

    fn datei(embedding: bool) -> Vec<u8> {
        let text = |t: &str| [&(t.len() as u64).to_le_bytes()[..], t.as_bytes()].concat();
        let wert = |name: &str, typ: u32, bytes: &[u8]| [&text(name), &typ.to_le_bytes()[..], bytes].concat();
        let liste = |typ: u32, n: u64, bytes: &[u8]| [&typ.to_le_bytes()[..], &n.to_le_bytes(), bytes].concat();
        let mut werte = vec![
            wert("general.architecture", 8, &text("abc")),
            wert("tokenizer.ggml.model", 8, &text("gpt2")),
            wert("abc.context_length", 4, &262_144u32.to_le_bytes()),
            wert("abc.block_count", 4, &2u32.to_le_bytes()),
            wert("abc.muster", 9, &liste(7, 2, &[1, 0])),
            wert("abc.lang", 9, &liste(0, 5000, &[7; 5000])),
        ];
        if embedding {
            werte.push(wert("abc.pooling_type", 4, &2u32.to_le_bytes()));
        }
        // der zweite Tensor liegt vor dem ersten: (Name, Anzahl und Laenge der Abmessungen, Typ, Beginn)
        let tensor = |name: &str, beginn: u64| {
            [&text(name), &1u32.to_le_bytes()[..], &9u64.to_le_bytes(), &8u32.to_le_bytes(), &beginn.to_le_bytes()].concat()
        };
        let tensoren = [tensor("blk.0.ffn_exps", 64), tensor("per_layer_token_embd.weight", 0)];
        let anzahl = [&(tensoren.len() as u64).to_le_bytes()[..], &(werte.len() as u64).to_le_bytes()].concat();
        let mut d = [b"GGUF".to_vec(), 3u32.to_le_bytes().to_vec(), anzahl, werte.concat(), tensoren.concat()].concat();
        d.resize(d.len().div_ceil(32) * 32 + 64 + 100, 0);
        d
    }

    #[test]
    fn kopf_lesen() {
        let pfad = std::env::temp_dir().join(format!("llama_control_{}.gguf", std::process::id()));
        std::fs::write(&pfad, beispiel()).unwrap();
        let g = Gguf::lesen(&pfad).unwrap();
        assert_eq!((g.architektur(), g.arch_zahl("context_length")), ("abc", Some(262_144.0)));
        let Some(Wert::Liste(muster)) = g.arch_wert("muster") else { panic!("Liste fehlt") };
        assert_eq!(muster.iter().map(Wert::ja).collect::<Vec<_>>(), [true, false]);
        assert!(matches!(g.arch_wert("lang"), Some(Wert::Liste(l)) if l.is_empty()), "lange Listen nur ueberlesen");
        let groessen: Vec<_> = g.tensoren.iter().map(|t| (t.bytes, t.ist_engram(), t.ist_experte())).collect();
        assert_eq!(groessen, [(64, true, false), (100, false, true)]);

        std::fs::write(&pfad, b"GGUX....").unwrap();
        assert!(Gguf::lesen(&pfad).unwrap_err().contains("keine GGUF-Datei"));
        std::fs::remove_file(&pfad).unwrap();
        assert!(Gguf::lesen(&pfad).unwrap_err().contains("Datei fehlt"));
    }

    #[test]
    fn geteilte_modelle() {
        let t = split_teile(Path::new(r"D:\x\a-00001-of-00003.gguf"));
        assert_eq!(t[2], Path::new(r"D:\x\a-00003-of-00003.gguf"));
        assert_eq!(split_teile(Path::new("a.gguf")), [Path::new("a.gguf")]);
    }
}
