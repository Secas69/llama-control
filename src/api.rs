//! Steuer-API auf http://127.0.0.1:8099:
//!   GET  /status, /modelle, /protokoll, /health
//!   POST /wechsel?modell=<id>, /start?modell=<id>, /stopp, /neustart, /fenster
//!   POST /auto_laden?an=1 oder an=0: duerfen Anfragen an die Weiche Modelle laden?

use crate::kern::{Befehl, Geteilt};
use crate::{konfig, weiche};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;

pub enum UiWunsch {
    Fenster,
    Dunkel,
    Beenden,
}

pub fn starten(port: u16, z: Geteilt, kern: Sender<Befehl>, ui: Sender<UiWunsch>, weckruf: Box<dyn Fn() + Send>) -> Result<(), String> {
    let server = tiny_http::Server::http(("127.0.0.1", port)).map_err(|e| e.to_string())?;
    std::thread::Builder::new()
        .name("api".into())
        .spawn(move || {
            for mut anfrage in server.incoming_requests() {
                let url = anfrage.url().to_string();
                let (pfad, abfrage) = url.split_once('?').unwrap_or((url.as_str(), ""));
                let mut werte: HashMap<String, String> =
                    abfrage.split('&').filter_map(|kv| kv.split_once('=')).map(|(k, v)| (k.to_string(), url_dekodieren(v))).collect();
                let mut koerper = String::new();
                let _ = anfrage.as_reader().read_to_string(&mut koerper);
                if let Ok(Value::Object(o)) = serde_json::from_str::<Value>(&koerper) {
                    for (k, v) in o {
                        if let Some(t) = v.as_str() {
                            werte.entry(k).or_insert_with(|| t.to_string());
                        }
                    }
                }
                let methode = anfrage.method().as_str().to_uppercase();
                let (code, antwort) = behandeln(&methode, pfad, &werte, &z, &kern, &|| {
                    let _ = ui.send(UiWunsch::Fenster);
                    weckruf();
                });
                let text = serde_json::to_string_pretty(&antwort).unwrap_or_default();
                let kopf = tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"application/json; charset=utf-8"[..]).unwrap();
                let r = tiny_http::Response::from_string(text).with_status_code(code).with_header(kopf);
                let _ = anfrage.respond(r);
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}

fn befehl_warten(kern: &Sender<Befehl>, mach: impl FnOnce(crate::kern::Antwort) -> Befehl) -> Value {
    let (tx, rx) = channel();
    if kern.send(mach(tx)).is_err() {
        return json!({"ok": false, "meldung": "Steuerung beendet."});
    }
    match rx.recv_timeout(Duration::from_secs(90)) {
        Ok((ok, meldung)) => json!({"ok": ok, "meldung": meldung}),
        Err(_) => json!({"ok": false, "meldung": "Zeitüberschreitung in der Steuerung."}),
    }
}

fn behandeln(
    methode: &str,
    pfad: &str,
    werte: &HashMap<String, String>,
    z: &Geteilt,
    kern: &Sender<Befehl>,
    fenster_zeigen: &dyn Fn(),
) -> (u16, Value) {
    let modell = werte.get("modell").or_else(|| werte.get("model"));
    let profil = werte.get("profil").or_else(|| werte.get("profile"));
    let zustand = z.lock().unwrap().clone();
    let daten = konfig::modelle_laden();
    match (methode, pfad) {
        ("GET", "/" | "/status") => (
            200,
            json!({
                "ok": true,
                "laeuft": zustand.laeuft,
                "bereit": zustand.bereit,
                "pid": zustand.pid,
                "port": zustand.port,
                "modell": zustand.modell_id,
                "modell_name": zustand.modell_name,
                "api_port": zustand.api_port,
                "auto_laden": weiche::auto_laden(),
                "entladen_in_s": zustand.entladen_in,
                "tok_s_prompt": zustand.tok_prompt,
                "tok_s_ausgabe": zustand.tok_ausgabe,
            }),
        ),
        ("GET", "/modelle" | "/models") => {
            let liste: Vec<Value> = daten
                .modelle
                .iter()
                .map(|m| {
                    let geladen = zustand.modell_id.as_deref() == Some(&m.id);
                    json!({
                        "id": m.id,
                        "name": m.anzeige(),
                        "geladen": geladen,
                        "bereit": geladen && zustand.bereit,
                        "kontext": konfig::kontext_beim_start(m),
                        "datei": m.datei,
                        "beschreibung": m.beschreibung,
                    })
                })
                .collect();
            (
                200,
                json!({"ok": true, "api_port": zustand.api_port, "laeuft": zustand.laeuft,
                       "modell": zustand.modell_id, "modelle": liste}),
            )
        }
        ("GET", "/health") => (200, json!({"status": "ok"})),
        ("GET", "/protokoll") => {
            let zeilen: Vec<String> = zustand.protokoll.iter().rev().take(60).rev().map(|(t, _)| t.clone()).collect();
            (200, json!({"ok": true, "zeilen": zeilen, "letzter_befehl": zustand.befehl}))
        }
        ("POST", "/wechsel" | "/switch" | "/start") => {
            let Some(id) = modell else {
                return (400, json!({"ok": false, "meldung": "Parameter modell fehlt"}));
            };
            let Some(m) = daten.modelle.iter().find(|m| m.id == *id) else {
                return (200, json!({"ok": false, "meldung": format!("Unbekanntes Modell: {id}")}));
            };
            if let Some(n) = profil.filter(|n| !konfig::profile_liste(m).contains(n)) {
                return (200, json!({"ok": false, "meldung": format!("Unbekanntes Profil: {n}")}));
            }
            let profil = profil.map(|n| konfig::profil_laden(m, n));
            if pfad == "/start" && zustand.laeuft {
                if zustand.modell_id.as_ref() == Some(id) {
                    return (200, json!({"ok": true, "meldung": "Läuft bereits."}));
                }
                return (200, json!({"ok": false, "meldung": "Es läuft ein anderes Modell; /wechsel benutzen."}));
            }
            let mut v = if pfad == "/start" {
                befehl_warten(kern, |a| Befehl::Start { modell: id.clone(), profil, antwort: Some(a) })
            } else {
                befehl_warten(kern, |a| Befehl::Wechsel { modell: id.clone(), profil, antwort: Some(a) })
            };
            v["modell"] = json!(id);
            (200, v)
        }
        ("POST", "/stopp" | "/stop") => {
            if !zustand.laeuft {
                return (200, json!({"ok": true, "meldung": "Es läuft kein Server."}));
            }
            (200, befehl_warten(kern, |a| Befehl::Stopp { antwort: Some(a) }))
        }
        ("POST", "/neustart" | "/restart") => {
            if !zustand.laeuft {
                return (200, json!({"ok": false, "meldung": "Es läuft kein Server."}));
            }
            (200, befehl_warten(kern, |a| Befehl::Neustart { antwort: Some(a) }))
        }
        ("POST", "/auto_laden") => {
            let an = match werte.get("an").map(String::as_str) {
                Some("1" | "true") => true,
                Some("0" | "false") => false,
                _ => return (400, json!({"ok": false, "meldung": "Parameter an fehlt (1 oder 0)"})),
            };
            weiche::auto_laden_setzen(an, z);
            (200, json!({"ok": true, "auto_laden": an}))
        }
        ("POST", "/fenster") => {
            fenster_zeigen();
            (200, json!({"ok": true}))
        }
        _ => (404, json!({"ok": false, "meldung": "Unbekannter Pfad"})),
    }
}

fn url_dekodieren(s: &str) -> String {
    let b = s.as_bytes();
    let mut aus = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'+' {
            aus.push(b' ');
        } else if b[i] == b'%' && i + 2 < b.len() {
            match std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()) {
                Some(x) => {
                    aus.push(x);
                    i += 2;
                }
                None => aus.push(b'%'),
            }
        } else {
            aus.push(b[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&aus).into_owned()
}

#[cfg(test)]
mod tests {
    use super::url_dekodieren;

    #[test]
    fn url_dekodieren_auch_am_ende() {
        assert_eq!(url_dekodieren("a+b%20c%C3%BC"), "a b cü");
        assert_eq!(url_dekodieren("100%"), "100%");
        assert_eq!(url_dekodieren("%4"), "%4");
        assert_eq!(url_dekodieren(""), "");
    }
}
