//! Bilder im Chat: `LlamaControl.exe --bildwerkzeug <Port der Weiche>` ist ein MCP-Server (stdio), den llama-server startet.
//! Er gibt den Auftrag an die Weiche weiter; die sorgt fuer Platz auf der Grafikkarte und laesst ComfyUI rechnen.
//! Das Bild geht als MCP-Bild zurueck, der Chat zeigt es an.

use crate::{felder, mcp, netz};
use serde_json::{Value, json};
use std::time::Duration;

/// Warten auf freien Speicher, Start von ComfyUI und Rechnen zusammen
pub const SEKUNDEN: u64 = 900;

pub fn lauf(port: &str) {
    mcp::bedienen(|methode, parameter| {
        Ok(match methode {
            "initialize" => mcp::begruessung(parameter, "bild", "Creates images with the local ComfyUI."),
            "ping" => json!({}),
            "tools/list" => json!({"tools": [werkzeug()]}),
            "tools/call" => match malen(port, &parameter["arguments"]) {
                Ok(bild) => json!({"content": [
                    {"type": "image", "data": bild, "mimeType": "image/png"},
                    {"type": "text", "text": "The image is finished and shown as a small picture above your answer. In the user's language, say in one short sentence that it is ready and that a click on the small picture enlarges it."}
                ]}),
                Err(e) => json!({"content": [{"type": "text", "text": e}], "isError": true}),
            },
            _ => return Err(format!("Methode unbekannt: {methode}")),
        })
    });
}

fn werkzeug() -> Value {
    let text = |t: &str| json!({"type": "string", "description": t});
    json!({
        "name": "create_image",
        "description": "Create an image from a text description and show it to the user. Use it whenever the user asks for a picture, drawing, photo or illustration. Takes a minute or two.",
        "inputSchema": {"type": "object", "properties": {
            "prompt": text("Detailed description of the image in English: subject, surroundings, light, style"),
            "format": {"type": "string", "enum": ["square", "portrait", "landscape"], "description": "Shape of the image; square if unsure"}
        }, "required": ["prompt"]}
    })
}

fn malen(port: &str, a: &Value) -> Result<String, String> {
    let groesse = match felder::text(a, "format") {
        "portrait" => "832x1216",
        "landscape" => "1216x832",
        _ => "1024x1024",
    };
    let auftrag = json!({"prompt": felder::text(a, "prompt"), "size": groesse, "im_chat": true});
    let url = format!("http://127.0.0.1:{port}/v1/images/generations");
    let anfrage = netz::agent_lokal(Duration::from_secs(SEKUNDEN)).post(&url).content_type("application/json");
    let antwort = netz::json(anfrage.send(auftrag.to_string())).map_err(|e| format!("Llama Control antwortet nicht: {e}"))?;
    let bild = felder::liste(&antwort, "data").first().map(|b| felder::text(b, "b64_json").to_string());
    bild.filter(|b| !b.is_empty()).ok_or_else(|| {
        let grund = antwort.get("error").map_or("", |e| felder::text(e, "message"));
        format!("Kein Bild: {}", if grund.is_empty() { "unbekannter Fehler" } else { grund })
    })
}
