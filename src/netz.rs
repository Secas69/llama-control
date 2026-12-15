//! HTTP-Zugaenge: einer fuer das Internet (Windows-TLS), einer fuer die Server auf diesem Rechner.

use std::time::Duration;

/// Fuer Adressen im Internet; Fehlercodes (4xx/5xx) werden zu `Err`
pub fn agent(grenze: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(grenze))
        .user_agent("llama-control")
        // ureq nimmt sonst Rustls; eingebaut ist nur Windows-TLS (native-tls)
        .tls_config(ureq::tls::TlsConfig::builder().provider(ureq::tls::TlsProvider::NativeTls).build())
        .build()
        .into()
}

/// Fuer Server auf 127.0.0.1; Fehlercodes kommen als normale Antwort, damit ihre Meldung lesbar bleibt
pub fn agent_lokal(grenze: Duration) -> ureq::Agent {
    ureq::Agent::config_builder().timeout_global(Some(grenze)).http_status_as_error(false).build().into()
}
