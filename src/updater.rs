//! llama.cpp-Updater: lokale Build-Nummer, neuestes GitHub-Release (b-Tags),
//! Changelog, Download und Installation in den llama.cpp-Ordner.

use crate::konfig::llama_ordner;
use crate::{netz, system};
use std::io::{Read, Write};
use std::path::Path;
use std::time::Duration;

const REPO: &str = "ggml-org/llama.cpp";
const CUDA: &str = "cuda-13.5";

#[derive(Debug, Clone)]
pub struct Release {
    pub build: u32,
    pub datum: String,
    pub zip_name: String,
    pub zip_url: String,
    pub seite: String,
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
    let mut t = format!("installiert: {}\n", lokal.map(|b| format!("b{b}")).unwrap_or("unbekannt".into()));
    match neueste_version() {
        Ok(Some(n)) => {
            t += &format!("neueste: b{} vom {} ({})\n", n.build, n.datum, n.zip_name);
            if let Some(b) = lokal.filter(|b| *b < n.build) {
                match changelog(b, n.build) {
                    Ok(e) => {
                        t += &format!("Änderungen: {} Commits, neueste: {}\n", e.len(), e.first().map(|x| x.text.as_str()).unwrap_or(""))
                    }
                    Err(e) => t += &format!("Changelog-Fehler: {e}\n"),
                }
            }
        }
        Ok(None) => t += "kein passendes Release\n",
        Err(e) => t += &format!("Fehler: {e}\n"),
    }
    t
}

fn api(pfad: &str) -> Result<serde_json::Value, String> {
    let url = format!("https://api.github.com/repos/{REPO}/{pfad}");
    let mut r =
        netz::agent(Duration::from_secs(30)).get(&url).header("Accept", "application/vnd.github+json").call().map_err(|e| e.to_string())?;
    r.body_mut().read_json::<serde_json::Value>().map_err(|e| e.to_string())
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

pub fn neueste_version() -> Result<Option<Release>, String> {
    let liste = api("releases?per_page=20")?;
    let re = regex::Regex::new(r"^b(\d+)$").unwrap();
    for r in liste.as_array().into_iter().flatten() {
        let tag = r.get("tag_name").and_then(|t| t.as_str()).unwrap_or("");
        let Some(c) = re.captures(tag) else { continue };
        let build: u32 = c[1].parse().unwrap_or(0);
        let zip_name = format!("llama-b{build}-bin-win-{CUDA}-x64.zip");
        let asset = r
            .get("assets")
            .and_then(|a| a.as_array())
            .and_then(|a| a.iter().find(|x| x.get("name").and_then(|n| n.as_str()) == Some(&zip_name)));
        let Some(asset) = asset else { continue };
        return Ok(Some(Release {
            build,
            datum: r.get("published_at").and_then(|d| d.as_str()).unwrap_or("").chars().take(10).collect(),
            zip_url: asset.get("browser_download_url").and_then(|u| u.as_str()).unwrap_or("").to_string(),
            zip_name,
            seite: r.get("html_url").and_then(|u| u.as_str()).unwrap_or("").to_string(),
        }));
    }
    Ok(None)
}

pub fn changelog(von: u32, bis: u32) -> Result<Vec<Eintrag>, String> {
    let d = api(&format!("compare/b{von}...b{bis}"))?;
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

/// Laedt nach updates\<zip>; fortschritt(geladen, gesamt)
pub fn herunterladen(url: &str, ziel: &Path, fortschritt: impl Fn(u64, u64)) -> Result<(), String> {
    if let Some(o) = ziel.parent() {
        std::fs::create_dir_all(o).map_err(|e| e.to_string())?;
    }
    let teil = ziel.with_extension("teil");
    let mut r = netz::agent(Duration::from_secs(1800)).get(url).call().map_err(|e| e.to_string())?;
    let gesamt = r.headers().get("content-length").and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok()).unwrap_or(0);
    let mut leser = r.body_mut().with_config().limit(4 * 1024 * 1024 * 1024).reader();
    let mut datei = std::fs::File::create(&teil).map_err(|e| e.to_string())?;
    let mut puffer = vec![0u8; 256 * 1024];
    let mut geladen = 0u64;
    loop {
        let n = leser.read(&mut puffer).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        datei.write_all(&puffer[..n]).map_err(|e| e.to_string())?;
        geladen += n as u64;
        fortschritt(geladen, gesamt);
    }
    drop(datei);
    std::fs::rename(&teil, ziel).map_err(|e| e.to_string())
}

/// Entpackt das Zip in den llama.cpp-Ordner; die alte exe bleibt als .alt und kommt nach einem Fehler zurueck
pub fn installieren(zip: &Path) -> Result<(), String> {
    installieren_nach(zip, llama_ordner())
}

fn installieren_nach(zip: &Path, ziel: &Path) -> Result<(), String> {
    let datei = std::fs::File::open(zip).map_err(|e| e.to_string())?;
    let mut archiv = zip::ZipArchive::new(datei).map_err(|e| e.to_string())?;
    let server = ziel.join("llama-server.exe");
    let alt = ziel.join("llama-server.exe.alt");
    let gesichert = server.exists();
    if gesichert {
        std::fs::rename(&server, &alt).map_err(|e| format!("llama-server.exe lässt sich nicht ersetzen: {e}"))?;
    }
    archiv.extract(ziel).map_err(|e| {
        if gesichert {
            let _ = std::fs::rename(&alt, &server);
        }
        e.to_string()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installieren_ersetzt_und_stellt_bei_fehler_wieder_her() {
        let ordner = std::env::temp_dir().join(format!("llama_control_update_{}", std::process::id()));
        std::fs::create_dir_all(&ordner).unwrap();
        let server = ordner.join("llama-server.exe");
        let lesen = |p: &Path| std::fs::read_to_string(p).unwrap();
        std::fs::write(&server, "alt").unwrap();

        let zip = ordner.join("neu.zip");
        let mut w = zip::ZipWriter::new(std::fs::File::create(&zip).unwrap());
        w.start_file("llama-server.exe", zip::write::SimpleFileOptions::default()).unwrap();
        w.write_all(b"neu").unwrap();
        w.finish().unwrap();
        installieren_nach(&zip, &ordner).unwrap();
        assert_eq!(lesen(&server), "neu");
        assert_eq!(lesen(&ordner.join("llama-server.exe.alt")), "alt");

        // beschaedigter Inhalt: die vorhandene Fassung muss danach wieder da sein
        let mut bytes = std::fs::read(&zip).unwrap();
        let i = bytes.windows(3).position(|b| b == b"exe").unwrap() + 3;
        bytes[i] ^= 0xff;
        std::fs::write(&zip, bytes).unwrap();
        std::fs::write(&server, "vorher").unwrap();
        assert!(installieren_nach(&zip, &ordner).is_err());
        assert_eq!(lesen(&server), "vorher");
        std::fs::remove_dir_all(&ordner).unwrap();
    }
}
