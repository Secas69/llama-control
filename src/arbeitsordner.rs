//! Werkzeuge des Agent-Modus: `LlamaControl.exe --arbeitsordner <Ordner> <Stufe>` ist ein MCP-Server (stdio), den
//! llama-server startet. Alle Stufen arbeiten im selben Ordner. Die Werkzeuge von llama.cpp kennen keine Grenze und
//! bringen im Chat eine zweite, eigene Ordnerwahl mit; deshalb werden sie nicht benutzt.
//! Jeder Pfad geht durch `Arbeitsordner::pfad`, jedes Werkzeug durch `Stufe::erlaubt`.

use crate::{felder, mcp, system};
use serde_json::{Value, json};
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

/// so viel Text geht hoechstens an das Modell
const MAX_ZEICHEN: usize = 60_000;
const MAX_EINTRAEGE: usize = 500;

/// laenger darf ein Befehl nicht laufen
pub const BEFEHL_SEKUNDEN: u64 = 120;

/// Was das Modell darf; die Namen stehen so in einstellungen.json
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Stufe {
    /// lesen und schreiben, aber nur im Arbeitsordner
    Ordner,
    /// ueberall lesen, nirgends schreiben
    Lesen,
    /// ueberall lesen und schreiben, dazu Befehle
    Alles,
}

impl Stufe {
    pub fn aus(name: &str) -> Option<Stufe> {
        match name {
            "ordner" => Some(Stufe::Ordner),
            "lesen" => Some(Stufe::Lesen),
            "alles" => Some(Stufe::Alles),
            _ => None,
        }
    }

    fn erlaubt(self, werkzeug: &str) -> bool {
        match werkzeug {
            "list_files" | "read_file" | "search_files" => true,
            "write_file" | "edit_file" => self != Stufe::Lesen,
            "run_command" => self == Stufe::Alles,
            _ => false,
        }
    }
}

pub fn lauf(ordner: &Path, stufe: Stufe) {
    let offen = Arbeitsordner::oeffnen(ordner, stufe);
    mcp::bedienen(|methode, parameter| {
        Ok(match methode {
            "initialize" => {
                mcp::begruessung(parameter, "arbeitsordner", "Files on the user's PC. Relative paths start at the working folder.")
            }
            "ping" => json!({}),
            "tools/list" => json!({"tools": werkzeuge(ordner, stufe)}),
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

/// Nur die erlaubten; der Ordner steht dabei, damit das Modell ihn kennt und nennen kann
fn werkzeuge(ordner: &Path, stufe: Stufe) -> Vec<Value> {
    let grenze = if stufe == Stufe::Ordner { "Nothing outside is reachable." } else { "Full paths work too." };
    let wo = format!("The working folder is {}; relative paths start there. {grenze}", ordner.display());
    let mut alle = alle_werkzeuge();
    let alle = alle.as_array_mut().map(std::mem::take).unwrap_or_default();
    let mut erlaubte: Vec<Value> = alle.into_iter().filter(|w| stufe.erlaubt(felder::text(w, "name"))).collect();
    for w in &mut erlaubte {
        w["description"] = format!("{} {wo}", felder::text(w, "description")).into();
    }
    erlaubte
}

fn alle_werkzeuge() -> Value {
    let text = |beschreibung: &str| json!({"type": "string", "description": beschreibung});
    let pfad = text("Path, e.g. src/main.py");
    let lesend = json!({"readOnlyHint": true});
    json!([
        {"name": "list_files", "description": "List the files in a folder, including subfolders.", "annotations": lesend,
         "inputSchema": {"type": "object", "properties": {"path": text("Folder; empty for the working folder")}}},
        {"name": "read_file", "description": "Read a text file.", "annotations": lesend,
         "inputSchema": {"type": "object", "properties": {"path": pfad}, "required": ["path"]}},
        {"name": "search_files", "description": "Find lines containing a text in the files of a folder.", "annotations": lesend,
         "inputSchema": {"type": "object", "properties": {"text": text("Text to find, case-insensitive"), "path": text("Folder; empty for the working folder")}, "required": ["text"]}},
        {"name": "write_file", "description": "Create a text file or replace its whole content.",
         "inputSchema": {"type": "object", "properties": {"path": pfad, "content": text("The complete new content")}, "required": ["path", "content"]}},
        {"name": "edit_file", "description": "Replace one passage of a text file. old_text must occur exactly once.",
         "inputSchema": {"type": "object", "properties": {"path": pfad, "old_text": text("Exact text to replace"), "new_text": text("New text")},
            "required": ["path", "old_text", "new_text"]}},
        {"name": "run_command", "description": "Run a PowerShell command in the working folder and return its output.",
         "inputSchema": {"type": "object", "properties": {"command": text("PowerShell command")}, "required": ["command"]}},
    ])
}

struct Arbeitsordner {
    /// aufgeloest, ohne Verknuepfungen
    wurzel: PathBuf,
    /// so, wie er angegeben wurde; kann anders heissen (Kurzname wie RUNNER~1, Verknuepfung)
    angegeben: PathBuf,
    stufe: Stufe,
}

impl Arbeitsordner {
    fn oeffnen(ordner: &Path, stufe: Stufe) -> Result<Self, String> {
        std::fs::create_dir_all(ordner).map_err(|e| e.to_string())?;
        let angegeben = std::path::absolute(ordner).map_err(|e| e.to_string())?;
        Ok(Arbeitsordner { wurzel: ordner.canonicalize().map_err(|e| e.to_string())?, angegeben, stufe })
    }

    /// Der einzige Weg von einer Angabe des Modells zu einer Datei
    fn pfad(&self, angabe: &str) -> Result<PathBuf, String> {
        if self.stufe != Stufe::Ordner {
            return Ok(self.angegeben.join(angabe.trim())); // ein ganzer Pfad ersetzt den Ordner
        }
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
        if !self.stufe.erlaubt(name) {
            return Err(format!("Unknown tool: {name}"));
        }
        match name {
            "list_files" => {
                let dateien = self.dateien(&self.pfad(felder::text(a, "path"))?);
                Ok(if dateien.is_empty() { "The folder is empty.".into() } else { dateien.join("\n") })
            }
            "read_file" => Ok(gekuerzt(lesen(&self.pfad(angabe("path")?)?)?)),
            "search_files" => self.suchen(&self.pfad(felder::text(a, "path"))?, &angabe("text")?.to_lowercase()),
            "write_file" => self.schreiben(angabe("path")?, angabe("content")?),
            "edit_file" => {
                let (pfad, alt) = (angabe("path")?, angabe("old_text")?);
                let inhalt = lesen(&self.pfad(pfad)?)?;
                match inhalt.matches(alt).count() {
                    1 if !alt.is_empty() => self.schreiben(pfad, &inhalt.replacen(alt, angabe("new_text")?, 1)),
                    n => Err(format!("old_text must occur exactly once, found {n} times. Nothing was changed.")),
                }
            }
            "run_command" => self.befehl(angabe("command")?),
            _ => Err(format!("Unknown tool: {name}")),
        }
    }

    /// PowerShell im Arbeitsordner. Die Ausgabe geht ueber eine Datei: so haelt kein Nachkomme des Befehls das Lesen auf.
    fn befehl(&self, befehl: &str) -> Result<String, String> {
        let fehler = |e: std::io::Error| format!("Cannot run the command: {e}");
        let ausgabe = std::env::temp_dir().join(format!("llama_control_befehl_{}.txt", std::process::id()));
        let datei = std::fs::File::create(&ausgabe).map_err(fehler)?;
        let mut kind = system::befehl("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command"])
            .arg(format!("[Console]::OutputEncoding=[Text.Encoding]::UTF8; {befehl}"))
            .current_dir(&self.angegeben)
            .stdin(Stdio::null())
            .stderr(datei.try_clone().map_err(fehler)?)
            .stdout(datei)
            .spawn()
            .map_err(fehler)?;
        let beginn = Instant::now();
        let ende = loop {
            match kind.try_wait().map_err(fehler)? {
                Some(s) => break format!("[exit code {}]", s.code().unwrap_or(-1)),
                None if beginn.elapsed() > Duration::from_secs(BEFEHL_SEKUNDEN) => {
                    system::beenden(kind.id(), true);
                    let _ = kind.wait();
                    break format!("[stopped after {BEFEHL_SEKUNDEN} seconds]");
                }
                None => std::thread::sleep(Duration::from_millis(50)),
            }
        };
        let text = std::fs::read(&ausgabe).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
        let _ = std::fs::remove_file(&ausgabe);
        Ok(format!("{}\n{ende}", gekuerzt(text.trim_start_matches('\u{FEFF}').trim().into())))
    }

    fn schreiben(&self, angabe: &str, inhalt: &str) -> Result<String, String> {
        let pfad = self.pfad(angabe)?;
        if let Some(o) = pfad.parent() {
            std::fs::create_dir_all(o).map_err(|e| e.to_string())?;
        }
        std::fs::write(&pfad, inhalt).map_err(|e| format!("Cannot write the file: {e}"))?;
        // der ganze Pfad, damit im Chat steht, wo die Datei liegt
        let ort = pfad.display().to_string();
        Ok(format!("Wrote {} ({} bytes).", ort.trim_start_matches(r"\\?\"), inhalt.len()))
    }

    fn kurz(&self, pfad: &Path) -> String {
        let innen = pfad.strip_prefix(&self.wurzel).or(pfad.strip_prefix(&self.angegeben));
        innen.unwrap_or(pfad).to_string_lossy().replace('\\', "/")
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

    fn suchen(&self, ordner: &Path, gesucht: &str) -> Result<String, String> {
        let mut treffer = Vec::new();
        for datei in self.dateien(ordner) {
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
        let o = Arbeitsordner::oeffnen(&basis.join("arbeit"), Stufe::Ordner).unwrap();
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
        assert!(ruf("run_command", json!({"command": "echo x"})).is_err());

        // ueberall lesen: auch draussen, aber nirgends schreiben
        let o = Arbeitsordner::oeffnen(&basis.join("arbeit"), Stufe::Lesen).unwrap();
        assert_eq!(o.aufrufen("read_file", &json!({"path": geheim})).unwrap(), "geheim");
        assert_eq!(o.aufrufen("read_file", &json!({"path": "a/b.txt"})).unwrap(), "eins drei");
        assert!(o.aufrufen("write_file", &json!({"path": "a/b.txt", "content": ""})).is_err());

        // alles: Befehle laufen im Arbeitsordner, einfache Namen landen dort
        let o = Arbeitsordner::oeffnen(&basis.join("arbeit"), Stufe::Alles).unwrap();
        let aus = o.aufrufen("run_command", &json!({"command": "Set-Content neu.txt 'ä'; (Get-Location).Path; exit 3"})).unwrap();
        assert!(aus.contains("arbeit") && aus.ends_with("[exit code 3]"), "{aus}");
        assert!(o.aufrufen("write_file", &json!({"path": "c.txt", "content": "x"})).unwrap().contains(r"arbeit\c.txt"));
        assert_eq!(o.aufrufen("list_files", &json!({})).unwrap(), "a/b.txt\nc.txt\nneu.txt");
        std::fs::remove_dir_all(&basis).unwrap();
    }
}
