//! Griff auf das Hauptfenster fuer die Threads, die nicht zeichnen (Kern, Infobereich, API).

use crate::{konfig, system, threads};
use eframe::egui;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

/// Was Infobereich und API vom Fenster wollen
pub enum Wunsch {
    Zeigen,
    DunkelUmschalten,
    Beenden,
}

#[derive(Clone)]
pub struct Fenster {
    wuensche: Sender<Wunsch>,
    /// None, bis es das Fenster gibt
    ctx: Arc<Mutex<Option<egui::Context>>>,
}

impl Fenster {
    /// Griff und das Gegenstueck, aus dem das Fenster die Wuensche liest
    pub fn neu() -> (Fenster, Receiver<Wunsch>) {
        let (wuensche, rx) = channel();
        (Fenster { wuensche, ctx: Default::default() }, rx)
    }

    /// Das Fenster ist da
    pub fn verbinden(&self, ctx: egui::Context) {
        *threads::sperren(&self.ctx) = Some(ctx);
    }

    pub fn bitten(&self, wunsch: Wunsch) {
        let _ = self.wuensche.send(wunsch);
        self.wecken();
    }

    /// Neu zeichnen lassen, weil sich etwas geaendert hat
    pub fn wecken(&self) {
        if let Some(ctx) = threads::sperren(&self.ctx).as_ref() {
            ctx.request_repaint();
        }
    }
}

/// Hauptfenster dieses Prozesses direkt ueber Windows zeigen oder verbergen; false, wenn es noch keins gibt.
/// egui/winit ignoriert das Ausblenden direkt nach dem Start, daher dieser Weg.
pub fn zeigen(zeigen: bool) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, GetWindowThreadProcessId, SW_HIDE, SW_SHOWNORMAL, SetForegroundWindow, ShowWindow,
    };
    let titel = system::breit(konfig::NAME);
    unsafe {
        let h = FindWindowW(std::ptr::null(), titel.as_ptr());
        if h.is_null() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(h, &mut pid);
        if pid != std::process::id() {
            return false;
        }
        if zeigen {
            ShowWindow(h, SW_SHOWNORMAL);
            SetForegroundWindow(h);
        } else {
            ShowWindow(h, SW_HIDE);
        }
        true
    }
}
