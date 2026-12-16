//! Hilfsmodelle fuer die Suche in eigenen Texten: Embedding (Text zu Zahlen) und Reranker (Fundstellen sortieren).
//! Sie schreiben keine Antworten, deshalb stehen sie nicht bei den Sprachmodellen. Sie laufen immer auf der CPU,
//! neben dem Sprachmodell auf der Grafikkarte, und starten mit der ersten Anfrage an die Weiche von selbst.

use crate::gguf::{Gguf, Wert};
use crate::kern::{Art, Geteilt};
use crate::prozess::{Anlauf, Dienstprozess};
use crate::threads::sperren;
use crate::{konfig, llamacpp, netz, system};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Aufgabe {
    Embedding,
    Reranker,
}

impl Aufgabe {
    pub const ALLE: [Aufgabe; 2] = [Aufgabe::Embedding, Aufgabe::Reranker];

    pub fn name(self) -> &'static str {
        match self {
            Aufgabe::Embedding => "Embedding",
            Aufgabe::Reranker => "Reranker",
        }
    }

    pub fn port(self) -> u16 {
        match self {
            Aufgabe::Embedding => 1241,
            Aufgabe::Reranker => 1242,
        }
    }

    /// Pfad der Weiche, unter dem Programme fragen
    pub fn pfad(self) -> &'static str {
        match self {
            Aufgabe::Embedding => "/v1/embeddings",
            Aufgabe::Reranker => "/v1/rerank",
        }
    }

    fn dienst(self) -> &'static Dienst {
        static EMBEDDING: Dienst = Dienst::neu();
        static RERANKER: Dienst = Dienst::neu();
        match self {
            Aufgabe::Embedding => &EMBEDDING,
            Aufgabe::Reranker => &RERANKER,
        }
    }

    /// None, wenn die Datei etwas anderes ist (Sprachmodell, Text-Encoder eines Bildmodells ...)
    fn von(datei: &Path) -> Option<Aufgabe> {
        let g = Gguf::einzeln(datei).ok()?;
        let arch = g.architektur();
        let sucht = g.arch_wert("pooling_type").is_some() || arch.contains("bert");
        if !sucht || arch.starts_with("t5") || arch.starts_with("clip") {
            return None;
        }
        /// so nennt llama.cpp die Art, mit der ein Reranker bewertet
        const RANK: f64 = 4.0;
        let bewertet = g.arch_wert("classifier.output_labels").is_some()
            || g.arch_wert("pooling_type").and_then(Wert::zahl) == Some(RANK)
            || system::name_klein(datei).contains("rerank");
        Some(if bewertet { Aufgabe::Reranker } else { Aufgabe::Embedding })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Hilfsmodell {
    pub aufgabe: Aufgabe,
    pub id: String,
    pub datei: PathBuf,
}

/// Je Aufgabe laeuft hoechstens ein Modell
struct Dienst {
    prozess: Dienstprozess,
    /// Modell des letzten Starts und ob es schon geantwortet hat
    stand: Mutex<Option<(Hilfsmodell, bool)>>,
    /// nur ein Start zur selben Zeit; weitere Anfragen warten so lange
    start: Mutex<()>,
}

impl Dienst {
    const fn neu() -> Dienst {
        Dienst { prozess: Dienstprozess::neu(), stand: Mutex::new(None), start: Mutex::new(()) }
    }
}

// ---------------------------------------------------------------- Dateien

static GEFUNDEN: LazyLock<Mutex<Vec<Hilfsmodell>>> = LazyLock::new(|| Mutex::new(durchsuchen()));

/// Alle Hilfsmodelle im Modellordner; sucht beim ersten Mal, danach gilt der Stand von `neu_suchen`
pub fn alle() -> Vec<Hilfsmodell> {
    sperren(&GEFUNDEN).clone()
}

/// Wie `alle`, wartet aber nicht auf eine laufende Suche (fuer das Fenster)
pub fn bekannte() -> Option<Vec<Hilfsmodell>> {
    let gefunden = LazyLock::get(&GEFUNDEN)?;
    gefunden.try_lock().ok().map(|g| g.clone())
}

pub fn neu_suchen() {
    let neu = durchsuchen();
    *sperren(&GEFUNDEN) = neu;
}

fn durchsuchen() -> Vec<Hilfsmodell> {
    /// schon gelesene Dateien; ein GGUF-Kopf dauert je nach Wortschatz bis zu einer halben Sekunde
    static GELESEN: LazyLock<Mutex<HashMap<PathBuf, Option<Aufgabe>>>> = LazyLock::new(Default::default);
    let mut dateien = system::dateien_unter(&konfig::modell_ordner());
    dateien.retain(|p| system::name_klein(p).ends_with(".gguf") && !system::name_klein(p).starts_with("mmproj"));
    dateien.sort();
    let mut gelesen = sperren(&GELESEN);
    let modell = |datei: PathBuf| {
        let aufgabe = *gelesen.entry(datei.clone()).or_insert_with(|| Aufgabe::von(&datei));
        let id = datei.file_stem()?.to_string_lossy().into_owned();
        Some(Hilfsmodell { aufgabe: aufgabe?, id, datei })
    };
    dateien.into_iter().filter_map(modell).collect()
}

/// Modell zu einer Anfrage: der Name darf gekuerzt sein („bge-m3“), ohne Namen gilt das erste
fn finden(modelle: &[Hilfsmodell], aufgabe: Aufgabe, name: &str) -> Result<Hilfsmodell, String> {
    let name = name.to_lowercase();
    let mut passende = modelle.iter().filter(|m| m.aufgabe == aufgabe);
    if let Some(m) =
        passende.clone().find(|m| m.id.to_lowercase() == name).or_else(|| passende.clone().find(|m| m.id.to_lowercase().starts_with(&name)))
    {
        return Ok(m.clone());
    }
    if passende.clone().next().is_none() {
        return Err(format!("Kein {}-Modell im Modellordner {}.", aufgabe.name(), konfig::modell_ordner().display()));
    }
    let ids: Vec<&str> = passende.by_ref().map(|m| m.id.as_str()).collect();
    // nie ein anderes nehmen: Zahlen verschiedener Embedding-Modelle passen nicht zusammen
    Err(format!("Unbekanntes {}-Modell `{name}`. Vorhanden: {}.", aufgabe.name(), ids.join(", ")))
}

// ---------------------------------------------------------------- Dienst

/// Das laufende Modell dieser Aufgabe und ob es schon antwortet
pub fn laufendes(aufgabe: Aufgabe) -> Option<(Hilfsmodell, bool)> {
    let d = aufgabe.dienst();
    d.prozess.pid()?;
    sperren(&d.stand).clone()
}

pub fn beenden(aufgabe: Aufgabe) {
    aufgabe.dienst().prozess.beenden();
}

pub fn alle_beenden() {
    Aufgabe::ALLE.into_iter().for_each(beenden);
}

/// Sorgt dafuer, dass das verlangte Modell laeuft und antwortet; gibt seinen Port zurueck, sonst HTTP-Code und Meldung
pub fn sicherstellen(aufgabe: Aufgabe, name: &str, z: &Geteilt) -> Result<u16, (u16, String)> {
    let d = aufgabe.dienst();
    let _start = sperren(&d.start);
    let mut modell = finden(&alle(), aufgabe, name);
    if !modell.as_ref().is_ok_and(|m| m.datei.exists()) {
        // verschoben oder neu dazugekommen
        neu_suchen();
        modell = finden(&alle(), aufgabe, name);
    }
    let modell = modell.map_err(|e| (404, e))?;
    if laufendes(aufgabe).is_some_and(|(m, bereit)| m == modell && bereit) {
        return Ok(aufgabe.port());
    }
    starten(d, &modell, z).map_err(|e| (503, e))
}

fn starten(d: &Dienst, modell: &Hilfsmodell, z: &Geteilt) -> Result<u16, String> {
    let (aufgabe, port) = (modell.aufgabe, modell.aufgabe.port());
    d.prozess.beenden();
    if let Some(pid) = system::port_pid(port) {
        let wer = system::prozess_name(pid).unwrap_or_else(|| "?".into());
        return Err(format!("{}: Port {port} ist schon besetzt (PID {pid}, {wer}).", aufgabe.name()));
    }
    let server = llamacpp::server_finden().ok_or("llama-server.exe nicht gefunden (Reiter „Einstellungen“).")?;
    let mut befehl = system::befehl(&server);
    befehl.args(argumente(modell, konfig::einstellungen_laden().entladen_nach_min));
    let log = konfig::log_pfad(&format!("{}.log", aufgabe.name().to_lowercase()));
    let titel = format!("{} {}", aufgabe.name(), modell.id);
    *sperren(&d.stand) = Some((modell.clone(), false));
    let pid = d.prozess.starten(&mut befehl, &log, &titel).map_err(|e| format!("{titel} startet nicht: {e}"))?;
    let bereit = || {
        let antwort = netz::agent_lokal(Duration::from_secs(2)).get(&format!("http://127.0.0.1:{port}/health")).call();
        antwort.is_ok_and(|r| r.status().is_success())
    };
    let ergebnis = match d.prozess.abwarten(pid, Duration::from_secs(120), bereit) {
        Anlauf::Bereit => Ok(port),
        Anlauf::Beendet(ende) => Err(format!("{titel} hat sich beendet ({ende}), siehe {}", log.display())),
        Anlauf::Ueberholt => Err(format!("{titel} wurde beim Starten angehalten.")),
        Anlauf::Zeitablauf => Err(format!("{titel} wurde in 2 Minuten nicht bereit.")),
    };
    match &ergebnis {
        Ok(_) => {
            *sperren(&d.stand) = Some((modell.clone(), true));
            z.log(format!("{titel} läuft auf der CPU (Port {port})"), Art::Ok);
        }
        Err(e) => z.log(e, Art::Fehler),
    }
    ergebnis
}

/// Nur CPU: kein Grafikgeraet, keine Schichten auf der GPU. Nach der Pause gibt llama-server den Arbeitsspeicher frei
/// und laedt bei der naechsten Anfrage in unter einer Sekunde wieder.
fn argumente(m: &Hilfsmodell, pause_min: u32) -> Vec<String> {
    let kerne = std::thread::available_parallelism().map_or(4, |n| (n.get() / 2).max(1)).to_string();
    let port = m.aufgabe.port().to_string();
    let datei = m.datei.to_string_lossy().into_owned();
    // Embedding und Reranker lesen einen Text immer in einem Stueck, deshalb ist der Stapel so gross wie der Kontext
    let mut a: Vec<String> = ["-m", &datei, "--alias", &m.id, "--host", "127.0.0.1", "--port", &port]
        .into_iter()
        .chain(["-dev", "none", "-ngl", "0", "--fit", "off", "-np", "1"])
        .chain(["-c", "8192", "-b", "8192", "-ub", "8192", "-t", &kerne, "-tb", &kerne])
        .map(String::from)
        .collect();
    a.push(if m.aufgabe == Aufgabe::Embedding { "--embeddings" } else { "--reranking" }.into());
    if pause_min > 0 {
        a.extend(["--sleep-idle-seconds".into(), (pause_min * 60).to_string()]);
    }
    a
}

#[cfg(test)]
mod tests {
    use super::*;

    fn modell(aufgabe: Aufgabe, id: &str) -> Hilfsmodell {
        Hilfsmodell { aufgabe, id: id.into(), datei: format!(r"D:\{id}.gguf").into() }
    }

    #[test]
    fn modell_nach_name() {
        let alle =
            [modell(Aufgabe::Reranker, "bge-m3-rerank"), modell(Aufgabe::Embedding, "bge-m3-large"), modell(Aufgabe::Embedding, "bge-m3")];
        let id = |aufgabe, name: &str| finden(&alle, aufgabe, name).map(|m| m.id);
        assert_eq!(id(Aufgabe::Embedding, "BGE-M3").unwrap(), "bge-m3", "der genaue Name geht vor");
        assert_eq!(id(Aufgabe::Embedding, "bge-m3-l").unwrap(), "bge-m3-large");
        assert_eq!(id(Aufgabe::Reranker, "").unwrap(), "bge-m3-rerank");
        assert!(id(Aufgabe::Embedding, "nomic").unwrap_err().contains("bge-m3-large, bge-m3"));
        assert!(finden(&alle[..1], Aufgabe::Embedding, "").unwrap_err().starts_with("Kein Embedding-Modell"));
    }

    #[test]
    fn immer_auf_der_cpu() {
        let a = argumente(&modell(Aufgabe::Reranker, "r"), 30).join(" ");
        assert!(a.contains("-dev none -ngl 0") && a.contains("--port 1242") && a.contains("--reranking"), "{a}");
        assert!(a.ends_with("--sleep-idle-seconds 1800"), "{a}");
        let a = argumente(&modell(Aufgabe::Embedding, "e"), 0).join(" ");
        assert!(a.ends_with("--embeddings"), "nie entladen: {a}");
    }
}
