//! Symbol im Infobereich (neben der Uhr): eigener Thread mit eigener
//! Windows-Nachrichtenschleife, damit es auch bei verstecktem Fenster arbeitet.
//! Gruen = Modell laeuft, orange = laedt, grau = gestoppt.

use crate::api::UiWunsch;
use crate::kern::{Befehl, Geteilt};
use crate::{konfig, system, weiche};
use std::sync::mpsc::Sender;
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use windows_sys::Win32::UI::WindowsAndMessaging::{DispatchMessageW, GetMessageW, MSG, SetTimer, TranslateMessage, WM_TIMER};

pub const AKZENT: [u8; 4] = [217, 119, 87, 255];
const GRUEN: [u8; 4] = [46, 125, 50, 255];
const ORANGE: [u8; 4] = [230, 145, 0, 255];
const GRAU: [u8; 4] = [130, 130, 130, 255];

/// Sonnensymbol (8 Strahlen + Kreis), mit Ueberabtastung weich gezeichnet
pub fn sonne(farbe: [u8; 4], groesse: u32) -> Vec<u8> {
    let n = groesse as f32;
    let mut rgba = vec![0u8; (groesse * groesse * 4) as usize];
    let c = n / 2.0;
    let spitze = 0.46 * n;
    let innen = 0.11 * n;
    let halber = std::f32::consts::PI / 12.0;
    let kreis = 0.16 * n;
    let mut strahlen = Vec::new();
    for k in 0..8 {
        let a = k as f32 * std::f32::consts::PI / 4.0 - std::f32::consts::PI / 2.0;
        strahlen.push([
            (c + innen * (a - halber).cos(), c + innen * (a - halber).sin()),
            (c + spitze * a.cos(), c + spitze * a.sin()),
            (c + innen * (a + halber).cos(), c + innen * (a + halber).sin()),
        ]);
    }
    let in_dreieck = |p: (f32, f32), t: &[(f32, f32); 3]| {
        let s = |a: (f32, f32), b: (f32, f32), c: (f32, f32)| (a.0 - c.0) * (b.1 - c.1) - (b.0 - c.0) * (a.1 - c.1);
        let d1 = s(p, t[0], t[1]);
        let d2 = s(p, t[1], t[2]);
        let d3 = s(p, t[2], t[0]);
        let neg = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
        let pos = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
        !(neg && pos)
    };
    const U: u32 = 4;
    for y in 0..groesse {
        for x in 0..groesse {
            let mut treffer = 0;
            for sy in 0..U {
                for sx in 0..U {
                    let p = (x as f32 + (sx as f32 + 0.5) / U as f32, y as f32 + (sy as f32 + 0.5) / U as f32);
                    let dx = p.0 - c;
                    let dy = p.1 - c;
                    if dx * dx + dy * dy <= kreis * kreis || strahlen.iter().any(|t| in_dreieck(p, t)) {
                        treffer += 1;
                    }
                }
            }
            if treffer > 0 {
                let i = ((y * groesse + x) * 4) as usize;
                rgba[i..i + 3].copy_from_slice(&farbe[..3]);
                rgba[i + 3] = (farbe[3] as u32 * treffer / (U * U)) as u8;
            }
        }
    }
    rgba
}

fn symbol(farbe: [u8; 4]) -> Icon {
    Icon::from_rgba(sonne(farbe, 32), 32, 32).expect("Symbol")
}

pub fn starten(
    z: Geteilt,
    kern: Sender<Befehl>,
    ui: Sender<UiWunsch>,
    weckruf: Box<dyn Fn() + Send + Sync>,
    dunkel_an: std::sync::Arc<std::sync::atomic::AtomicBool>,
) {
    std::thread::Builder::new()
        .name("infobereich".into())
        .spawn(move || lauf(z, kern, ui, weckruf, dunkel_an))
        .expect("Infobereich-Thread");
}

fn lauf(
    z: Geteilt,
    kern: Sender<Befehl>,
    ui: Sender<UiWunsch>,
    weckruf: Box<dyn Fn() + Send + Sync>,
    dunkel_an: std::sync::Arc<std::sync::atomic::AtomicBool>,
) {
    let modelle = konfig::modelle_laden().modelle;
    let oeffnen = MenuItem::new("Fenster öffnen", true, None);
    let start = MenuItem::new("Start", true, None);
    let stopp = MenuItem::new("Stopp", false, None);
    let neustart = MenuItem::new("Neustart", false, None);
    let wechsel = Submenu::new("Modell wechseln", true);
    let modell_punkte: Vec<(String, CheckMenuItem)> =
        modelle.iter().map(|m| (m.id.clone(), CheckMenuItem::new(m.anzeige(), true, false, None))).collect();
    for (_, p) in &modell_punkte {
        let _ = wechsel.append(p);
    }
    let autostart = CheckMenuItem::new("Mit Windows starten", true, system::autostart_an(), None);
    let auto = CheckMenuItem::new("Modelle bei Anfragen laden", true, weiche::auto_laden(), None);
    let dunkel = CheckMenuItem::new("Dunkler Modus", true, dunkel_an.load(std::sync::atomic::Ordering::Relaxed), None);
    let beenden = MenuItem::new("Steuerung beenden", true, None);
    let menue = Menu::new();
    let _ = menue.append_items(&[
        &oeffnen,
        &PredefinedMenuItem::separator(),
        &start,
        &stopp,
        &neustart,
        &PredefinedMenuItem::separator(),
        &wechsel,
        &auto,
        &PredefinedMenuItem::separator(),
        &autostart,
        &dunkel,
        &PredefinedMenuItem::separator(),
        &beenden,
    ]);
    let s_lauf = symbol(GRUEN);
    let s_laedt = symbol(ORANGE);
    let s_stopp = symbol(GRAU);
    let Ok(icon) = TrayIconBuilder::new()
        .with_menu(Box::new(menue))
        .with_tooltip(format!("{}: wird geprüft …", crate::konfig::NAME))
        .with_icon(s_stopp.clone())
        .build()
    else {
        return;
    };

    // Ereignisse aus Menue und Symbol landen im selben Thread (WM_TIMER-Schleife unten)
    let (mtx, mrx) = std::sync::mpsc::channel::<MenuEvent>();
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
        let _ = mtx.send(e);
    })));
    let ui_klick = ui.clone();
    let weck: std::sync::Arc<dyn Fn() + Send + Sync> = std::sync::Arc::from(weckruf);
    let weck2 = weck.clone();
    TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
        let oeffnen = matches!(
            e,
            TrayIconEvent::DoubleClick { button: MouseButton::Left, .. }
                | TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. }
        );
        if oeffnen {
            let _ = ui_klick.send(UiWunsch::Fenster);
            weck2();
        }
    }));

    unsafe {
        SetTimer(std::ptr::null_mut(), 0, 400, None);
    }
    let mut letzter_stand = u64::MAX;
    let mut letztes_bild = 255u8;
    let mut msg: MSG = unsafe { std::mem::zeroed() };
    loop {
        let r = unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) };
        if r <= 0 {
            break;
        }
        unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        while let Ok(e) = mrx.try_recv() {
            let id = e.id();
            if id == oeffnen.id() {
                let _ = ui.send(UiWunsch::Fenster);
                weck();
            } else if id == start.id() {
                let e = konfig::einstellungen_laden();
                let modell = e.modell.or_else(|| modelle.first().map(|m| m.id.clone()));
                if let Some(m) = modell {
                    let _ = kern.send(Befehl::Start { modell: m, profil: None, antwort: None });
                }
            } else if id == stopp.id() {
                let _ = kern.send(Befehl::Stopp { antwort: None });
            } else if id == neustart.id() {
                let _ = kern.send(Befehl::Neustart { antwort: None });
            } else if id == autostart.id() {
                let _ = system::autostart_umschalten();
                autostart.set_checked(system::autostart_an());
            } else if id == auto.id() {
                weiche::auto_laden_setzen(!weiche::auto_laden(), &z);
                weck();
            } else if id == dunkel.id() {
                let _ = ui.send(UiWunsch::Dunkel);
                weck();
            } else if id == beenden.id() {
                let _ = ui.send(UiWunsch::Beenden);
                weck();
            } else if let Some((mid, _)) = modell_punkte.iter().find(|(_, p)| p.id() == id) {
                let _ = kern.send(Befehl::Wechsel { modell: mid.clone(), profil: None, antwort: None });
            }
        }
        if msg.message == WM_TIMER {
            let zustand = z.lock().unwrap().clone();
            auto.set_checked(weiche::auto_laden());
            dunkel.set_checked(dunkel_an.load(std::sync::atomic::Ordering::Relaxed));
            if zustand.stand != letzter_stand {
                letzter_stand = zustand.stand;
                let bild = if zustand.laeuft && zustand.bereit {
                    0
                } else if zustand.laeuft {
                    1
                } else {
                    2
                };
                if bild != letztes_bild {
                    letztes_bild = bild;
                    let s = match bild {
                        0 => s_lauf.clone(),
                        1 => s_laedt.clone(),
                        _ => s_stopp.clone(),
                    };
                    let _ = icon.set_icon(Some(s));
                }
                let _ = icon.set_tooltip(Some(format!("{}: {}", crate::konfig::NAME, zustand.kurztext())));
                start.set_enabled(!zustand.laeuft);
                stopp.set_enabled(zustand.laeuft);
                neustart.set_enabled(zustand.laeuft);
                for (mid, p) in &modell_punkte {
                    p.set_checked(zustand.modell_id.as_deref() == Some(mid));
                }
            }
        }
    }
}
