//! Pakete von GitHub laden, Pruefsumme vergleichen und entpacken (llama.cpp, uv, ComfyUI).

use crate::netz;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

/// Fortschritt: (fertig, gesamt) in Bytes; gesamt = 0, wenn unbekannt
pub type Fortschritt<'a> = &'a dyn Fn(u64, u64);

/// Eine Datei eines GitHub-Release
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Paket {
    pub name: String,
    pub url: String,
    pub groesse: u64,
    /// SHA-256, wie GitHub sie nennt
    pub sha256: Option<String>,
}

pub fn github(repo: &str, pfad: &str) -> Result<Value, String> {
    let url = format!("https://api.github.com/repos/{repo}/{pfad}");
    let agent = netz::agent(Duration::from_secs(30));
    let mut r = agent.get(&url).header("Accept", "application/vnd.github+json").call().map_err(|e| e.to_string())?;
    r.body_mut().read_json().map_err(|e| e.to_string())
}

/// Alle Dateien eines Release
pub fn pakete(release: &Value) -> Vec<Paket> {
    let text = |a: &Value, k: &str| a.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
    let liste = release.get("assets").and_then(|a| a.as_array()).map_or(&[][..], Vec::as_slice);
    liste
        .iter()
        .map(|a| Paket {
            name: text(a, "name"),
            url: text(a, "browser_download_url"),
            groesse: a.get("size").and_then(|g| g.as_u64()).unwrap_or(0),
            sha256: text(a, "digest").strip_prefix("sha256:").map(str::to_string),
        })
        .collect()
}

/// Laedt das Paket nach `ordner`. Liegt es dort schon unversehrt, wird es genommen.
pub fn holen(p: &Paket, ordner: &Path, fortschritt: Fortschritt) -> Result<PathBuf, String> {
    let soll = p.sha256.as_deref().ok_or_else(|| format!("{}: GitHub nennt keine Prüfsumme, deshalb nicht geladen.", p.name))?;
    let ziel = ordner.join(&p.name);
    if ziel.exists() && pruefsumme(&ziel).is_ok_and(|s| s.eq_ignore_ascii_case(soll)) {
        return Ok(ziel);
    }
    std::fs::create_dir_all(ordner).map_err(|e| e.to_string())?;
    let teil = ordner.join(format!("{}.teil", p.name));
    let ergebnis = herunterladen(p, &teil, fortschritt).and_then(|ist| {
        if ist.eq_ignore_ascii_case(soll) {
            Ok(())
        } else {
            Err(format!("{}: Prüfsumme stimmt nicht, die Datei wurde verworfen.", p.name))
        }
    });
    if let Err(e) = ergebnis {
        let _ = std::fs::remove_file(&teil);
        return Err(e);
    }
    std::fs::rename(&teil, &ziel).map_err(|e| e.to_string())?;
    Ok(ziel)
}

/// Schreibt die Datei und gibt ihre Pruefsumme zurueck
fn herunterladen(p: &Paket, teil: &Path, fortschritt: Fortschritt) -> Result<String, String> {
    let mut r = netz::agent(Duration::from_secs(4 * 3600)).get(&p.url).call().map_err(|e| format!("Download fehlgeschlagen: {e}"))?;
    let mut leser = r.body_mut().with_config().limit(8 * 1024 * 1024 * 1024).reader();
    let mut datei = std::fs::File::create(teil).map_err(|e| e.to_string())?;
    let mut summe = Sha256::new();
    let mut puffer = vec![0u8; 256 * 1024];
    let mut geladen = 0u64;
    loop {
        let n = leser.read(&mut puffer).map_err(|e| format!("Download abgebrochen: {e}"))?;
        if n == 0 {
            return Ok(hex(&summe.finalize()));
        }
        datei.write_all(&puffer[..n]).map_err(|e| e.to_string())?;
        summe.update(&puffer[..n]);
        geladen += n as u64;
        fortschritt(geladen, p.groesse);
    }
}

pub fn pruefsumme(pfad: &Path) -> Result<String, String> {
    let mut f = std::fs::File::open(pfad).map_err(|e| e.to_string())?;
    let mut summe = Sha256::new();
    let mut puffer = vec![0u8; 1024 * 1024];
    loop {
        match f.read(&mut puffer).map_err(|e| e.to_string())? {
            0 => return Ok(hex(&summe.finalize())),
            n => summe.update(&puffer[..n]),
        }
    }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn zip_entpacken(zip: &Path, ziel: &Path) -> Result<(), String> {
    let datei = std::fs::File::open(zip).map_err(|e| e.to_string())?;
    zip::ZipArchive::new(datei).map_err(|e| e.to_string())?.extract(ziel).map_err(|e| e.to_string())
}

/// 7z-Archiv entpacken (ComfyUI); Eintraege, die aus dem Zielordner hinausfuehren, werden abgelehnt
pub fn siebenz_entpacken(archiv: &Path, ziel: &Path, fortschritt: Fortschritt) -> Result<(), String> {
    let gesamt: u64 = sevenz_rust2::Archive::open(archiv).map_err(|e| e.to_string())?.files.iter().map(|f| f.size()).sum();
    let fertig = std::cell::Cell::new(0u64);
    sevenz_rust2::decompress_file_with_extract_fn(archiv, ziel, |eintrag, leser, pfad| {
        if !sicherer_pfad(Path::new(eintrag.name())) {
            return Err(sevenz_rust2::Error::Other(format!("unzulässiger Pfad im Archiv: {}", eintrag.name()).into()));
        }
        fertig.set(fertig.get() + eintrag.size());
        fortschritt(fertig.get(), gesamt);
        sevenz_rust2::default_entry_extract_fn(eintrag, leser, pfad)
    })
    .map_err(|e| e.to_string())
}

fn sicherer_pfad(p: &Path) -> bool {
    p.components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pakete_lesen() {
        let r = serde_json::json!({"assets": [
            {"name": "a.zip", "browser_download_url": "https://x/a.zip", "size": 5, "digest": "sha256:ab"},
            {"name": "b.zip", "digest": null},
        ]});
        let p = pakete(&r);
        assert_eq!((p[0].name.as_str(), p[0].groesse, p[0].sha256.as_deref()), ("a.zip", 5, Some("ab")));
        assert_eq!(p[1].sha256, None);
        assert!(holen(&p[1], Path::new("."), &|_, _| {}).unwrap_err().contains("keine Prüfsumme"));
    }

    #[test]
    fn vorhandene_datei_nur_mit_richtiger_pruefsumme() {
        let ordner = std::env::temp_dir().join(format!("llama_control_laden_{}", std::process::id()));
        std::fs::create_dir_all(&ordner).unwrap();
        std::fs::write(ordner.join("a.zip"), "abc").unwrap();
        let summe = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(pruefsumme(&ordner.join("a.zip")).unwrap(), summe);
        let mut p = Paket { name: "a.zip".into(), url: "http://127.0.0.1:1/".into(), groesse: 3, sha256: Some(summe.into()) };
        assert_eq!(holen(&p, &ordner, &|_, _| {}).unwrap(), ordner.join("a.zip"));
        p.sha256 = Some("00".into());
        assert!(holen(&p, &ordner, &|_, _| {}).is_err(), "falsche Summe: neu laden, nicht einfach nehmen");
        std::fs::remove_dir_all(&ordner).unwrap();
    }

    #[test]
    fn herunterladen_mit_pruefung() {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let url = format!("http://{}/a.bin", server.server_addr().to_ip().unwrap());
        std::thread::spawn(move || {
            for r in server.incoming_requests() {
                let _ = r.respond(tiny_http::Response::from_data(vec![7u8; 700_000]));
            }
        });
        let ordner = std::env::temp_dir().join(format!("llama_control_netz_{}", std::process::id()));
        let summe = hex(&Sha256::digest(vec![7u8; 700_000]));
        let mut p = Paket { name: "a.bin".into(), url, groesse: 700_000, sha256: Some("00".into()) };
        assert!(holen(&p, &ordner, &|_, _| {}).unwrap_err().contains("Prüfsumme stimmt nicht"));
        assert_eq!(std::fs::read_dir(&ordner).unwrap().count(), 0, "falsche Datei darf nicht liegen bleiben");
        p.sha256 = Some(summe.to_uppercase());
        let letzter = std::cell::Cell::new((0, 0));
        let ziel = holen(&p, &ordner, &|g, t| letzter.set((g, t))).unwrap();
        assert_eq!(std::fs::metadata(ziel).unwrap().len(), 700_000);
        assert_eq!(letzter.get(), (700_000, 700_000));
        std::fs::remove_dir_all(&ordner).unwrap();
    }

    #[test]
    fn pfade_im_archiv() {
        assert!(sicherer_pfad(Path::new("ComfyUI/main.py")));
        assert!(!sicherer_pfad(Path::new("../x")));
        assert!(!sicherer_pfad(Path::new(r"C:\x")));
        assert!(!sicherer_pfad(Path::new(r"a\..\..\x")));
    }
}
