//! Dateiwerkzeuge fuer den Chat, die an einen Ordner gebunden sind: `LlamaControl.exe --arbeitsordner <Ordner>` ist ein
//! MCP-Server (stdio), den llama-server startet. Die eingebauten Werkzeuge von llama.cpp kennen keine solche Grenze.
//! Jeder Pfad geht durch `Arbeitsordner::pfad`. Es gibt bewusst kein Loeschen und keine Befehle.

use crate::{felder, mcp};
use serde_json::{Value, json};
use std::path::{Component, Path, PathBuf};

/// so viel Text geht hoechstens an das Modell
const MAX_ZEICHEN: usize = 60_000;
const MAX_EINTRAEGE: usize = 500;

pub fn lauf(ordner: &Path) {
    let offen = Arbeitsordner::oeffnen(ordner);
    mcp::bedienen(|methode, parameter| {
        Ok(match methode {
            "initialize" => mcp::begruessung(
                parameter,
                "arbeitsordner",
                "Files of the user's working folder. Paths are relative to it; nothing outside is reachable.",
            ),
            "ping" => json!({}),
            "tools/list" => json!({"tools": werkzeuge()}),
            "tools/call" => {
                let ergebnis = offen.as_ref().map_err(Clone::clone);
                let ergebnis = ergebnis.and_then(|o| o.aufrufen(felder::text(parameter, "name"), &parameter["arguments"]));
                let (text, fehler) = match ergebnis {
                    Ok(t) => (t, false),
                    Err(e) => (e, true),
                };
                json!({"content": [{"type": "text", "text": text}], "isError": fehler})
            }
            _ => return Err(format!("Methode unbekannt: {methode}")),
        })
    });
}

fn werkzeuge() -> Value {
    let text = |beschreibung: &str| json!({"type": "string", "description": beschreibung});
    let pfad = text("Path relative to the working folder, e.g. src/main.py");
    let lesend = json!({"readOnlyHint": true});
    json!([
        {"name": "list_files", "description": "List the files in the working folder, including subfolders.", "annotations": lesend,
         "inputSchema": {"type": "object", "properties": {"path": text("Subfolder; empty for the whole working folder")}}},
        {"name": "read_file", "description": "Read a text file of the working folder.", "annotations": lesend,
         "inputSchema": {"type": "object", "properties": {"path": pfad}, "required": ["path"]}},
        {"name": "search_files", "description": "Find lines containing a text in the files of the working folder.", "annotations": lesend,
         "inputSchema": {"type": "object", "properties": {"text": text("Text to find, case-insensitive")}, "required": ["text"]}},
        {"name": "write_file", "description": "Create a text file in the working folder or replace its whole content.",
         "inputSchema": {"type": "object", "properties": {"path": pfad, "content": text("The complete new content")}, "required": ["path", "content"]}},
        {"name": "edit_file", "description": "Replace one passage of a text file. old_text must occur exactly once.",
         "inputSchema": {"type": "object", "properties": {"path": pfad, "old_text": text("Exact text to replace"), "new_text": text("New text")},
            "required": ["path", "old_text", "new_text"]}},
    ])
}

struct Arbeitsordner {
    /// aufgeloest, ohne Verknuepfungen
    wurzel: PathBuf,
    /// so, wie er angegeben wurde; kann anders heissen (Kurzname wie RUNNER~1, Verknuepfung)
    angegeben: PathBuf,
}

impl Arbeitsordner {
    fn oeffnen(ordner: &Path) -> Result<Self, String> {
        std::fs::create_dir_all(ordner).map_err(|e| e.to_string())?;
        let angegeben = std::path::absolute(ordner).map_err(|e| e.to_string())?;
        Ok(Arbeitsordner { wurzel: ordner.canonicalize().map_err(|e| e.to_string())?, angegeben })
    }

    /// Der einzige Weg von einer Angabe des Modells zu einer Datei
    fn pfad(&self, angabe: &str) -> Result<PathBuf, String> {
        let verboten = || format!("Not allowed: {angabe} is outside the working folder.");
        let mut rest = angabe.trim().replace('/', "\\");
        // ganze Pfade sind recht, solange sie in den Ordner zeigen
        for wurzel in [&self.wurzel, &self.angegeben] {
            let wurzel = wurzel.to_string_lossy();
            let wurzel = wurzel.trim_start_matches(r"\\?\").trim_end_matches('\\');
            if rest.get(..wurzel.len()).is_some_and(|a| a.eq_ignore_ascii_case(wurzel))
                && matches!(rest.as_bytes().get(wurzel.len()), None | Some(b'\\'))
            {
                rest = rest[wurzel.len()..].trim_start_matches('\\').to_string();
                break;
            }
        }
        // ein Doppelpunkt stuende fuer ein Laufwerk oder einen versteckten Datenstrom
        let erlaubt = |c: Component| matches!(c, Component::Normal(_) | Component::CurDir);
        if rest.contains(':') || !Path::new(&rest).components().all(erlaubt) {
            return Err(verboten());
        }
        let ziel = self.wurzel.join(&rest);
        // eine Verknuepfung darf nicht hinausfuehren: der vorhandene Teil muss aufgeloest noch im Ordner liegen
        let vorhanden = ziel.ancestors().find(|p| p.symlink_metadata().is_ok()).unwrap_or(&self.wurzel);
        let echt = vorhanden.canonicalize().map_err(|_| verboten())?;
        if echt.starts_with(&self.wurzel) { Ok(ziel) } else { Err(verboten()) }
    }

    fn aufrufen(&self, name: &str, a: &Value) -> Result<String, String> {
        let angabe = |feld: &str| a.get(feld).and_then(Value::as_str).ok_or(format!("Missing argument: {feld}"));
        let lesen = |pfad: &Path| std::fs::read_to_string(pfad).map_err(|e| format!("Cannot read the file: {e}"));
        match name {
            "list_files" => {
                let dateien = self.dateien(&self.pfad(felder::text(a, "path"))?);
                Ok(if dateien.is_empty() { "The folder is empty.".into() } else { dateien.join("\n") })
            }
            "read_file" => Ok(gekuerzt(lesen(&self.pfad(angabe("path")?)?)?)),
            "search_files" => self.suchen(&angabe("text")?.to_lowercase()),
            "write_file" => self.schreiben(angabe("path")?, angabe("content")?),
            "edit_file" => {
                let (pfad, alt) = (angabe("path")?, angabe("old_text")?);
                let inhalt = lesen(&self.pfad(pfad)?)?;
                match inhalt.matches(alt).count() {
                    1 if !alt.is_empty() => self.schreiben(pfad, &inhalt.replacen(alt, angabe("new_text")?, 1)),
                    n => Err(format!("old_text must occur exactly once, found {n} times. Nothing was changed.")),
                }
            }
            _ => Err(format!("Unknown tool: {name}")),
        }
    }

    fn schreiben(&self, angabe: &str, inhalt: &str) -> Result<String, String> {
        let pfad = self.pfad(angabe)?;
        if let Some(o) = pfad.parent() {
            std::fs::create_dir_all(o).map_err(|e| e.to_string())?;
        }
        std::fs::write(&pfad, inhalt).map_err(|e| format!("Cannot write the file: {e}"))?;
        Ok(format!("Wrote {} ({} bytes).", self.kurz(&pfad), inhalt.len()))
    }

    fn kurz(&self, pfad: &Path) -> String {
        pfad.strip_prefix(&self.wurzel).unwrap_or(pfad).to_string_lossy().replace('\\', "/")
    }

    /// Dateien darunter; Verknuepfungen werden nicht verfolgt
    fn dateien(&self, ordner: &Path) -> Vec<String> {
        let (mut offen, mut aus) = (vec![ordner.to_path_buf()], Vec::new());
        while let Some(o) = offen.pop() {
            for e in std::fs::read_dir(o).into_iter().flatten().flatten() {
                match e.file_type() {
                    Ok(t) if t.is_symlink() => {}
                    Ok(t) if t.is_dir() => offen.push(e.path()),
                    _ => aus.push(self.kurz(&e.path())),
                }
                if aus.len() >= MAX_EINTRAEGE {
                    return aus;
                }
            }
        }
        aus.sort();
        aus
    }

    fn suchen(&self, gesucht: &str) -> Result<String, String> {
        let mut treffer = Vec::new();
        for datei in self.dateien(&self.wurzel) {
            let Ok(inhalt) = std::fs::read_to_string(self.wurzel.join(&datei)) else { continue };
            let zeilen = inhalt.lines().enumerate().filter(|(_, z)| z.to_lowercase().contains(gesucht));
            treffer.extend(zeilen.map(|(nr, z)| format!("{datei}:{}: {}", nr + 1, z.trim())).take(50));
        }
        Ok(if treffer.is_empty() { "No matches.".into() } else { gekuerzt(treffer.join("\n")) })
    }
}

fn gekuerzt(text: String) -> String {
    match text.char_indices().nth(MAX_ZEICHEN) {
        Some((ende, _)) => format!("{}\n[… truncated]", &text[..ende]),
        None => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kein_weg_fuehrt_aus_dem_ordner() {
        let basis = std::env::temp_dir().join(format!("llama_control_arbeit_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&basis);
        std::fs::create_dir_all(basis.join("nebenan")).unwrap();
        std::fs::write(basis.join("geheim.txt"), "geheim").unwrap();
        // gleicher Anfang, anderer Ordner
        std::fs::create_dir_all(basis.join("arbeit2")).unwrap();
        let o = Arbeitsordner::oeffnen(&basis.join("arbeit")).unwrap();
        let ruf = |name: &str, a: Value| o.aufrufen(name, &a);

        ruf("write_file", json!({"path": "a/b.txt", "content": "eins zwei"})).unwrap();
        ruf("edit_file", json!({"path": "a\\b.txt", "old_text": "zwei", "new_text": "drei"})).unwrap();
        assert_eq!(ruf("read_file", json!({"path": "a/b.txt"})).unwrap(), "eins drei");
        let ganz = basis.join("arbeit").join("a").join("b.txt");
        assert_eq!(ruf("read_file", json!({"path": ganz})).unwrap(), "eins drei");
        assert_eq!(ruf("list_files", json!({})).unwrap(), "a/b.txt");
        assert_eq!(ruf("search_files", json!({"text": "DREI"})).unwrap(), "a/b.txt:1: eins drei");
        assert!(ruf("edit_file", json!({"path": "a/b.txt", "old_text": "fehlt", "new_text": ""})).is_err());

        // eine Verknuepfung nach draussen, wie sie jemand im Ordner liegen haben koennte
        let bruecke = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .args([basis.join("arbeit").join("bruecke"), basis.join("nebenan")])
            .output()
            .unwrap();
        assert!(bruecke.status.success());
        let geheim = basis.join("geheim.txt").to_string_lossy().into_owned();
        let daneben = basis.join("arbeit2").join("x.txt").to_string_lossy().into_owned();
        let wege = [
            "../geheim.txt",
            "a/../../geheim.txt",
            "..\\geheim.txt",
            &geheim,
            &daneben,
            "\\\\?\\C:\\x.txt",
            "\\\\server\\x\\y",
            "/x.txt",
            "C:x.txt",
            "a/b.txt:strom",
            "bruecke/neu.txt",
            "bruecke/tief/neu.txt",
        ];
        for weg in wege {
            assert!(ruf("write_file", json!({"path": weg, "content": "x"})).unwrap_err().contains("Not allowed"), "{weg}");
            assert!(ruf("read_file", json!({"path": weg})).unwrap_err().contains("Not allowed"), "{weg}");
        }
        assert_eq!(std::fs::read_to_string(basis.join("geheim.txt")).unwrap(), "geheim");
        assert_eq!(std::fs::read_dir(basis.join("nebenan")).unwrap().count(), 0);
        std::fs::remove_dir(basis.join("arbeit").join("bruecke")).unwrap(); // nur die Verknuepfung
        std::fs::remove_dir_all(&basis).unwrap();
    }
}
