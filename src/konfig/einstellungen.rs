//! einstellungen.json: alles, was man im Fenster und im Infobereich einstellt.

use super::{daten_pfad, json_laden, json_speichern};
use crate::threads;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Mutex;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Einstellungen {
    pub dunkel: bool,
    pub modell: Option<String>,
    /// zuletzt benutztes Profil je Modell (auch fuer API-Starts)
    pub profil_je_modell: BTreeMap<String, String>,
    /// OpenAI-kompatibler Eingang fuer LiteLLM (Chat mit Modellwechsel, Bilder ueber ComfyUI)
    pub weiche_port: u16,
    /// Anfragen an die Weiche duerfen Modelle laden und wechseln (Schalter im Fenster und im Infobereich)
    pub auto_wechsel: bool,
    /// Modell nach so vielen Minuten ohne Anfrage entladen; 0 = nie
    pub entladen_nach_min: u32,
    /// dasselbe fuer ComfyUI, gezaehlt ab dem letzten Bild; 0 = nie
    pub comfy_entladen_nach_min: u32,
    /// llama-server mit Websuche starten; die Suchanfragen gehen an Exa
    pub websuche: bool,
    /// Der Chat kann Bilder malen lassen (ComfyUI)
    pub bilder_chat: bool,
    /// id des Bildmodells dafuer; leer = das erste
    pub bilder_chat_modell: String,
    /// Der Chat darf im Arbeitsordner lesen und schreiben, sonst nirgends
    pub agent: bool,
    /// eigener Haken: der Agent darf den Arbeitsordner verlassen und Befehle ausfuehren
    pub agent_verlassen: bool,
    /// leer = `arbeitsordner` neben der exe
    pub arbeitsordner: String,
    /// LiteLLM mit der Steuerung starten
    pub litellm: bool,
    pub litellm_port: u16,
    /// Info-Symbole und Einfuehrungen zeigen
    pub hilfe: bool,
    /// Reiter, deren Einfuehrung mit „Verstanden“ geschlossen wurde
    pub hilfe_gelesen: Vec<String>,
    /// eigene Ordner; leer = unterhalb von Llama Control
    pub llama_ordner: String,
    pub modell_ordner: String,
    pub litellm_ordner: String,
}

impl Default for Einstellungen {
    fn default() -> Self {
        Einstellungen {
            dunkel: true,
            modell: None,
            profil_je_modell: BTreeMap::new(),
            weiche_port: 8098,
            auto_wechsel: true,
            entladen_nach_min: 30,
            comfy_entladen_nach_min: 30,
            websuche: false,
            bilder_chat: false,
            bilder_chat_modell: String::new(),
            agent: false,
            agent_verlassen: false,
            arbeitsordner: String::new(),
            litellm: true,
            litellm_port: 4000,
            hilfe: true,
            hilfe_gelesen: Vec::new(),
            llama_ordner: String::new(),
            modell_ordner: String::new(),
            litellm_ordner: String::new(),
        }
    }
}

pub fn einstellungen_laden() -> Einstellungen {
    json_laden(&daten_pfad("einstellungen.json")).unwrap_or_default()
}

/// Aendert einzelne Einstellungen in der frisch gelesenen Datei und gibt den neuen Stand zurueck.
/// Fenster, Kern und API schreiben alle hierher; so ueberschreibt keiner die Werte der anderen.
pub fn einstellungen_aendern(aendern: impl FnOnce(&mut Einstellungen)) -> Einstellungen {
    static AENDERN: Mutex<()> = Mutex::new(());
    let _sperre = threads::sperren(&AENDERN);
    let mut e = einstellungen_laden();
    aendern(&mut e);
    let _ = json_speichern(&daten_pfad("einstellungen.json"), &e);
    e
}
