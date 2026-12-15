//! Eine laengere Arbeit im Hintergrund (Installation, Update, Dienst starten): Text, Fortschritt, Ergebnis.
//! Fenster und Arbeit teilen sich den Stand; gleichzeitig laeuft je `Vorgang` hoechstens eine Arbeit.

use crate::threads;
use std::sync::{Arc, Mutex, MutexGuard};

#[derive(Debug, Clone, Default)]
pub struct Stand {
    /// was gerade laeuft; None = nichts
    pub arbeit: Option<String>,
    /// fertige und gesamte Bytes
    pub fortschritt: Option<(u64, u64)>,
    /// Ergebnis der letzten Arbeit
    pub ergebnis: Option<Ergebnis>,
}

/// Was eine Arbeit zum Schluss meldet: eine Nachricht fuer den Menschen (darf leer sein) oder warum es nicht ging
pub type Ergebnis = Result<String, String>;

#[derive(Clone, Default)]
pub struct Vorgang(Arc<Mutex<Stand>>);

impl Vorgang {
    fn sperren(&self) -> MutexGuard<'_, Stand> {
        threads::sperren(&self.0)
    }

    pub fn stand(&self) -> Stand {
        self.sperren().clone()
    }

    pub fn frei(&self) -> bool {
        self.sperren().arbeit.is_none()
    }

    /// Naechster Schritt der laufenden Arbeit
    pub fn schritt(&self, text: impl Into<String>) {
        let mut s = self.sperren();
        s.arbeit = Some(text.into());
        s.fortschritt = None;
    }

    pub fn fortschritt(&self, fertig: u64, gesamt: u64) {
        self.sperren().fortschritt = Some((fertig, gesamt));
    }

    pub fn melden(&self, ergebnis: Ergebnis) {
        self.sperren().ergebnis = Some(ergebnis);
    }

    /// Fuehrt die Arbeit hier aus; None, wenn schon eine laeuft
    pub fn ausfuehren(&self, text: &str, arbeit: impl FnOnce(&Vorgang) -> Ergebnis) -> Option<Ergebnis> {
        {
            let mut s = self.sperren();
            if s.arbeit.is_some() {
                return None;
            }
            *s = Stand { arbeit: Some(text.into()), ..Default::default() };
        }
        // auch nach einem Absturz der Arbeit darf nichts „laeuft“ stehen bleiben
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| arbeit(self)))
            .unwrap_or_else(|_| Err("Unerwarteter Fehler, siehe Protokoll.".into()));
        *self.sperren() = Stand { ergebnis: Some(r.clone()), ..Default::default() };
        Some(r)
    }

    /// Wie `ausfuehren`, aber in einem eigenen Thread
    pub fn starten(&self, text: &str, arbeit: impl FnOnce(&Vorgang) -> Ergebnis + Send + 'static) {
        let (v, text) = (self.clone(), text.to_string());
        std::thread::spawn(move || v.ausfuehren(&text, arbeit));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nur_eine_arbeit_und_immer_ein_ende() {
        let v = Vorgang::default();
        let r = v.ausfuehren("a", |v| {
            assert!(!v.frei());
            assert!(v.ausfuehren("b", |_| Ok("b".into())).is_none());
            v.fortschritt(1, 2);
            v.schritt("a2");
            assert!(v.stand().fortschritt.is_none());
            Ok("fertig".into())
        });
        assert_eq!(r, Some(Ok("fertig".into())));
        assert!(v.frei());
        assert!(v.ausfuehren("c", |_| panic!("Test")).unwrap().is_err());
        assert!(v.frei());
    }
}
