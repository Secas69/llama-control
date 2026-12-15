//! Symbol im Infobereich (neben der Uhr): eigener Thread mit eigener
//! Windows-Nachrichtenschleife, damit es auch bei verstecktem Fenster arbeitet.
//! Gruen = Modell laeuft, orange = laedt, grau = gestoppt.

use crate::fenster::{Fenster, Wunsch};
use crate::kern::{Befehl, Geteilt, Steuerung, Zustand};
use crate::konfig::{self, Modell};
use crate::{system, weiche};
use std::sync::Arc;
use std::sync::mpsc::channel;
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use windows_sys::Win32::UI::WindowsAndMessaging::{DispatchMessageW, GetMessageW, MSG, SetTimer, TranslateMessage, WM_TIMER};

type Farbe = [u8; 4];
pub const AKZENT: Farbe = [217, 119, 87, 255];
const GRUEN: Farbe = [46, 125, 50, 255];
const ORANGE: Farbe = [230, 145, 0, 255];
const GRAU: Farbe = [130, 130, 130, 255];

pub fn starten(z: Geteilt, kern: Steuerung, fenster: Fenster) {
    let thread = std::thread::Builder::new().name("infobereich".into());
    thread.spawn(move || lauf(z, kern, fenster)).expect("Infobereich-Thread");
}

fn lauf(z: Geteilt, kern: Steuerung, fenster: Fenster) {
    let mut menue = Menue::neu();
    let mut farbe = GRAU;
    let symbol = TrayIconBuilder::new()
        .with_menu(Box::new(menue.ganzes()))
        .with_tooltip(format!("{}: wird geprüft …", konfig::NAME))
        .with_icon(sonnensymbol(farbe))
        .build();
    let Ok(symbol) = symbol else { return };

    // Klicks landen ueber den Kanal in diesem Thread, abgeholt in der Schleife unten
    let (tx, klicks) = channel::<MenuEvent>();
    MenuEvent::set_event_handler(Some(Arc::new(move |e| {
        let _ = tx.send(e);
    })));
    let f = fenster.clone();
    TrayIconEvent::set_event_handler(Some(move |e| {
        if let TrayIconEvent::DoubleClick { button: MouseButton::Left, .. }
        | TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e
        {
            f.bitten(Wunsch::Zeigen);
        }
    }));

    unsafe { SetTimer(std::ptr::null_mut(), 0, 400, None) };
    let mut gezeigt = None;
    let mut msg: MSG = unsafe { std::mem::zeroed() };
    while unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } > 0 {
        unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        for klick in klicks.try_iter() {
            menue.geklickt(klick.id(), &z, &kern, &fenster);
        }
        if msg.message != WM_TIMER {
            continue;
        }
        let zustand = z.lesen();
        menue.schalter_setzen(&zustand);
        if gezeigt == Some(zustand.stand) {
            continue;
        }
        gezeigt = Some(zustand.stand);
        menue.modelle_setzen(&zustand);
        let neu = match (zustand.laeuft, zustand.bereit) {
            (true, true) => GRUEN,
            (true, false) => ORANGE,
            _ => GRAU,
        };
        if neu != farbe {
            farbe = neu;
            let _ = symbol.set_icon(Some(sonnensymbol(farbe)));
        }
        let _ = symbol.set_tooltip(Some(format!("{}: {}", konfig::NAME, zustand.kurztext())));
    }
}

// ---------------------------------------------------------------- Menue

struct Menue {
    oeffnen: MenuItem,
    start: MenuItem,
    stopp: MenuItem,
    neustart: MenuItem,
    wechsel: Submenu,
    /// Modell-id und Eintrag im Untermenue „Modell wechseln“
    modelle: Vec<(String, CheckMenuItem)>,
    auto_laden: CheckMenuItem,
    autostart: CheckMenuItem,
    dunkel: CheckMenuItem,
    beenden: MenuItem,
}

impl Menue {
    fn neu() -> Menue {
        Menue {
            oeffnen: MenuItem::new("Fenster öffnen", true, None),
            start: MenuItem::new("Start", true, None),
            stopp: MenuItem::new("Stopp", false, None),
            neustart: MenuItem::new("Neustart", false, None),
            wechsel: Submenu::new("Modell wechseln", true),
            modelle: Vec::new(),
            auto_laden: CheckMenuItem::new("Modelle bei Anfragen laden", true, false, None),
            autostart: CheckMenuItem::new("Mit Windows starten", true, system::autostart_an(), None),
            dunkel: CheckMenuItem::new("Dunkler Modus", true, false, None),
            beenden: MenuItem::new("Steuerung beenden", true, None),
        }
    }

    fn ganzes(&self) -> Menu {
        let strich = PredefinedMenuItem::separator;
        let menue = Menu::new();
        let _ = menue.append_items(&[
            &self.oeffnen,
            &strich(),
            &self.start,
            &self.stopp,
            &self.neustart,
            &strich(),
            &self.wechsel,
            &self.auto_laden,
            &strich(),
            &self.autostart,
            &self.dunkel,
            &strich(),
            &self.beenden,
        ]);
        menue
    }

    /// Haken, die sich auch im Fenster aendern lassen
    fn schalter_setzen(&self, z: &Zustand) {
        self.auto_laden.set_checked(weiche::auto_laden());
        self.dunkel.set_checked(z.dunkel);
    }

    /// Was zum laufenden Modell passt; neue Modelle kommen dabei ins Untermenue
    fn modelle_setzen(&mut self, z: &Zustand) {
        self.start.set_enabled(!z.laeuft);
        self.stopp.set_enabled(z.laeuft);
        self.neustart.set_enabled(z.laeuft);
        let liste = konfig::modelle_laden().modelle;
        if !self.modelle.iter().map(|(id, _)| id).eq(liste.iter().map(|m| &m.id)) {
            self.untermenue_fuellen(&liste);
        }
        for (id, eintrag) in &self.modelle {
            eintrag.set_checked(z.modell_id.as_ref() == Some(id));
        }
    }

    fn untermenue_fuellen(&mut self, liste: &[Modell]) {
        for (_, alt) in self.modelle.drain(..) {
            let _ = self.wechsel.remove(&alt);
        }
        for m in liste {
            let eintrag = CheckMenuItem::new(m.anzeige(), true, false, None);
            let _ = self.wechsel.append(&eintrag);
            self.modelle.push((m.id.clone(), eintrag));
        }
    }

    fn geklickt(&self, id: &MenuId, z: &Geteilt, kern: &Steuerung, fenster: &Fenster) {
        if id == self.oeffnen.id() {
            fenster.bitten(Wunsch::Zeigen);
        } else if id == self.start.id() {
            let zuletzt = konfig::einstellungen_laden().modell.or_else(|| self.modelle.first().map(|m| m.0.clone()));
            if let Some(modell) = zuletzt {
                kern.senden(Befehl::Start { modell, profil: None });
            }
        } else if id == self.stopp.id() {
            kern.senden(Befehl::Stopp);
        } else if id == self.neustart.id() {
            kern.senden(Befehl::Neustart);
        } else if id == self.auto_laden.id() {
            weiche::auto_laden_setzen(!weiche::auto_laden(), z);
            fenster.wecken();
        } else if id == self.autostart.id() {
            let _ = system::autostart_umschalten();
            self.autostart.set_checked(system::autostart_an());
        } else if id == self.dunkel.id() {
            fenster.bitten(Wunsch::DunkelUmschalten);
        } else if id == self.beenden.id() {
            fenster.bitten(Wunsch::Beenden);
        } else if let Some((modell, _)) = self.modelle.iter().find(|(_, eintrag)| eintrag.id() == id) {
            kern.senden(Befehl::Wechsel { modell: modell.clone(), profil: None });
        }
    }
}

// ---------------------------------------------------------------- Symbol

fn sonnensymbol(farbe: Farbe) -> Icon {
    Icon::from_rgba(sonne(farbe, 32), 32, 32).expect("Symbol")
}

/// Sonnensymbol (8 Strahlen + Kreis) als RGBA-Bild, mit Ueberabtastung weich gezeichnet
pub fn sonne(farbe: Farbe, groesse: u32) -> Vec<u8> {
    use std::f32::consts::PI;
    type Punkt = (f32, f32);
    const ABTASTUNG: u32 = 4;
    let n = groesse as f32;
    let mitte = n / 2.0;
    let auf_kreis = |winkel: f32, radius: f32| (mitte + radius * winkel.cos(), mitte + radius * winkel.sin());
    let strahlen: [[Punkt; 3]; 8] = std::array::from_fn(|k| {
        let a = k as f32 * PI / 4.0 - PI / 2.0;
        [auf_kreis(a - PI / 12.0, 0.11 * n), auf_kreis(a, 0.46 * n), auf_kreis(a + PI / 12.0, 0.11 * n)]
    });
    let im_dreieck = |p: Punkt, [a, b, c]: [Punkt; 3]| {
        let seite = |u: Punkt, v: Punkt| (p.0 - v.0) * (u.1 - v.1) - (u.0 - v.0) * (p.1 - v.1);
        let seiten = [seite(a, b), seite(b, c), seite(c, a)];
        !(seiten.iter().any(|s| *s < 0.0) && seiten.iter().any(|s| *s > 0.0))
    };
    let im_symbol = |p: Punkt| {
        let (dx, dy) = (p.0 - mitte, p.1 - mitte);
        dx * dx + dy * dy <= (0.16 * n).powi(2) || strahlen.iter().any(|s| im_dreieck(p, *s))
    };
    let mut rgba = Vec::with_capacity((groesse * groesse * 4) as usize);
    for (y, x) in (0..groesse).flat_map(|y| (0..groesse).map(move |x| (y, x))) {
        let teil = |pixel: u32, i: u32| pixel as f32 + (i as f32 + 0.5) / ABTASTUNG as f32;
        let treffer = (0..ABTASTUNG * ABTASTUNG).filter(|i| im_symbol((teil(x, i % ABTASTUNG), teil(y, i / ABTASTUNG)))).count() as u32;
        let deckung = (farbe[3] as u32 * treffer / (ABTASTUNG * ABTASTUNG)) as u8;
        rgba.extend(if treffer > 0 { [farbe[0], farbe[1], farbe[2], deckung] } else { [0; 4] });
    }
    rgba
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn untermenue_folgt_der_modellliste() {
        let modelle = |ids: &[&str]| ids.iter().map(|id| Modell { id: id.to_string(), ..Default::default() }).collect::<Vec<_>>();
        let mut m = Menue::neu();
        let _ganzes = m.ganzes();
        for ids in [&["a", "b"][..], &["b", "c", "d"], &[]] {
            m.untermenue_fuellen(&modelle(ids));
            let im_menue: Vec<String> = m.wechsel.items().iter().map(|i| i.as_check_menuitem_unchecked().text()).collect();
            assert_eq!(im_menue, ids);
            assert_eq!(m.modelle.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(), ids);
        }
    }

    #[test]
    fn klicks_werden_zu_befehlen() {
        let mut m = Menue::neu();
        m.untermenue_fuellen(&[Modell { id: "a".into(), ..Default::default() }]);
        let z = Geteilt::default();
        let (kern, befehl) = Steuerung::aufzeichnen();
        let (fenster, wuensche) = Fenster::neu();
        let klick = |id: &MenuId| m.geklickt(id, &z, &kern, &fenster);
        klick(m.stopp.id());
        assert!(matches!(befehl(), Some(Befehl::Stopp)));
        klick(m.neustart.id());
        assert!(matches!(befehl(), Some(Befehl::Neustart)));
        klick(m.modelle[0].1.id());
        assert!(matches!(befehl(), Some(Befehl::Wechsel { modell, profil: None }) if modell == "a"));
        klick(m.oeffnen.id());
        klick(m.dunkel.id());
        klick(m.beenden.id());
        let alle: Vec<Wunsch> = wuensche.try_iter().collect();
        assert!(matches!(alle[..], [Wunsch::Zeigen, Wunsch::DunkelUmschalten, Wunsch::Beenden]));
        assert!(befehl().is_none());
    }

    #[test]
    fn sonne_hat_strahlen_und_lichte_ecken() {
        let bild = sonne(AKZENT, 64);
        let pixel = |x: usize, y: usize| &bild[(y * 64 + x) * 4..][..4];
        assert_eq!(bild.len(), 64 * 64 * 4);
        assert_eq!(pixel(32, 32), AKZENT);
        assert!(pixel(32, 12)[3] > 128, "Strahl nach oben");
        assert_eq!(pixel(0, 0), [0; 4]);
    }
}
