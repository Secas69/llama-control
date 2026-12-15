//! Websuche fuer den Chat: `LlamaControl.exe --websuche` ist ein MCP-Server (stdio), den llama-server selbst startet.
//! Er reicht jede Nachricht an den oeffentlichen MCP-Server von Exa weiter (github.com/exa-labs/exa-mcp-server, ohne Konto).
//! So steht die Suche in jedem Browser bereit, ohne Node, Python oder Einstellungen im Chat.

use crate::netz;
use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::time::Duration;

const EXA: &str = "https://mcp.exa.ai/mcp";
const SITZUNG: &str = "Mcp-Session-Id";

/// Wert fuer `--mcp-servers-json` von llama-server
pub fn fuer_llama_server() -> String {
    let exe = std::env::current_exe().unwrap_or_default();
    json!({"mcpServers": {"exa": {"command": exe, "args": ["--websuche"], "timeout_ms": 45_000}}}).to_string()
}

pub fn lauf() {
    let agent = netz::agent(Duration::from_secs(40));
    let mut sitzung = None;
    let mut ausgang = std::io::stdout().lock();
    for zeile in std::io::stdin().lock().lines().map_while(Result::ok).filter(|z| !z.trim().is_empty()) {
        let Ok(anfrage) = serde_json::from_str::<Value>(&zeile) else { continue };
        let ergebnis = weiterreichen(&agent, &mut sitzung, zeile);
        let Some(id) = anfrage.get("id") else { continue }; // Benachrichtigung
        let antwort = ergebnis.and_then(|text| antwort_finden(&text, id).ok_or("unerwartete Antwort".into()));
        let antwort = antwort.unwrap_or_else(
            |e| json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32000, "message": format!("Websuche nicht erreichbar: {e}")}}),
        );
        let _ = writeln!(ausgang, "{antwort}");
        let _ = ausgang.flush();
    }
}

fn weiterreichen(agent: &ureq::Agent, sitzung: &mut Option<String>, nachricht: String) -> Result<String, String> {
    let mut anfrage = agent.post(EXA).content_type("application/json").header("Accept", "application/json, text/event-stream");
    if let Some(s) = sitzung {
        anfrage = anfrage.header(SITZUNG, s.as_str());
    }
    let mut antwort = anfrage.send(nachricht).map_err(|e| e.to_string())?;
    if let Some(s) = antwort.headers().get(SITZUNG).and_then(|s| s.to_str().ok()) {
        *sitzung = Some(s.to_string());
    }
    antwort.body_mut().read_to_string().map_err(|e| e.to_string())
}

/// Die Antwort mit dieser id; sie kommt als JSON oder als Ereignisstrom mit „data:“-Zeilen
fn antwort_finden(text: &str, id: &Value) -> Option<Value> {
    let teile = text.lines().filter_map(|z| z.strip_prefix("data:")).chain([text]);
    teile.filter_map(|t| serde_json::from_str::<Value>(t).ok()).find(|w| w.get("id") == Some(id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn antwort_aus_strom_und_json() {
        let strom = "event: message\ndata: {\"method\":\"x\"}\n\nevent: message\ndata: {\"id\":2,\"result\":{}}\n\n";
        assert_eq!(antwort_finden(strom, &json!(2)), Some(json!({"id": 2, "result": {}})));
        assert_eq!(antwort_finden(r#"{"id":"a"}"#, &json!("a")), Some(json!({"id": "a"})));
        assert_eq!(antwort_finden(strom, &json!(3)), None);
    }
}
