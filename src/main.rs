//! Llama Control: Steuerung fuer llama.cpp-Server mit Fenster und Infobereich-Symbol.
//! Fenster schliessen = in den Infobereich; beenden ueber das Menue am Symbol.
#![windows_subsystem = "windows"]

mod api;
mod argumente;
#[cfg(debug_assertions)]
mod attrappe;
mod comfy;
mod gguf;
mod kern;
mod konfig;
mod laden;
mod litellm;
mod mcp;
mod netz;
mod nutzung;
mod plan;
mod prozess;
mod system;
mod tray;
mod ui;
mod updater;
mod vorgang;
mod weiche;

use eframe::egui;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
use windows_sys::Win32::System::Threading::CreateMutexW;

/// `LlamaControl.exe --plan [modell-id]`: Analyse, Speicherplan und Befehl ausgeben (ohne Fenster)
fn plan_ausgeben(nur: Option<String>) {
    let daten = konfig::modelle_laden();
    let u = plan::Umgebung::jetzt();
    println!(
        "GPU frei {} von {} GB, RAM frei {} von {} GB",
        system::gb(u.gpu_frei),
        system::gb(u.gpu_gesamt),
        system::gb(u.ram_frei),
        system::gb(u.ram_gesamt)
    );
    let messungen = plan::messungen_laden();
    for m in daten.modelle.iter().filter(|m| nur.as_ref().is_none_or(|n| *n == m.id)) {
        println!("\n== {} ({})", m.anzeige(), m.id);
        let t = std::time::Instant::now();
        match kern::analyse_holen(m) {
            Err(e) => println!("  nicht lesbar: {e}"),
            Ok((a, e)) => {
                println!(
                    "  {} · {} · dicht {} GB · Experten {} GB · Engram {} {} GB · MTP {} · Attn-Schichten {}/{} · KV q8 {:.1} KiB/Token + Fenster {:.1} KiB × {} · Kontext max {} · Bild {} GB  ({} ms)",
                    a.architektur,
                    a.haupt_typ,
                    system::gb(a.dicht_mib),
                    system::gb(a.experten_mib),
                    a.ple_typ,
                    system::gb(a.ple_mib),
                    a.hat_mtp,
                    a.attn_schichten,
                    a.schichten,
                    a.kv_kib_q8_geschaetzt,
                    a.kv_swa_kib_q8,
                    a.fenster,
                    a.kontext_max,
                    system::gb(a.mmproj_mib),
                    t.elapsed().as_millis()
                );
                for f in &e {
                    println!("  Engram: {} · {} GB", f.titel(), system::gb(f.mib));
                }
                let p = konfig::profil_zuletzt(m);
                let pl = plan::planen(m, &a, &p, &e, messungen.get(&m.id), &u);
                println!(
                    "  Profil {} · Kontext {} · Modus {} · GPU {} GB · RAM {} GB · Cache {} MiB · KV {:.1} KiB ({}) · Ampel {:?}",
                    p.name,
                    p.kontext,
                    pl.modus,
                    system::gb(pl.gpu_bedarf()),
                    system::gb(pl.ram_bedarf()),
                    pl.cache_mib,
                    pl.kv_kib,
                    pl.kv_quelle,
                    pl.ampel()
                );
                for h in &pl.hinweise {
                    println!("  Hinweis: {h}");
                }
                let server = system::llama_server_finden().unwrap_or_default();
                println!("  {}", plan::befehl_text(&server, &plan::argumente(m, &a, &p, &pl)));
            }
        }
    }
}

fn main() -> eframe::Result {
    let argv: Vec<String> = std::env::args().collect();
    #[cfg(debug_assertions)]
    if attrappe::aktiv() && argv.iter().any(|a| a == "--version") {
        return Ok(());
    }
    #[cfg(debug_assertions)]
    if attrappe::aktiv() && argv.iter().any(|a| a == "--alias") {
        attrappe::lauf(&argv);
        return Ok(());
    }
    if argv.iter().any(|a| a == "--update-pruefen") {
        print!("{}", updater::pruefen_text());
        return Ok(());
    }
    if argv.iter().any(|a| a == "--mcp") {
        mcp::lauf();
        return Ok(());
    }
    if let Some(i) = argv.iter().position(|a| a == "--plan") {
        plan_ausgeben(argv.get(i + 1).cloned());
        return Ok(());
    }
    #[cfg(debug_assertions)]
    if let Some(i) = argv.iter().position(|a| a == "--einrichten") {
        einrichten_testen(&argv[i + 1..]);
        return Ok(());
    }
    #[cfg(debug_assertions)]
    if let Some(i) = argv.iter().position(|a| a == "--bilder") {
        return bilder_rendern(&argv[i + 1], argv.get(i + 2).map_or("1200x780", String::as_str));
    }
    // nur eine Instanz: eine zweite holt das Fenster der ersten nach vorn
    #[cfg(debug_assertions)]
    let name = if std::env::var_os("LLAMA_CONTROL_DATEN").is_some() { "Local\\LlamaControlTest" } else { "Local\\LlamaControl" };
    #[cfg(not(debug_assertions))]
    let name = "Local\\LlamaControl";
    let name = system::breit(name);
    unsafe {
        CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let daten = konfig::modelle_laden();
            let agent = netz::agent_lokal(std::time::Duration::from_secs(2));
            let _ = agent.post(&format!("http://127.0.0.1:{}/fenster", daten.api_port)).send_empty();
            return Ok(());
        }
    }
    let versteckt = argv.iter().any(|a| a == "--versteckt");

    // Der egui-Context wird erst im Fenster erzeugt; bis dahin wecken die Threads niemanden.
    let ctx_platz: Arc<Mutex<Option<egui::Context>>> = Arc::new(Mutex::new(None));
    let wecker = |platz: Arc<Mutex<Option<egui::Context>>>| {
        move || {
            if let Some(c) = platz.lock().unwrap().as_ref() {
                c.request_repaint();
            }
        }
    };

    let (z, kern_tx) = kern::starten(Box::new(wecker(ctx_platz.clone())));
    let (ui_tx, ui_rx) = std::sync::mpsc::channel();
    let dunkel = Arc::new(AtomicBool::new(konfig::einstellungen_laden().dunkel));

    let daten = konfig::modelle_laden();
    {
        let mut zz = z.lock().unwrap();
        zz.api_port = daten.api_port;
        if let Err(e) = api::starten(daten.api_port, z.clone(), kern_tx.clone(), ui_tx.clone(), Box::new(wecker(ctx_platz.clone()))) {
            zz.api_meldung = Some(format!("API-Port {} belegt ({e}) – läuft schon eine andere Steuerung?", daten.api_port));
        }
    }
    {
        let e = konfig::einstellungen_laden();
        if let Err(f) = weiche::starten(e.weiche_port, z.clone(), kern_tx.clone()) {
            z.lock().unwrap().log(format!("Weiche: Port {} belegt ({f})", e.weiche_port), kern::Art::Warn);
        }
        let zl = z.clone();
        // beim Start und danach alle 6 Stunden: neue Modelle der Anbieter holen; Neustart nur bei Aenderung
        std::thread::spawn(move || {
            loop {
                litellm::aktualisieren(&zl);
                std::thread::sleep(std::time::Duration::from_secs(6 * 3600));
            }
        });
    }
    tray::starten(z.clone(), kern_tx.clone(), ui_tx, Box::new(wecker(ctx_platz.clone())), dunkel.clone());

    let mut ansicht = egui::ViewportBuilder::default();
    if versteckt {
        ansicht = ansicht.with_position([-32000.0, -32000.0]);
    }
    let optionen = eframe::NativeOptions {
        viewport: ansicht
            .with_title(konfig::NAME)
            .with_inner_size([1240.0, 820.0])
            .with_min_inner_size([900.0, 560.0])
            .with_icon(ui::fenster_symbol())
            .with_visible(!versteckt)
            // versteckt: ohne Fokus und ausserhalb des Bildschirms anlegen; eframe zeigt das Fenster
            // nach dem ersten Bild immer, die App blendet es dann sofort aus
            .with_active(!versteckt),
        ..Default::default()
    };
    eframe::run_native(
        konfig::NAME,
        optionen,
        Box::new(move |cc| {
            *ctx_platz.lock().unwrap() = Some(cc.egui_ctx.clone());
            Ok(Box::new(ui::App::neu(cc, z, kern_tx, ui_rx, dunkel, versteckt)))
        }),
    )
}

/// Alle Ansichten ausserhalb des Bildschirms rendern und speichern (siehe ui::bilder)
#[cfg(debug_assertions)]
fn bilder_rendern(ordner: &str, groesse: &str) -> eframe::Result {
    let (b, h) = groesse.split_once('x').and_then(|(b, h)| Some((b.parse().ok()?, h.parse().ok()?))).unwrap_or((1200.0, 780.0));
    let ordner = std::path::PathBuf::from(ordner);
    let z: kern::Geteilt = Arc::new(Mutex::new(ui::bilder::beispiel(false)));
    let (kern_tx, _kern_rx) = std::sync::mpsc::channel();
    let (_ui_tx, ui_rx) = std::sync::mpsc::channel();
    // Modelllisten der Anbieter holen, ohne etwas zu schreiben oder zu starten
    std::thread::spawn(|| litellm::konfiguration(konfig::einstellungen_laden().weiche_port));
    let optionen = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Llama Control Bilder")
            .with_position([-32000.0, -32000.0])
            .with_inner_size([b, h])
            .with_taskbar(false)
            .with_active(false),
        ..Default::default()
    };
    eframe::run_native(
        "llama_control_bilder",
        optionen,
        Box::new(move |cc| {
            let mut app = ui::App::neu(cc, z, kern_tx, ui_rx, Arc::new(AtomicBool::new(true)), false);
            app.bilder = Some(ui::bilder::Bilderlauf::neu(ordner));
            Ok(Box::new(app))
        }),
    )
}

/// Die Schritte der Einrichtung ohne Fenster ausfuehren: `--einrichten llama | modelle <Ordner> | litellm | comfy <Ordner> |
/// entpacken <7z> <Ziel>`; mit LLAMA_CONTROL_DATEN in einem Testordner
#[cfg(debug_assertions)]
fn einrichten_testen(a: &[String]) {
    let z: kern::Geteilt = Arc::new(Mutex::new(Default::default()));
    let v = vorgang::Vorgang::default();
    let pfad = |i: usize| std::path::PathBuf::from(a.get(i).cloned().unwrap_or_default());
    let r = v.ausfuehren("Start", |v| match a[0].as_str() {
        "llama" => {
            let n = updater::neueste_version()?.ok_or("kein Paket")?;
            println!("{} {} {:?}", n.build, n.variante, n.pakete.iter().map(|p| &p.name).collect::<Vec<_>>());
            updater::installieren(&updater::herunterladen(&n, v)?)?;
            Ok(format!("{:?}", updater::lokaler_build()))
        }
        "modelle" => {
            konfig::ordner_setzen(|e| e.modell_ordner = a[1].clone());
            let mut d = konfig::modelle_laden();
            for p in konfig::bibliothek_durchsuchen(&d.modelle) {
                let m = konfig::modell_aus_datei(&p, &d.modelle);
                println!("{:60} {:>7} Bildteil {}", m.id, m.kontext, m.mmproj.is_some());
                d.modelle.push(m);
            }
            konfig::modelle_speichern(&d)?;
            Ok(d.modelle.len().to_string())
        }
        "litellm" => litellm::einrichten(v, &z),
        "comfy" => comfy::uebernehmen(&pfad(1)),
        "entpacken" => {
            laden::siebenz_entpacken(&pfad(1), &pfad(2), &|g, t| v.fortschritt(g, t)).map(|()| format!("{:?}", v.stand().fortschritt))
        }
        x => Err(format!("unbekannt: {x}")),
    });
    println!("{r:?}");
    for (t, _) in &z.lock().unwrap().protokoll {
        println!("  {t}");
    }
    litellm::stoppen();
}
