//! HTTP: Zugaenge ins Internet und zu Diensten auf diesem PC, dazu der kleine Server hinter API und Weiche.

use serde_json::Value;
use std::time::Duration;
use ureq::Body;
use ureq::http::Response;

/// Fuer Adressen im Internet; Fehlercodes (4xx/5xx) werden zu `Err`
pub fn agent(grenze: Duration) -> ureq::Agent {
    // ureq nimmt sonst Rustls und eine eigene Zertifikatsliste; eingebaut ist nur Windows-TLS mit dem Speicher von Windows
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::NativeTls)
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build();
    ureq::Agent::config_builder().timeout_global(Some(grenze)).user_agent("llama-control").tls_config(tls).build().into()
}

/// Fuer Server auf 127.0.0.1; Fehlercodes kommen als normale Antwort, damit ihre Meldung lesbar bleibt
pub fn agent_lokal(grenze: Duration) -> ureq::Agent {
    ureq::Agent::config_builder().timeout_global(Some(grenze)).http_status_as_error(false).build().into()
}

/// Rumpf einer Antwort als JSON
pub fn json(antwort: Result<Response<Body>, ureq::Error>) -> Result<Value, String> {
    // die Versionsliste von LiteLLM ist ueber 10 MB gross
    antwort.and_then(|mut a| a.body_mut().with_config().limit(64 * 1024 * 1024).read_json()).map_err(|e| e.to_string())
}

/// Nimmt auf 127.0.0.1 Anfragen an, in einem eigenen Thread
pub fn server(name: &str, port: u16, behandeln: impl Fn(tiny_http::Request) + Send + 'static) -> Result<(), String> {
    let server = tiny_http::Server::http(("127.0.0.1", port)).map_err(|e| e.to_string())?;
    let thread = std::thread::Builder::new().name(name.into());
    thread.spawn(move || server.incoming_requests().for_each(behandeln)).map_err(|e| e.to_string())?;
    Ok(())
}

/// Rumpf einer Anfrage: die Bytes und, wenn es JSON ist, der Wert (sonst Null)
pub fn rumpf(anfrage: &mut tiny_http::Request) -> (Vec<u8>, Value) {
    let mut bytes = Vec::new();
    let _ = anfrage.as_reader().read_to_end(&mut bytes);
    let wert = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (bytes, wert)
}

pub fn antworten(anfrage: tiny_http::Request, code: u16, json: String) {
    let art = tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"application/json; charset=utf-8"[..]).unwrap();
    let _ = anfrage.respond(tiny_http::Response::from_string(json).with_status_code(code).with_header(art));
}
