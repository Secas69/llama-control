//! Was in den Formularen geaendert, aber noch nicht gespeichert ist.

use crate::comfy::{self, BildEinstellungen};
use crate::konfig::{self, ModellDatei};
use crate::litellm::{self, AnbieterDatei};

/// Eine Datei, die sich in einem Formular bearbeiten laesst
pub trait Datei: Sized {
    fn laden() -> Self;
    fn speichern(&self) -> Result<(), String>;
}

/// Inhalt einer Datei, der bearbeitet wird, bis er gespeichert oder verworfen ist
pub struct Entwurf<T> {
    wert: Option<T>,
    geaendert: bool,
}

impl<T> Default for Entwurf<T> {
    fn default() -> Self {
        Entwurf { wert: None, geaendert: false }
    }
}

impl<T: Datei> Entwurf<T> {
    /// Wert zum Bearbeiten und der Merker, den eine Aenderung setzen muss
    pub fn bearbeiten(&mut self) -> (&mut T, &mut bool) {
        (self.wert.get_or_insert_with(T::laden), &mut self.geaendert)
    }

    pub fn geaendert(&self) -> bool {
        self.geaendert
    }

    /// Was geschrieben ist, gilt nicht mehr als Entwurf
    fn schreiben(&mut self) -> Result<(), String> {
        if let Some(wert) = self.wert.as_ref().filter(|_| self.geaendert) {
            wert.speichern()?;
        }
        *self = Entwurf::default();
        Ok(())
    }

    fn auffrischen(&mut self) {
        if !self.geaendert {
            self.wert = None;
        }
    }
}

#[derive(Default)]
pub struct Entwuerfe {
    pub modelle: Entwurf<ModellDatei>,
    pub anbieter: Entwurf<AnbieterDatei>,
    pub schluessel: Entwurf<Vec<Schluessel>>,
    pub comfy: Entwurf<BildEinstellungen>,
}

impl Entwuerfe {
    pub fn geaendert(&self) -> bool {
        self.modelle.geaendert || self.anbieter.geaendert || self.schluessel.geaendert || self.comfy.geaendert
    }

    /// Unveraendertes beim naechsten Mal neu laden
    pub fn auffrischen(&mut self) {
        self.modelle.auffrischen();
        self.anbieter.auffrischen();
        self.schluessel.auffrischen();
        self.comfy.auffrischen();
    }

    pub fn schreiben(&mut self) -> Result<(), String> {
        self.modelle.schreiben().map_err(|e| format!("modelle.json: {e}"))?;
        self.anbieter.schreiben().map_err(|e| format!("anbieter.json: {e}"))?;
        self.schluessel.schreiben().map_err(|e| format!(".env: {e}"))?;
        self.comfy.schreiben().map_err(|e| format!("bilder.json: {e}"))
    }
}

// ---------------------------------------------------------------- Die Dateien

impl Datei for ModellDatei {
    fn laden() -> Self {
        konfig::modelle_laden()
    }

    /// Nur die Felder fuer LiteLLM; das Fenster kann modelle.json inzwischen geaendert haben
    fn speichern(&self) -> Result<(), String> {
        let mut frisch = konfig::modelle_laden();
        for m in &mut frisch.modelle {
            if let Some(b) = self.modelle.iter().find(|b| b.id == m.id) {
                m.litellm = b.litellm;
                m.litellm_name = b.litellm_name.clone().filter(|n| *n != litellm::vorgabe_lokal(b));
                m.werkzeuge = b.werkzeuge;
                m.denken = b.denken;
            }
        }
        konfig::modelle_speichern(&frisch)
    }
}

impl Datei for AnbieterDatei {
    fn laden() -> Self {
        litellm::anbieter_laden()
    }

    fn speichern(&self) -> Result<(), String> {
        litellm::anbieter_speichern(self)
    }
}

impl Datei for BildEinstellungen {
    fn laden() -> Self {
        comfy::einstellungen_laden()
    }

    fn speichern(&self) -> Result<(), String> {
        comfy::einstellungen_speichern(self)
    }
}

/// Eine Zeile der .env
#[derive(Debug, Default, PartialEq)]
pub struct Schluessel {
    pub name: String,
    pub wert: String,
    /// Wert lesbar anzeigen
    pub offen: bool,
    /// gerade hinzugefuegt: der Name laesst sich noch eintippen
    pub neu: bool,
}

impl Datei for Vec<Schluessel> {
    /// Schluessel, die gebraucht werden, stehen immer dabei
    fn laden() -> Self {
        let anbieter = litellm::anbieter_laden().anbieter.into_iter().map(|a| a.schluessel_env);
        schluessel_zeilen(litellm::env_datei().into_iter().collect(), anbieter.collect())
    }

    fn speichern(&self) -> Result<(), String> {
        let voll = self.iter().map(|s| (s.name.trim(), s.wert.trim())).filter(|(name, wert)| !name.is_empty() && !wert.is_empty());
        let zeilen: String = voll.map(|(name, wert)| format!("{name}={wert}\n")).collect();
        let kopf = "# Schluessel fuer LiteLLM (von Llama Control beim Start uebergeben)\n";
        konfig::text_speichern(&litellm::env_pfad(), &format!("{kopf}{zeilen}"))
    }
}

/// Vorhandene Zeilen und fehlende noetige; der Zugang zu LiteLLM zuerst
fn schluessel_zeilen(vorhanden: Vec<(String, String)>, noetig: Vec<String>) -> Vec<Schluessel> {
    let mut zeilen: Vec<Schluessel> = vorhanden.into_iter().map(|(name, wert)| Schluessel { name, wert, ..Default::default() }).collect();
    for name in std::iter::once(litellm::MASTER_KEY.to_string()).chain(noetig) {
        if !name.is_empty() && !zeilen.iter().any(|z| z.name == name) {
            zeilen.push(Schluessel { name, ..Default::default() });
        }
    }
    zeilen.sort_by_key(|z| z.name != litellm::MASTER_KEY);
    zeilen
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static PLATTE: AtomicU32 = AtomicU32::new(1);

    impl Datei for u32 {
        fn laden() -> Self {
            PLATTE.load(Ordering::SeqCst)
        }

        fn speichern(&self) -> Result<(), String> {
            PLATTE.store(*self, Ordering::SeqCst);
            Ok(())
        }
    }

    #[test]
    fn entwurf_bis_zum_speichern() {
        let mut e = Entwurf::<u32>::default();
        assert_eq!(*e.bearbeiten().0, 1);
        PLATTE.store(2, Ordering::SeqCst);
        assert_eq!(*e.bearbeiten().0, 1, "waehrend der Anzeige nicht neu laden");
        e.auffrischen();
        assert_eq!(*e.bearbeiten().0, 2);

        let (wert, geaendert) = e.bearbeiten();
        (*wert, *geaendert) = (5, true);
        e.auffrischen();
        assert_eq!(*e.bearbeiten().0, 5, "Ungespeichertes bleibt");
        e.schreiben().unwrap();
        assert!(!e.geaendert() && PLATTE.load(Ordering::SeqCst) == 5);

        PLATTE.store(6, Ordering::SeqCst);
        e.bearbeiten();
        e.schreiben().unwrap();
        assert_eq!(PLATTE.load(Ordering::SeqCst), 6, "Unveraendertes wird nicht geschrieben");
    }

    #[test]
    fn noetige_schluessel_stehen_dabei() {
        let z = schluessel_zeilen(vec![("A".into(), "1".into())], vec!["B".into(), String::new(), "A".into()]);
        let kurz: Vec<_> = z.iter().map(|s| (s.name.as_str(), s.wert.as_str())).collect();
        assert_eq!(kurz, [(litellm::MASTER_KEY, ""), ("A", "1"), ("B", "")]);
    }
}
