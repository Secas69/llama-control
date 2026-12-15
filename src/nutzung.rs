//! Verbrauch je Tag und Modell (nutzung.json). Die Zahlen meldet LiteLLM nach jeder Anfrage an die Weiche
//! (`POST /nutzung`); Texte sind nicht dabei. Anfragen an LiteLLM vorbei werden nicht gezaehlt.

use crate::{konfig, system};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};

/// aeltere Tage werden vergessen
const TAGE_BEHALTEN: i64 = 400;

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Zahlen {
    pub anfragen: u64,
    pub fehler: u64,
    pub eingabe: u64,
    pub ausgabe: u64,
}

impl Zahlen {
    pub fn token(&self) -> u64 {
        self.eingabe + self.ausgabe
    }

    fn dazu(&mut self, z: &Zahlen) {
        self.anfragen += z.anfragen;
        self.fehler += z.fehler;
        self.eingabe += z.eingabe;
        self.ausgabe += z.ausgabe;
    }
}

/// Datum JJJJ-MM-TT -> Modellname -> Zahlen
type Tage = BTreeMap<String, BTreeMap<String, Zahlen>>;
static TAGE: LazyLock<Mutex<Tage>> = LazyLock::new(|| Mutex::new(konfig::json_laden(&pfad()).unwrap_or_default()));

fn pfad() -> PathBuf {
    konfig::daten_pfad("nutzung.json")
}

/// Meldung von LiteLLM (Liste von StandardLoggingPayload) eintragen
pub fn eintragen(meldung: &Value) {
    let mut tage = TAGE.lock().unwrap();
    let heute = system::heute();
    if !zaehlen(tage.entry(heute.clone()).or_default(), meldung) {
        return;
    }
    let grenze = system::datum(system::tage_seit_1970(&heute) - TAGE_BEHALTEN);
    tage.retain(|datum, _| *datum >= grenze);
    let _ = konfig::json_speichern(&pfad(), &*tage);
}

/// true, wenn etwas dazukam
fn zaehlen(tag: &mut BTreeMap<String, Zahlen>, meldung: &Value) -> bool {
    let einzeln = std::slice::from_ref(meldung);
    let mut neu = false;
    for m in meldung.as_array().map_or(einzeln, Vec::as_slice) {
        // model_group ist der Name, unter dem das Modell in OpenCode steht
        let name = ["model_group", "model"].iter().find_map(|k| m.get(k)?.as_str().filter(|n| !n.is_empty()));
        let Some(name) = name else { continue };
        let zahl = |k: &str| m.get(k).and_then(|v| v.as_f64()).unwrap_or(0.0).max(0.0) as u64;
        let fehler = m.get("status").and_then(|s| s.as_str()) == Some("failure");
        tag.entry(name.to_string()).or_default().dazu(&Zahlen {
            anfragen: 1,
            fehler: fehler as u64,
            eingabe: zahl("prompt_tokens"),
            ausgabe: zahl("completion_tokens"),
        });
        neu = true;
    }
    neu
}

/// Verbrauch in einem Zeitraum, fertig fuer die Anzeige
#[derive(Default)]
pub struct Uebersicht {
    pub gesamt: Zahlen,
    /// jeder Tag des Zeitraums, auch die ohne Anfragen
    pub tage: Vec<(String, Zahlen)>,
    /// meiste Token zuerst
    pub modelle: Vec<(String, Zahlen)>,
}

/// Die letzten `tage` Tage bis heute
pub fn uebersicht(tage: i64) -> Uebersicht {
    auswerten(&TAGE.lock().unwrap(), &system::heute(), tage)
}

fn auswerten(alle: &Tage, heute: &str, tage: i64) -> Uebersicht {
    let bis = system::tage_seit_1970(heute);
    let mut u = Uebersicht::default();
    let mut modelle: BTreeMap<&str, Zahlen> = BTreeMap::new();
    for t in bis - tage + 1..=bis {
        let datum = system::datum(t);
        let mut summe = Zahlen::default();
        for (name, z) in alle.get(&datum).into_iter().flatten() {
            summe.dazu(z);
            modelle.entry(name).or_default().dazu(z);
        }
        u.gesamt.dazu(&summe);
        u.tage.push((datum, summe));
    }
    u.modelle = modelle.into_iter().map(|(n, z)| (n.to_string(), z)).collect();
    u.modelle.sort_by_key(|(_, z)| std::cmp::Reverse((z.token(), z.anfragen)));
    u
}

/// Beispielwerte fuer die Bilder der Oberflaeche (nur im Speicher)
#[cfg(debug_assertions)]
pub fn beispiel() {
    let mut tage = TAGE.lock().unwrap();
    tage.clear();
    let heute = system::tage_seit_1970(&system::heute());
    for i in 0..30u64 {
        if i % 7 == 3 {
            continue;
        }
        let tag = tage.entry(system::datum(heute - i as i64)).or_default();
        let z = |a: u64, f: u64| Zahlen { anfragen: a, fehler: f, eingabe: a * (5200 + i * 310 % 2900), ausgabe: a * 610 };
        tag.insert("lokal/qwen4-35b-a3b-iq4-xs".into(), z(40 + i * 37 % 61, 0));
        tag.insert("cloud/grosses-modell".into(), z(12 + i * 13 % 25, i % 5 / 4));
        if i % 3 == 0 {
            tag.insert("bild/flux3-klein".into(), Zahlen { anfragen: 4, ..Default::default() });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn meldung_zaehlen() {
        let mut tag = BTreeMap::new();
        let meldung = json!([
            {"model_group": "lokal/a", "model": "hosted_vllm/a", "status": "success", "prompt_tokens": 100, "completion_tokens": 20},
            {"model_group": "lokal/a", "status": "failure", "prompt_tokens": 0, "completion_tokens": null},
            {"model_group": "", "model": "b", "status": "success", "prompt_tokens": 7.0},
            {"status": "success"}, null
        ]);
        assert!(zaehlen(&mut tag, &meldung));
        assert_eq!(tag["lokal/a"], Zahlen { anfragen: 2, fehler: 1, eingabe: 100, ausgabe: 20 });
        assert_eq!(tag["b"].eingabe, 7);
        assert_eq!(tag.len(), 2);
        assert!(!zaehlen(&mut tag, &json!([])));
    }

    #[test]
    fn zeitraum_auswerten() {
        let z = |anfragen, eingabe| Zahlen { anfragen, eingabe, ..Default::default() };
        let tage: Tage = [
            ("2026-02-27".into(), [("alt".into(), z(9, 900))].into()),
            ("2026-02-28".into(), [("a".into(), z(1, 10)), ("b".into(), z(1, 50))].into()),
            ("2026-03-02".into(), [("a".into(), z(2, 30))].into()),
        ]
        .into();
        let u = auswerten(&tage, "2026-03-02", 3);
        assert_eq!(u.tage.iter().map(|t| t.0.as_str()).collect::<Vec<_>>(), ["2026-02-28", "2026-03-01", "2026-03-02"]);
        assert_eq!(u.tage[1].1, Zahlen::default());
        assert_eq!(u.gesamt, z(4, 90));
        assert_eq!(u.modelle, [("b".to_string(), z(1, 50)), ("a".to_string(), z(3, 40))]);
    }
}
