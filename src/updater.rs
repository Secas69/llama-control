//! llama.cpp installieren und aktualisieren: installierte Fassung, neuestes GitHub-Release (b-Tags) passend
//! zur Grafikkarte, Aenderungen dazwischen, Download und Installation in den llama.cpp-Ordner.

use crate::konfig::{self, llama_ordner};
use crate::laden::{self, Paket};
use crate::system;
use crate::vorgang::Vorgang;
use serde_json::Value;
use std::path::Path;

const REPO: &str = "ggml-org/llama.cpp";

#[derive(Debug, Clone)]
pub struct Release {
    pub build: u32,
    pub datum: String,
    pub seite: String,
    /// CUDA-Laufzeit (nur wenn sie im Ordner fehlt), dann llama.cpp selbst
    pub pakete: Vec<Paket>,
    /// „CUDA 13.5“ oder „Vulkan“
    pub variante: String,
}

impl Release {
    pub fn groesse_mb(&self) -> u64 {
        self.pakete.iter().map(|p| p.groesse).sum::<u64>() / 1_048_576
    }
}

#[derive(Debug, Clone)]
pub struct Eintrag {
    pub datum: String,
    pub autor: String,
    pub text: String,
}

/// Fuer `LlamaControl.exe --update-pruefen`: Pruefung ohne Fenster
pub fn pruefen_text() -> String {
    let lokal = lokaler_build();
    let mut t = format!("installiert: {}\n", lokal.map(|b| format!("b{b}")).unwrap_or("nein".into()));
    match neueste_version() {
        Ok(Some(n)) => {
            let dateien: Vec<&str> = n.pakete.iter().map(|p| p.name.as_str()).collect();
            t += &format!("neueste: b{} vom {} ({}: {}, {} MB)\n", n.build, n.datum, n.variante, dateien.join(" + "), n.groesse_mb());
            if let Some(b) = lokal.filter(|b| *b < n.build) {
                match changelog(b, n.build) {
                    Ok(e) => t += &format!("Änderungen: {} Commits, neueste: {}\n", e.len(), e.first().map_or("", |x| x.text.as_str())),
                    Err(e) => t += &format!("Changelog-Fehler: {e}\n"),
                }
            }
        }
        Ok(None) => t += "kein passendes Release\n",
        Err(e) => t += &format!("Fehler: {e}\n"),
    }
    t
}

/// Build der installierten llama-server.exe (llama-server --version)
pub fn lokaler_build() -> Option<u32> {
    let server = system::llama_server_finden()?;
    let aus = system::befehl(&server).arg("--version").output().ok()?;
    let text = format!("{}{}", String::from_utf8_lossy(&aus.stdout), String::from_utf8_lossy(&aus.stderr));
    regex::Regex::new(r"build\s+(\d+)").ok()?.captures(&text).and_then(|c| c[1].parse().ok()).or_else(lokaler_build_aus_zip)
}

fn lokaler_build_aus_zip() -> Option<u32> {
    let re = regex::Regex::new(r"(?i)llama-b(\d+)-bin-win").ok()?;
    std::fs::read_dir(llama_ordner())
        .ok()?
        .flatten()
        .filter_map(|e| re.captures(&e.file_name().to_string_lossy()).and_then(|c| c[1].parse().ok()))
        .max()
}

/// Hauptversion der CUDA-Laufzeit (cudart64_13.dll) in diesem Ordner
fn cuda_laufzeit(ordner: &Path) -> Option<u32> {
    let re = regex::Regex::new(r"(?i)^cudart64_(\d+)\.dll$").ok()?;
    std::fs::read_dir(ordner).ok()?.flatten().filter_map(|e| re.captures(&e.file_name().to_string_lossy())?[1].parse().ok()).max()
}

/// Pakete fuer diesen Rechner: CUDA in der hoechsten Fassung, die der Treiber kann, sonst Vulkan.
/// Innerhalb einer Hauptversion laufen neuere CUDA-Fassungen auch mit etwas aelteren Treibern.
fn pakete_waehlen(alle: &[Paket], build: u32, treiber: Option<u32>, laufzeit: Option<u32>) -> Option<(Vec<Paket>, String)> {
    let finden = |name: String| alle.iter().find(|p| p.name == name).cloned();
    let re = regex::Regex::new(&format!(r"^llama-b{build}-bin-win-cuda-(\d+)\.(\d+)-x64\.zip$")).ok()?;
    // Antwortet NVML gerade nicht, zaehlt die vorhandene Laufzeit: nie still auf Vulkan wechseln
    let cuda = treiber.or(laufzeit).and_then(|grenze| {
        let versionen = alle.iter().filter_map(|p| re.captures(&p.name)).filter_map(|c| Some((c[1].parse().ok()?, c[2].parse().ok()?)));
        versionen.filter(|(haupt, _): &(u32, u32)| *haupt <= grenze).max()
    });
    let Some((haupt, neben)) = cuda else {
        return Some((vec![finden(format!("llama-b{build}-bin-win-vulkan-x64.zip"))?], "Vulkan".into()));
    };
    let mut pakete = vec![finden(format!("llama-b{build}-bin-win-cuda-{haupt}.{neben}-x64.zip"))?];
    if laufzeit != Some(haupt) {
        pakete.insert(0, finden(format!("cudart-llama-bin-win-cuda-{haupt}.{neben}-x64.zip"))?);
    }
    Some((pakete, format!("CUDA {haupt}.{neben}")))
}

pub fn neueste_version() -> Result<Option<Release>, String> {
    // zum Testen der Installation ohne grossen Download: eine bestimmte Fassung nehmen
    #[cfg(debug_assertions)]
    if let Ok(tag) = std::env::var("LLAMA_TEST_FASSUNG") {
        return Ok(release_lesen(&laden::github(REPO, &format!("releases/tags/{tag}"))?));
    }
    let liste = laden::github(REPO, "releases?per_page=20")?;
    Ok(liste.as_array().into_iter().flatten().find_map(release_lesen))
}

fn release_lesen(r: &Value) -> Option<Release> {
    let build: u32 = r.get("tag_name")?.as_str()?.strip_prefix('b')?.parse().ok()?;
    let (pakete, variante) = pakete_waehlen(&laden::pakete(r), build, system::cuda_version(), cuda_laufzeit(&llama_ordner()))?;
    Some(Release {
        build,
        datum: r.get("published_at").and_then(|d| d.as_str()).unwrap_or("").chars().take(10).collect(),
        seite: r.get("html_url").and_then(|u| u.as_str()).unwrap_or("").to_string(),
        pakete,
        variante,
    })
}

pub fn changelog(von: u32, bis: u32) -> Result<Vec<Eintrag>, String> {
    let d = laden::github(REPO, &format!("compare/b{von}...b{bis}"))?;
    let mut v = Vec::new();
    for c in d.get("commits").and_then(|c| c.as_array()).into_iter().flatten() {
        let info = c.get("commit");
        let text = info.and_then(|i| i.get("message")).and_then(|m| m.as_str()).unwrap_or("").lines().next().unwrap_or("").to_string();
        let autor = info.and_then(|i| i.get("author"));
        v.push(Eintrag {
            datum: autor.and_then(|a| a.get("date")).and_then(|d| d.as_str()).unwrap_or("").chars().take(10).collect(),
            autor: autor.and_then(|a| a.get("name")).and_then(|n| n.as_str()).unwrap_or("?").to_string(),
            text,
        });
    }
    v.reverse();
    Ok(v)
}

/// Alle Pakete des Release laden; gibt die Pfade in derselben Reihenfolge zurueck
pub fn herunterladen(r: &Release, v: &Vorgang) -> Result<Vec<std::path::PathBuf>, String> {
    let ordner = konfig::daten_ordner().join("updates");
    r.pakete
        .iter()
        .map(|p| {
            v.schritt(format!("{} wird geladen …", p.name));
            laden::holen(p, &ordner, &|g, t| v.fortschritt(g, t))
        })
        .collect()
}

/// Entpackt die Pakete in den llama.cpp-Ordner; die alte exe bleibt als .alt und kommt nach einem Fehler zurueck
pub fn installieren(pakete: &[std::path::PathBuf]) -> Result<(), String> {
    installieren_nach(pakete, &llama_ordner())
}

fn installieren_nach(pakete: &[std::path::PathBuf], ziel: &Path) -> Result<(), String> {
    std::fs::create_dir_all(ziel).map_err(|e| format!("{}: {e}", ziel.display()))?;
    let server = ziel.join("llama-server.exe");
    let alt = ziel.join("llama-server.exe.alt");
    let gesichert = server.exists();
    if gesichert {
        std::fs::rename(&server, &alt).map_err(|e| format!("llama-server.exe lässt sich nicht ersetzen: {e}"))?;
    }
    pakete.iter().try_for_each(|p| laden::zip_entpacken(p, ziel)).inspect_err(|_| {
        if gesichert {
            let _ = std::fs::rename(&alt, &server);
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn installieren_ersetzt_und_stellt_bei_fehler_wieder_her() {
        let ordner = std::env::temp_dir().join(format!("llama_control_update_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&ordner);
        std::fs::create_dir_all(&ordner).unwrap();
        let ziel = ordner.join("neu angelegt");
        let server = ziel.join("llama-server.exe");
        let lesen = |p: &Path| std::fs::read_to_string(p).unwrap();
        let packen = |name: &str, datei: &str, inhalt: &str| {
            let pfad = ordner.join(name);
            let mut w = zip::ZipWriter::new(std::fs::File::create(&pfad).unwrap());
            w.start_file(datei, zip::write::SimpleFileOptions::default()).unwrap();
            w.write_all(inhalt.as_bytes()).unwrap();
            w.finish().unwrap();
            pfad
        };
        // Erstinstallation in einen Ordner, den es noch nicht gibt, aus zwei Paketen
        let pakete = [packen("cudart.zip", "cudart64_13.dll", "dll"), packen("llama.zip", "llama-server.exe", "eins")];
        installieren_nach(&pakete, &ziel).unwrap();
        assert_eq!(lesen(&server), "eins");
        assert_eq!(cuda_laufzeit(&ziel), Some(13));
        assert!(!ziel.join("llama-server.exe.alt").exists());

        let zip = packen("llama2.zip", "llama-server.exe", "zwei");
        installieren_nach(std::slice::from_ref(&zip), &ziel).unwrap();
        assert_eq!(lesen(&server), "zwei");
        assert_eq!(lesen(&ziel.join("llama-server.exe.alt")), "eins");

        // beschaedigter Inhalt: die vorhandene Fassung muss danach wieder da sein
        let mut bytes = std::fs::read(&zip).unwrap();
        let i = bytes.windows(3).position(|b| b == b"exe").unwrap() + 3;
        bytes[i] ^= 0xff;
        std::fs::write(&zip, bytes).unwrap();
        assert!(installieren_nach(&[zip], &ziel).is_err());
        assert_eq!(lesen(&server), "zwei");
        std::fs::remove_dir_all(&ordner).unwrap();
    }

    #[test]
    fn passende_pakete() {
        let alle: Vec<Paket> = [
            "cudart-llama-bin-win-cuda-12.4-x64.zip",
            "cudart-llama-bin-win-cuda-13.5-x64.zip",
            "llama-b7-bin-win-cuda-12.4-x64.zip",
            "llama-b7-bin-win-cuda-13.5-arm64.zip",
            "llama-b7-bin-win-cuda-13.5-x64.zip",
            "llama-b7-bin-win-vulkan-x64.zip",
        ]
        .map(|name| Paket { name: name.into(), ..Default::default() })
        .into();
        let waehlen = |treiber, laufzeit| {
            let (p, variante) = pakete_waehlen(&alle, 7, treiber, laufzeit).unwrap();
            (p.into_iter().map(|p| p.name).collect::<Vec<_>>(), variante)
        };
        // Erstinstallation braucht die Laufzeit, ein Update nicht
        assert_eq!(waehlen(Some(13), None), (vec![alle[1].name.clone(), alle[4].name.clone()], "CUDA 13.5".into()));
        assert_eq!(waehlen(Some(13), Some(13)).0, [alle[4].name.clone()]);
        // alter Treiber; keine NVIDIA-Karte; Karte antwortet gerade nicht
        assert_eq!(waehlen(Some(12), None).0, [alle[0].name.clone(), alle[2].name.clone()]);
        assert_eq!(waehlen(None, None), (vec![alle[5].name.clone()], "Vulkan".into()));
        assert_eq!(waehlen(None, Some(13)).1, "CUDA 13.5");
        assert!(pakete_waehlen(&[], 7, Some(13), None).is_none());
    }
}
