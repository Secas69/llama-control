//! Speicherplan: was ein Modell mit einem Profil braucht, ob es passt und wie es sich auf GPU, RAM und SSD verteilt.
//! Die Werte kommen aus dem GGUF-Kopf (`analyse`), der letzten Messung und dem Profil.

use crate::analyse::{Analyse, EngramFassung, engram_waehlen};
use crate::konfig::{self, Modell, Profil};
use crate::speicher::{Speicher, gb};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

/// Treiber, Fragmentierung, CUDA-Graphs. Qwen4 am 05.12. real ~21,6 GB = Gewichte 19,1 + KV + Puffer + Bild.
const RESERVE_MIB: f64 = 512.0;
/// kleiner wird der Experten-Cache nie angelegt
const CACHE_MINDESTENS_MIB: f64 = 2000.0;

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
    fn kv_anteile(&self, a: &Analyse) -> Option<(f64, f64)> {
        if self.kontext == 0 || self.kv_mib <= 0.0 {
            return None;
        }
        let faktor = kv_faktor(&self.kv);
        let kontext = self.kontext as f64;
        let kv = (self.kv_mib - fenster_mib(a, self.kontext, self.ubatch) * faktor).max(0.0);
        let (kv, fest) = match self.rs_mib {
            Some(rs) => (kv, rs),
            // Alte Messung eines Modells mit rekurrenten Schichten: was ueber die Schaetzung aus dem GGUF
            // hinausgeht, ist deren Zustandspuffer
            None if a.attn_schichten < a.schichten && a.kv_kib_q8 > 0.0 => {
                let geschaetzt = a.kv_kib_q8 * faktor * kontext / 1024.0;
                (kv.min(geschaetzt), (kv - geschaetzt).max(0.0))
            }
            None => (kv, 0.0),
        };
        Some((kv * 1024.0 / kontext / faktor, fest))
    }
}

/// Groesse des KV-Cache gegenueber q8_0
fn kv_faktor(kv: &str) -> f64 {
    match kv {
        "f16" => 2.0 / (34.0 / 32.0),
        "q4_0" => (18.0 / 32.0) / (34.0 / 32.0),
        _ => 1.0,
    }
}

/// KV-Cache der Sliding-Window-Schichten (q8_0): waechst nur, bis das Fenster voll ist
fn fenster_mib(a: &Analyse, kontext: u32, ubatch: i32) -> f64 {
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
    let mut puffer = None;
    for c in re.captures_iter(text) {
        let p = puffer.get_or_insert_with(Puffer::default);
        let wert: f64 = c[3].parse().unwrap_or(0.0);
        match c[2].to_lowercase().as_str() {
            "model" => p.modell += wert,
            "kv" => p.kv += wert,
            "rs" => p.rs += wert,
            _ => p.rechen += wert,
        }
    }
    puffer
}

// ---------------------------------------------------------------- Plan

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Ampel {
    Gruen,
    Gelb,
    Rot,
}

/// Wo die Gewichte liegen
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Modus {
    /// alles im Grafikspeicher
    #[default]
    Gpu,
    /// die Experten im RAM, die gerade gebrauchten in einem Cache auf der GPU
    Cache,
    /// alles im RAM, der Prozessor rechnet; die GPU bleibt frei
    Cpu,
}

impl fmt::Display for Modus {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Modus::Gpu => "gpu",
            Modus::Cache => "cache",
            Modus::Cpu => "cpu",
        })
    }
}

/// Wofuer Speicher gebraucht wird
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

/// Teile und ihre Groesse in MiB
pub type Teile = Vec<(Teil, f64)>;

#[derive(Debug, Clone, Default)]
pub struct Plan {
    pub modus: Modus,
    pub gpu: Teile,
    pub ram: Teile,
    pub ssd: Teile,
    /// Speicherlage, fuer die der Plan gilt
    pub speicher: Speicher,
    /// Groesse des Experten-Cache; 0 ohne Cache
    pub cache_mib: f64,
    pub mtp_an: bool,
    pub bild_an: bool,
    pub bild_gpu: bool,
    pub engram: Option<EngramFassung>,
    /// KV-Cache je Token in der gewaehlten Genauigkeit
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
        let (gpu, ram) = (self.gpu_bedarf(), self.ram_bedarf());
        let (gpu_frei, ram_frei) = (self.speicher.gpu_frei, self.speicher.ram_frei);
        // eingeblendete Experten (mmap) darf Windows verdraengen: nur "knapp", nie "passt nicht"
        let weich: f64 = self.ram.iter().filter(|t| t.0 == Teil::Experten && self.modus == Modus::Cache).map(|t| t.1).sum();
        if gpu > gpu_frei * 1.03 || ram - weich > ram_frei * 1.05 {
            Ampel::Rot
        } else if gpu > gpu_frei || ram > ram_frei * 0.9 {
            Ampel::Gelb
        } else {
            Ampel::Gruen
        }
    }
}

/// Was ausser Gewichten und Bildteil auf die GPU muss (MiB)
struct Nebenbedarf {
    kv: f64,
    /// davon der Anteil, der mit dem Kontext waechst
    kv_wachsend: f64,
    rechen: f64,
    reserve: f64,
}

pub fn planen(modell: &Modell, a: &Analyse, p: &Profil, messung: Option<&Messung>, speicher: &Speicher) -> Plan {
    let mut plan = Plan { speicher: *speicher, ..Plan::default() };
    let frei = speicher.gpu_frei;
    let neben = nebenbedarf(modell, a, p, messung, &mut plan);
    let ganz = a.gewichte_mib() + neben.kv + neben.rechen + neben.reserve;
    plan.fehlt_gpu = (ganz - frei).max(0.0);
    // wie viel Kontext ganz auf die GPU passt, wenn alles andere bleibt (der Bildteil darf auf die CPU)
    if plan.kv_kib > 0.0 {
        let token = (frei - (ganz - neben.kv_wachsend)) * 1024.0 / plan.kv_kib;
        let grenze = if a.kontext_max > 0 { a.kontext_max } else { u32::MAX };
        plan.kontext_gpu = ((token.max(0.0) as u64).min(grenze as u64) / 1024 * 1024) as u32;
    }

    plan.modus = match p.modus.as_str() {
        "cpu" => Modus::Cpu,
        _ if !a.ist_moe() => Modus::Gpu,
        "gpu" => Modus::Gpu,
        "cache" => Modus::Cache,
        // lieber den Bildteil auf die CPU als in den (viel langsameren) Experten-Cache
        _ if ganz <= frei => Modus::Gpu,
        _ => Modus::Cache,
    };
    let auf_gpu = plan.modus == Modus::Gpu;
    plan.mtp_an = a.hat_mtp
        && match p.mtp.as_str() {
            "an" => true,
            "aus" => false,
            _ => auf_gpu,
        };
    plan.bild_an = !p.ohne_bild && a.mmproj_mib > 0.0;
    plan.bild_gpu = plan.bild_an
        && match p.bild_ort.as_str() {
            "gpu" => true,
            "cpu" => false,
            _ => auf_gpu && (p.modus != "auto" || ganz + a.mmproj_mib <= frei),
        };

    if plan.modus == Modus::Cpu {
        plan.bild_gpu = false;
        let teile = [(Teil::Dicht, a.dicht_mib), (Teil::Experten, a.experten_mib), (Teil::Kv, neben.kv), (Teil::Rechen, neben.rechen)];
        plan.ram.extend(teile.into_iter().filter(|(_, mib)| *mib > 0.0));
        if plan.bild_an {
            plan.ram.push((Teil::Bild, a.mmproj_mib));
        }
        return restliches(plan, a, p);
    }
    plan.gpu.push((Teil::Dicht, a.dicht_mib));
    let reserve = if auf_gpu {
        if a.ist_moe() {
            plan.gpu.push((Teil::Experten, a.experten_mib));
        } else if ganz > frei {
            plan.hinweise
                .push("Das Modell passt nicht ganz in den freien Grafikspeicher. Kontext verkleinern oder GPU-Layer senken.".into());
        }
        neben.reserve
    } else {
        let reserve = neben.reserve.max(RESERVE_MIB);
        let bild = if plan.bild_gpu { a.mmproj_mib } else { 0.0 };
        let platz = frei - (a.dicht_mib + neben.kv + neben.rechen + reserve + bild);
        cache_planen(&mut plan, a, p, platz);
        reserve
    };
    plan.gpu.push((Teil::Kv, neben.kv));
    plan.gpu.push((Teil::Rechen, neben.rechen));
    if plan.bild_an {
        let ort = if plan.bild_gpu { &mut plan.gpu } else { &mut plan.ram };
        ort.push((Teil::Bild, a.mmproj_mib));
    }
    plan.gpu.push((Teil::Reserve, reserve));
    restliches(plan, a, p)
}

/// Was nicht davon abhaengt, wo das Modell liegt: Engram und Trainingskontext
fn restliches(mut plan: Plan, a: &Analyse, p: &Profil) -> Plan {
    plan.engram = engram_waehlen(&a.engramme, &p.engram).cloned();
    if let Some(e) = &plan.engram {
        let ort = if p.engram_ablage == "ram" { &mut plan.ram } else { &mut plan.ssd };
        ort.push((Teil::Engram, e.mib));
    }
    if p.kontext > a.kontext_max && a.kontext_max > 0 {
        plan.hinweise.push(format!("Kontext über dem Trainingswert des Modells ({}).", a.kontext_max));
    }
    plan
}

/// KV-Cache, Rechenpuffer und Reserve: gemessen, wenn das Modell schon einmal lief, sonst geschaetzt
fn nebenbedarf(modell: &Modell, a: &Analyse, p: &Profil, messung: Option<&Messung>, plan: &mut Plan) -> Nebenbedarf {
    // KV je Token: Messung > Eintrag in modelle.json > Schaetzung aus dem GGUF
    let ((kib_q8, kv_fest), kv_quelle) = if let Some(k) = messung.and_then(|m| m.kv_anteile(a)) {
        (k, "gemessen")
    } else if let Some(k) = modell.kv_kib_je_token {
        ((k, 0.0), "modelle.json")
    } else {
        ((a.kv_kib_q8, 0.0), "geschätzt")
    };
    let faktor = kv_faktor(&p.kv);
    plan.kv_kib = kib_q8 * faktor;
    plan.kv_quelle = kv_quelle;
    let kv_wachsend = p.kontext as f64 * plan.kv_kib / 1024.0;
    let kv = kv_wachsend + kv_fest + fenster_mib(a, p.kontext, p.parameter.ubatch) * faktor;

    let ubatch = p.parameter.ubatch.max(64) as f64;
    let (rechen, quelle) = match messung {
        Some(m) if m.rechen_mib > 0.0 && m.ubatch > 0 => (m.rechen_mib * ubatch / m.ubatch as f64, "gemessen"),
        _ => ((950.0 * ubatch / 2048.0).max(250.0), "geschätzt"),
    };
    plan.rechen_quelle = quelle;

    // Gibt es eine Messung, bei der alles auf der GPU lag und die ihre KV-Werte nennt, gilt deren
    // Gesamtsumme. Was darin mit den Einstellungen von damals gerechnet wurde (KV, Rechenpuffer),
    // nehmen wir heraus und setzen die Werte dieses Profils ein; sonst verfaelscht ein anderer
    // Kontext, ein anderes KV-Format oder ein anderer ubatch die Summe. Das Protokoll listet
    // MTP-Puffer doppelt; der Rest wird zur Reserve.
    let voll_gemessen = messung.filter(|m| {
        m.gpu_modell_mib >= 0.9 * a.gewichte_mib() && m.gpu_gesamt_mib > 0.0 && kv_quelle == "gemessen"
    });
    let Some(m) = voll_gemessen else { return Nebenbedarf { kv, kv_wachsend, rechen, reserve: RESERVE_MIB } };
    plan.rechen_quelle = "aus Gesamtmessung";
    let kv_alt = m.kv_mib + m.rs_mib.unwrap_or(0.0);
    let rechen_alt = (m.rechen_mib > 0.0 && m.ubatch > 0).then_some(m.rechen_mib);
    let mut gesamt = m.gpu_gesamt_mib - kv_alt + kv;
    if let Some(alt) = rechen_alt {
        gesamt += rechen - alt;
    }
    let rest = gesamt - (a.gewichte_mib() + kv + rechen);
    Nebenbedarf { kv, kv_wachsend, rechen: (rechen + rest.min(0.0)).max(0.0), reserve: rest.max(0.0) }
}

/// Experten in den RAM, dazu ein Cache auf der GPU im Platz, der dort bleibt
fn cache_planen(plan: &mut Plan, a: &Analyse, p: &Profil, platz: f64) {
    let mut cache = if p.cache_mib > 0 { p.cache_mib as f64 } else { platz.min(a.experten_mib) };
    if cache < CACHE_MINDESTENS_MIB {
        cache = CACHE_MINDESTENS_MIB;
        plan.hinweise.push(format!(
            "Nur {} GB Grafikspeicher frei: der Experten-Cache wird sehr klein, das Modell wird langsam.",
            gb(plan.speicher.gpu_frei)
        ));
    }
    plan.cache_mib = cache.floor();
    plan.gpu.push((Teil::Cache, plan.cache_mib));
    plan.ram.push((Teil::Experten, a.experten_mib));
    if a.experten_mib > plan.speicher.ram_frei {
        plan.hinweise.push(format!(
            "Die Experten ({} GB) passen nicht in den freien RAM ({} GB) und werden teils von der SSD nachgelesen. Das wird langsam.",
            gb(a.experten_mib),
            gb(plan.speicher.ram_frei)
        ));
    }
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
            kv_kib_q8: 11.7,
            kontext_max: 1_048_576,
            ..Default::default()
        }
    }

    fn rechnen(kontext: u32, gpu_frei: f64, m: &Messung) -> Plan {
        let s = Speicher { gpu_frei, gpu_gesamt: 24_576.0, ram_frei: 25_000.0, ram_gesamt: 32_700.0, ..Default::default() };
        let p = Profil { kontext, ..Default::default() };
        planen(&Modell::default(), &analyse(), &p, Some(m), &s)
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
            assert_eq!(rechnen(k, frei, &alt()).modus, Modus::Gpu, "{k} muss passen");
            assert_eq!(rechnen(k + 2048, frei, &alt()).modus, Modus::Cache, "{k} + 2048 darf nicht mehr passen");
        }
        let p = rechnen(65_536, 18_000.0, &alt());
        assert_eq!((p.modus, p.kontext_gpu), (Modus::Cache, 0));
        assert!(p.fehlt_gpu > 2_500.0);
    }

    #[test]
    fn nur_prozessor_laesst_die_gpu_frei() {
        let s = Speicher { gpu_frei: 100.0, gpu_gesamt: 24_576.0, ram_frei: 25_000.0, ram_gesamt: 32_700.0, ..Default::default() };
        let a = Analyse { mmproj_mib: 800.0, hat_mtp: true, ..analyse() };
        let p = Profil { modus: "cpu".into(), bild_ort: "gpu".into(), ..Default::default() };
        let plan = planen(&Modell::default(), &a, &p, None, &s);
        assert_eq!((plan.modus, plan.gpu_bedarf(), plan.bild_gpu, plan.mtp_an), (Modus::Cpu, 0.0, false, false));
        assert!(plan.ram_bedarf() > 20_300.0 && plan.ampel() != Ampel::Rot);
        // hier rechnet der Prozessor mit den Experten, sie muessen wirklich in den RAM passen
        let wenig = planen(&Modell::default(), &a, &p, None, &Speicher { ram_frei: 8_000.0, ..s });
        assert_eq!(wenig.ampel(), Ampel::Rot);
    }

    #[test]
    fn gesamtmessung_wird_zur_reserve() {
        let m = |gpu_gesamt_mib| Messung { gpu_modell_mib: 19_500.0, gpu_gesamt_mib, ..alt() };
        let teil = |p: &Plan, t| p.gpu.iter().find(|x| x.0 == t).unwrap().1;
        for gesamt in [21_500.0, 20_700.0] {
            let p = rechnen(65_536, 24_000.0, &m(gesamt));
            assert!((p.gpu_bedarf() - gesamt).abs() < 0.01, "die Summe ist die gemessene");
            assert_eq!(p.rechen_quelle, "aus Gesamtmessung");
        }
        // weniger gemessen, als das Protokoll nennt: doppelt gelistete Puffer fallen weg, nicht die Gewichte
        let p = rechnen(65_536, 24_000.0, &m(20_700.0));
        assert_eq!(teil(&p, Teil::Reserve), 0.0);
        assert!(teil(&p, Teil::Rechen) < 675.0 && teil(&p, Teil::Dicht) == 2_300.0);
    }

    #[test]
    fn anderes_kv_format_verfaelscht_die_gesamtmessung_nicht() {
        let m = Messung { gpu_modell_mib: 19_500.0, gpu_gesamt_mib: 21_500.0, ..alt() };
        let s = Speicher { gpu_frei: 40_000.0, gpu_gesamt: 49_152.0, ram_frei: 25_000.0, ram_gesamt: 32_700.0, ..Default::default() };
        let p = Profil { kontext: 65_536, kv: "f16".into(), ..Default::default() };
        let plan = planen(&Modell::default(), &analyse(), &p, Some(&m), &s);
        let kv_neu = kv(&plan);
        assert!(kv_neu > 1_500.0 && kv_neu < 1_700.0, "{kv_neu}");
        // gemessener KV-Anteil (913) wird durch den neuen ersetzt, nicht nur die Kontextdifferenz ergaenzt
        assert!((plan.gpu_bedarf() - (21_500.0 - 913.0 + kv_neu)).abs() < 0.01, "{}", plan.gpu_bedarf());
    }

    #[test]
    fn anderer_ubatch_verfaelscht_die_gesamtmessung_nicht() {
        let m = Messung { gpu_modell_mib: 19_500.0, gpu_gesamt_mib: 21_500.0, ..alt() };
        let s = Speicher { gpu_frei: 40_000.0, gpu_gesamt: 49_152.0, ram_frei: 25_000.0, ram_gesamt: 32_700.0, ..Default::default() };
        let parameter = crate::konfig::Parameter { ubatch: 4096, ..Default::default() };
        let p = Profil { kontext: 65_536, parameter, ..Default::default() };
        let plan = planen(&Modell::default(), &analyse(), &p, Some(&m), &s);
        let rechen = plan.gpu.iter().find(|t| t.0 == Teil::Rechen).unwrap().1;
        assert_eq!(rechen, 1_350.0);
        // Rechenpuffer waechst mit dem ubatch: 675 -> 1350
        assert!((plan.gpu_bedarf() - (21_500.0 - 675.0 + 1_350.0)).abs() < 0.01, "{}", plan.gpu_bedarf());
    }

    #[test]
    fn kv_format_wechsel_ohne_gemessenen_rechenpuffer() {
        // die Messung nennt KV-Werte, aber keinen Rechenpuffer: der KV-Anteil muss trotzdem ersetzt werden
        let m = Messung { gpu_modell_mib: 19_500.0, gpu_gesamt_mib: 21_500.0, rechen_mib: 0.0, ..alt() };
        let s = Speicher { gpu_frei: 40_000.0, gpu_gesamt: 49_152.0, ram_frei: 25_000.0, ram_gesamt: 32_700.0, ..Default::default() };
        let p = Profil { kontext: 65_536, kv: "f16".into(), ..Default::default() };
        let plan = planen(&Modell::default(), &analyse(), &p, Some(&m), &s);
        let kv_neu = kv(&plan);
        assert!(kv_neu > 1_500.0 && kv_neu < 1_700.0, "{kv_neu}");
        assert!((plan.gpu_bedarf() - (21_500.0 - 913.0 + kv_neu)).abs() < 0.01, "{}", plan.gpu_bedarf());
    }

    #[test]
    fn unvollstaendige_messung_gilt_nicht_als_gesamtmessung() {
        // ohne KV-Werte in der Messung darf deren Gesamtsumme nicht fortgeschrieben werden
        let m = Messung { gpu_modell_mib: 19_500.0, gpu_gesamt_mib: 21_500.0, kv_mib: 0.0, ..alt() };
        let s = Speicher { gpu_frei: 40_000.0, gpu_gesamt: 49_152.0, ram_frei: 25_000.0, ram_gesamt: 32_700.0, ..Default::default() };
        let p = Profil { kontext: 65_536, ..Default::default() };
        let plan = planen(&Modell::default(), &analyse(), &p, Some(&m), &s);
        assert_ne!(plan.rechen_quelle, "aus Gesamtmessung");
        // Gewichte + geschaetzter KV + gemessener Rechenpuffer + Reserve
        let erwartet = 19_500.0 + 748.8 + 675.0 + 512.0;
        assert!((plan.gpu_bedarf() - erwartet).abs() < 0.5, "{}", plan.gpu_bedarf());
    }

    #[test]
    fn protokoll_trennt_kv_und_zustand() {
        let t = "load_tensors: CUDA0 model buffer size = 19000.00 MiB\nx: CUDA0 KV buffer size = 748.00 MiB\n\
                 y: CUDA0 RS buffer size = 164.00 MiB\nz: CUDA0 compute buffer size = 674.50 MiB\nCPU KV buffer size = 9.00 MiB";
        assert_eq!(protokoll_auswerten(t), Some(Puffer { modell: 19000.0, kv: 748.0, rs: 164.0, rechen: 674.5 }));
        assert_eq!(protokoll_auswerten("nichts"), None);
    }
}
