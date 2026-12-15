//! Was Llama Control sich merkt. Jede Datei hat hier ihr Modul:
//! `modelle` modelle.json, `profile` profile\<id>\<Name>.json, `einstellungen` einstellungen.json,
//! `ordner` wo llama.cpp, die Modelle und LiteLLM liegen, `dateien` das Lesen und Schreiben selbst.

mod dateien;
mod einstellungen;
mod modelle;
mod ordner;
mod profile;

pub use dateien::*;
pub use einstellungen::*;
pub use modelle::*;
pub use ordner::*;
pub use profile::*;

/// Name des Programms (Fenstertitel, Infobereich, Autostart)
pub const NAME: &str = "Llama Control";
