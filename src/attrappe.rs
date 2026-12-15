//! Nur in Debug-Builds: ein Ersatz fuer llama-server ohne GPU, um Laden, Wechseln und Entladen mit echten
//! Prozessen zu pruefen. Mit gesetzter Umgebungsvariable LLAMA_ATTRAPPE startet die Steuerung statt
//! llama-server.exe sich selbst mit denselben Argumenten; `main` landet dann hier.

use serde_json::json;
use std::time::{Duration, Instant};

pub fn aktiv() -> bool {
    std::env::var_os("LLAMA_ATTRAPPE").is_some()
}

/// Antwortet wie llama-server: 3 Sekunden „laden“, danach auf jede Anfrage 4 Woerter
pub fn lauf(argv: &[String]) {
    let wert = |name: &str| argv.iter().position(|a| a == name).and_then(|i| argv.get(i + 1)).cloned().unwrap_or_default();
    let (modell, alias) = (wert("-m"), wert("--alias"));
    let server = tiny_http::Server::http(("127.0.0.1", wert("--port").parse().unwrap_or(8080))).expect("Port");
    let start = Instant::now();
    let mut token = 0u64;
    for mut anfrage in server.incoming_requests() {
        let bereit = start.elapsed() > Duration::from_secs(3);
        let (code, text) = match anfrage.url() {
            "/health" if !bereit => (503, json!({"error": {"message": "Loading model"}}).to_string()),
            "/health" => (200, json!({"status": "ok"}).to_string()),
            "/props" => (200, json!({"model_path": modell}).to_string()),
            "/metrics" => {
                let z = format!("llamacpp:prompt_tokens_total {}\nllamacpp:tokens_predicted_total {}\n", token * 10, token * 4);
                (200, z + "llamacpp:requests_processing 0\n")
            }
            "/v1/chat/completions" => {
                let mut koerper = String::new();
                let _ = anfrage.as_reader().read_to_string(&mut koerper);
                token += 1;
                let antwort = json!({"role": "assistant", "content": format!("Hier ist {alias}")});
                let a = json!({"id": "x", "object": "chat.completion", "created": 1, "model": alias,
                    "choices": [{"index": 0, "finish_reason": "stop", "message": antwort}],
                    "usage": {"prompt_tokens": 10, "completion_tokens": 4, "total_tokens": 14}});
                (200, a.to_string())
            }
            _ => (404, String::new()),
        };
        let art = tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..]).unwrap();
        let _ = anfrage.respond(tiny_http::Response::from_string(text).with_status_code(code).with_header(art));
    }
}
