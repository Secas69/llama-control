//! Steuer-API auf http://127.0.0.1:8099:
//!   GET  /status, /modelle, /protokoll, /health
//!   POST /wechsel?modell=<id>, /start?modell=<id>, /stopp, /neustart, /fenster
//!   POST /auto_laden?an=1 oder an=0: duerfen Anfragen an die Weiche Modelle laden?
//! Angaben gehen auch als JSON im Rumpf. Antworten haben `ok` und, wenn etwas schiefging, `meldung`.

use crate::fenster::{Fenster, Wunsch};
use crate::hilfsmodelle::{self, Aufgabe};
use crate::kern::{Befehl, Geteilt, Steuerung, Zustand};
use crate::kodierung::url_dekodieren;
use crate::{konfig, netz, weiche};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::time::Duration;

struct Api {
    z: Geteilt,
    kern: Steuerung,
    fenster: Fenster,
}

pub fn starten(port: u16, z: Geteilt, kern: Steuerung, fenster: Fenster) -> Result<(), String> {
    let api = Api { z, kern, fenster };
    netz::server("api", port, move |mut anfrage| {
        let url = anfrage.url().to_string();
        let (pfad, abfrage) = url.split_once('?').unwrap_or((&url, ""));
        let angaben = angaben_lesen(abfrage, &netz::rumpf(&mut anfrage).1);
        let (code, antwort) = match api.behandeln(anfrage.method().as_str(), pfad, &angaben) {
            Ok(wert) => (200, wert),
            Err((code, meldung)) => (code, json!({"ok": false, "meldung": meldung})),
        };
        netz::antworten(anfrage, code, format!("{antwort:#}"));
    })
}

/// Angaben aus der Adresse; was dort fehlt, aus den Texten im JSON-Rumpf
fn angaben_lesen(abfrage: &str, rumpf: &Value) -> HashMap<String, String> {
    let aus_rumpf = rumpf.as_object().into_iter().flatten().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string())));
    let aus_adresse = abfrage.split('&').filter_map(|kv| kv.split_once('=')).map(|(k, v)| (k.to_string(), url_dekodieren(v)));
    aus_rumpf.chain(aus_adresse).collect()
}

/// Antwort oder HTTP-Code und Meldung
type Antwort = Result<Value, (u16, String)>;

impl Api {
    fn behandeln(&self, methode: &str, pfad: &str, angaben: &HashMap<String, String>) -> Antwort {
        let z = self.z.lesen();
        match (methode, pfad) {
            ("GET", "/" | "/status") => Ok(status(&z)),
            ("GET", "/modelle" | "/models") => Ok(modelle(&z)),
            ("GET", "/health") => Ok(json!({"status": "ok"})),
            ("GET", "/protokoll") => {
                let ab = z.protokoll.len().saturating_sub(60);
                let zeilen: Vec<&String> = z.protokoll.iter().skip(ab).map(|(t, _)| t).collect();
                Ok(json!({"ok": true, "zeilen": zeilen, "letzter_befehl": z.befehl}))
            }
            ("POST", "/wechsel" | "/switch" | "/start") => self.modell_starten(pfad == "/start", angaben, &z),
            ("POST", "/stopp" | "/stop") if !z.laeuft => Ok(json!({"ok": true, "meldung": "Es läuft kein Server."})),
            ("POST", "/stopp" | "/stop") => Ok(self.ausfuehren(Befehl::Stopp)),
            ("POST", "/neustart" | "/restart") if !z.laeuft => Err((200, "Es läuft kein Server.".into())),
            ("POST", "/neustart" | "/restart") => Ok(self.ausfuehren(Befehl::Neustart)),
            ("POST", "/auto_laden") => {
                let an = match angaben.get("an").map(String::as_str) {
                    Some("1" | "true") => true,
                    Some("0" | "false") => false,
                    _ => return Err((400, "Parameter an fehlt (1 oder 0)".into())),
                };
                weiche::auto_laden_setzen(an, &self.z);
                Ok(json!({"ok": true, "auto_laden": an}))
            }
            ("POST", "/fenster") => {
                self.fenster.bitten(Wunsch::Zeigen);
                Ok(json!({"ok": true}))
            }
            _ => Err((404, "Unbekannter Pfad".into())),
        }
    }

    /// `nur_start`: nicht wechseln, wenn schon etwas laeuft
    fn modell_starten(&self, nur_start: bool, angaben: &HashMap<String, String>, z: &Zustand) -> Antwort {
        let angabe = |deutsch: &str, englisch: &str| angaben.get(deutsch).or_else(|| angaben.get(englisch));
        let id = angabe("modell", "model").ok_or((400, "Parameter modell fehlt".to_string()))?;
        let m = konfig::modell_finden(id).map_err(|e| (200, e))?;
        let profil = match angabe("profil", "profile") {
            Some(n) if !konfig::profile_liste(&m).contains(n) => return Err((200, format!("Unbekanntes Profil: {n}"))),
            name => name.map(|n| konfig::profil_laden(&m, n)),
        };
        if nur_start && z.laeuft {
            if z.modell_id.as_ref() == Some(id) {
                return Ok(json!({"ok": true, "meldung": "Läuft bereits."}));
            }
            return Err((200, "Es läuft ein anderes Modell; /wechsel benutzen.".into()));
        }
        let modell = id.clone();
        let mut antwort = self.ausfuehren(if nur_start { Befehl::Start { modell, profil } } else { Befehl::Wechsel { modell, profil } });
        antwort["modell"] = json!(id);
        Ok(antwort)
    }

    fn ausfuehren(&self, befehl: Befehl) -> Value {
        let ergebnis = self.kern.ausfuehren(befehl, Duration::from_secs(90));
        let ok = ergebnis.is_ok();
        json!({"ok": ok, "meldung": ergebnis.unwrap_or_else(|e| e)})
    }
}

fn status(z: &Zustand) -> Value {
    json!({
        "ok": true,
        "laeuft": z.laeuft,
        "bereit": z.bereit,
        "schlaeft": z.schlaeft,
        "pid": z.pid,
        "port": z.port,
        "modell": z.modell_id,
        "modell_name": z.modell_name,
        "hilfsmodelle": hilfsmodelle(),
        "api_port": z.api_port,
        "auto_laden": weiche::auto_laden(),
        "entladen_in_s": z.entladen_in,
        "tok_s_prompt": z.tok_prompt,
        "tok_s_ausgabe": z.tok_ausgabe,
    })
}

/// Embedding und Reranker, soweit sie laufen
fn hilfsmodelle() -> Vec<Value> {
    let laufende = Aufgabe::ALLE.into_iter().filter_map(hilfsmodelle::laufendes);
    laufende.map(|(m, bereit)| json!({"id": m.id, "aufgabe": m.aufgabe.name(), "port": m.aufgabe.port(), "bereit": bereit})).collect()
}

fn modelle(z: &Zustand) -> Value {
    let eintrag = |m: &konfig::Modell| {
        let geladen = z.modell_id.as_deref() == Some(&m.id);
        json!({
            "id": m.id,
            "name": m.anzeige(),
            "geladen": geladen,
            "bereit": geladen && z.bereit,
            "kontext": konfig::kontext_beim_start(m),
            "datei": m.datei,
            "beschreibung": m.beschreibung,
        })
    };
    let liste: Vec<Value> = konfig::modelle_laden().modelle.iter().map(eintrag).collect();
    json!({"ok": true, "api_port": z.api_port, "laeuft": z.laeuft, "modell": z.modell_id, "modelle": liste})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adresse_geht_vor_rumpf() {
        let a = angaben_lesen("modell=a%20b&leer=", &json!({"modell": "x", "profil": "P", "warten": true}));
        assert_eq!((a["modell"].as_str(), a["profil"].as_str(), a["leer"].as_str()), ("a b", "P", ""));
        assert!(!a.contains_key("warten"), "nur Texte");
        assert!(angaben_lesen("", &Value::Null).is_empty());
    }
}
