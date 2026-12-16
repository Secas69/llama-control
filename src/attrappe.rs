//! Nur in Debug-Builds: ein Ersatz fuer llama-server ohne GPU, um Laden, Wechseln und Entladen mit echten
//! Prozessen zu pruefen. Mit gesetzter Umgebungsvariable LLAMA_ATTRAPPE startet die Steuerung statt
//! llama-server.exe sich selbst mit denselben Argumenten; `befehlszeile` landet dann hier.

use crate::{argumente, netz};
use serde_json::json;
use std::time::{Duration, Instant};

pub fn aktiv() -> bool {
    std::env::var_os("LLAMA_ATTRAPPE").is_some()
}

/// Antwortet wie llama-server: 3 Sekunden „laden“, danach auf jede Anfrage 4 Woerter
pub fn lauf(argv: &[String]) {
    let wert = |name: &str| argumente::wert(argv, name).unwrap_or_default();
    let (modell, alias) = (wert("-m"), wert("--alias"));
    let server = tiny_http::Server::http(("127.0.0.1", wert("--port").parse().unwrap_or(8080))).expect("Port");
    let start = Instant::now();
    let mut token = 0u64;
    for anfrage in server.incoming_requests() {
        let bereit = start.elapsed() > Duration::from_secs(3);
        let (code, text) = match anfrage.url() {
            "/health" if !bereit => (503, json!({"error": {"message": "Loading model"}}).to_string()),
            "/health" => (200, json!({"status": "ok"}).to_string()),
            "/props" => (200, json!({"model_path": modell, "is_sleeping": std::env::var_os("LLAMA_TEST_SCHLAF").is_some()}).to_string()),
            "/metrics" => {
                let zaehler = format!("llamacpp:prompt_tokens_total {}\nllamacpp:tokens_predicted_total {}\n", token * 10, token * 4);
                (200, zaehler + "llamacpp:requests_processing 0\n")
            }
            "/v1/embeddings" => (200, json!({"model": alias, "data": [{"index": 0, "embedding": [1.0, 0.0]}]}).to_string()),
            "/v1/rerank" => (200, json!({"model": alias, "results": [{"index": 0, "relevance_score": 1.0}]}).to_string()),
            "/v1/chat/completions" => {
                token += 1;
                let antwort = json!({"role": "assistant", "content": format!("Hier ist {alias}")});
                let a = json!({"id": "x", "object": "chat.completion", "created": 1, "model": alias,
                    "choices": [{"index": 0, "finish_reason": "stop", "message": antwort}],
                    "usage": {"prompt_tokens": 10, "completion_tokens": 4, "total_tokens": 14}});
                (200, a.to_string())
            }
            _ => (404, String::new()),
        };
        netz::antworten(anfrage, code, text);
    }
}
