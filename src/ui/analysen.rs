//! GGUF-Analysen der Modelle, im Hintergrund gelesen, damit das Fenster nicht stockt.

use crate::analyse::Analyse;
use crate::konfig::Modell;
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};

type Ergebnis = Result<Analyse, String>;

pub struct Analysen {
    /// je Modell-id
    fertig: HashMap<String, Ergebnis>,
    in_arbeit: Vec<String>,
    tx: Sender<(String, Ergebnis)>,
    rx: Receiver<(String, Ergebnis)>,
}

impl Analysen {
    pub fn neu() -> Analysen {
        let (tx, rx) = channel();
        Analysen { fertig: HashMap::new(), in_arbeit: Vec::new(), tx, rx }
    }

    /// None, solange noch gelesen wird
    pub fn von(&self, m: &Modell) -> Option<&Ergebnis> {
        self.fertig.get(&m.id)
    }

    /// Nur, wenn sich das Modell lesen liess
    pub fn gelungene(&self, m: &Modell) -> Option<&Analyse> {
        self.von(m)?.as_ref().ok()
    }

    pub fn anfordern(&mut self, m: &Modell) {
        if self.fertig.contains_key(&m.id) || self.in_arbeit.contains(&m.id) {
            return;
        }
        self.in_arbeit.push(m.id.clone());
        let (tx, m) = (self.tx.clone(), m.clone());
        std::thread::spawn(move || {
            let ergebnis = Analyse::lesen(&m);
            let _ = tx.send((m.id, ergebnis));
        });
    }

    /// Das naechste Modell ohne Analyse lesen, immer nur eins zur selben Zeit
    pub fn weiterlesen(&mut self, modelle: &[Modell]) {
        if self.in_arbeit.is_empty()
            && let Some(m) = modelle.iter().find(|m| !self.fertig.contains_key(&m.id))
        {
            self.anfordern(m);
        }
    }

    /// Was inzwischen gelesen ist, uebernehmen
    pub fn abholen(&mut self) {
        while let Ok((id, ergebnis)) = self.rx.try_recv() {
            self.in_arbeit.retain(|x| *x != id);
            self.fertig.insert(id, ergebnis);
        }
    }

    /// Fehlgeschlagene duerfen neu versucht werden (z. B. Download inzwischen fertig)
    pub fn fehler_vergessen(&mut self) {
        self.fertig.retain(|_, r| r.is_ok());
    }

    pub fn alle_vergessen(&mut self) {
        self.fertig.clear();
    }
}
