//! Kleine Helfer fuer Threads und Werte, die sich mehrere teilen.

use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

/// Sperrt den Wert auch dann, wenn ein anderer Thread mitten in der Arbeit daran abgestuerzt ist
pub fn sperren<T>(wert: &Mutex<T>) -> MutexGuard<'_, T> {
    wert.lock().unwrap_or_else(|e| e.into_inner())
}

/// Fuehrt `arbeit` sofort und danach einmal am Tag aus; nach einem Fehler (false, etwa noch kein Netz) schon nach
/// zehn Minuten wieder
pub fn taeglich(mut arbeit: impl FnMut() -> bool + Send + 'static) {
    if cfg!(test) {
        return; // Tests sehen nicht im Internet nach
    }
    std::thread::spawn(move || {
        loop {
            let minuten = if arbeit() { 24 * 60 } else { 10 };
            std::thread::sleep(Duration::from_secs(minuten * 60));
        }
    });
}
