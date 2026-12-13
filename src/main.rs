//! Llama Control: Steuerung fuer llama.cpp-Server mit Fenster und Infobereich-Symbol.
//! Fenster schliessen = in den Infobereich; beenden ueber das Menue am Symbol.
#![windows_subsystem = "windows"]

mod api;
mod gguf;
mod kern;
mod mcp;
mod konfig;
mod plan;
mod system;
mod tray;
mod ui;
mod updater;

use eframe::egui;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
use windows_sys::Win32::System::Threading::CreateMutexW;

/// `LlamaControl.exe --plan [modell-id]`: Analyse, Speicherplan und Befehl ausgeben (ohne Fenster)
fn plan_ausgeben(nur: Option<String>) {
    let daten = konfig::modelle_laden();
    let gpu = system::gpu();
    let (ram_gesamt, ram_frei) = system::ram_mib();
    let u = plan::Umgebung {
        gpu_frei: gpu.as_ref().map(|g| g.frei).unwrap_or(0.0),
        gpu_gesamt: gpu.as_ref().map(|g| g.gesamt).unwrap_or(0.0),
        ram_frei,
        ram_gesamt,
    };
    println!("GPU frei {} von {} GB, RAM frei {} von {} GB", system::gb(u.gpu_frei), system::gb(u.gpu_gesamt), system::gb(ram_frei), system::gb(ram_gesamt));
    let messungen = plan::messungen_laden();
    let einst = konfig::einstellungen_laden();
    for m in daten.modelle.iter().filter(|m| nur.as_ref().map(|n| n == &m.id).unwrap_or(true)) {
        println!("\n== {} ({})", m.anzeige(), m.id);
        let t = std::time::Instant::now();
        match kern::analyse_holen(m) {
            Err(e) => println!("  nicht lesbar: {e}"),
            Ok((a, e)) => {
                println!(
                    "  {} · {} · dicht {} GB · Experten {} GB · Engram {} {} GB · MTP {} · Attn-Schichten {}/{} · KV q8 {:.1} KiB/Token + Fenster {:.1} KiB × {} · Kontext max {} · Bild {} GB  ({} ms)",
                    a.architektur, a.haupt_typ, system::gb(a.dicht_mib), system::gb(a.experten_mib), a.ple_typ, system::gb(a.ple_mib),
                    a.hat_mtp, a.attn_schichten, a.schichten, a.kv_kib_q8_geschaetzt, a.kv_swa_kib_q8, a.fenster, a.kontext_max, system::gb(a.mmproj_mib), t.elapsed().as_millis()
                );
                for f in &e {
                    println!("  Engram: {} · {} GB", f.titel(), system::gb(f.mib));
                }
                let name = einst.profil_je_modell.get(&m.id).cloned().unwrap_or_else(|| "Standard".into());
                let p = konfig::profil_laden(m, &name);
                let pl = plan::planen(m, &a, &p, &e, messungen.get(&m.id), &u);
                println!(
                    "  Profil {} · Kontext {} · Modus {} · GPU {} GB · RAM {} GB · Cache {} MiB · KV {:.1} KiB ({}) · Ampel {:?}",
                    p.name, p.kontext, pl.modus, system::gb(pl.gpu_bedarf()), system::gb(pl.ram_bedarf()), pl.cache_mib, pl.kv_kib, pl.kv_quelle, pl.ampel()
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
    // nur eine Instanz: eine zweite holt das Fenster der ersten nach vorn
    let name = system::breit("Local\\LlamaControl");
    unsafe {
        CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let daten = konfig::modelle_laden();
            let agent: ureq::Agent = ureq::Agent::config_builder()
                .timeout_global(Some(std::time::Duration::from_secs(2)))
                .build()
                .into();
            let _ = agent.post(&format!("http://127.0.0.1:{}/fenster", daten.api_port)).send_empty();
            return Ok(());
        }
    }
    let versteckt = std::env::args().any(|a| a == "--versteckt");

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
        if let Err(e) = api::starten(
            daten.api_port,
            z.clone(),
            kern_tx.clone(),
            ui_tx.clone(),
            Box::new(wecker(ctx_platz.clone())),
        ) {
            zz.api_meldung = Some(format!("API-Port {} belegt ({e}) – läuft schon eine andere Steuerung?", daten.api_port));
        }
    }
    tray::starten(z.clone(), kern_tx.clone(), ui_tx, Box::new(wecker(ctx_platz.clone())), dunkel.clone());

    let mut ansicht = egui::ViewportBuilder::default();
    if versteckt {
        ansicht = ansicht.with_position([-32000.0, -32000.0]);
    }
    let optionen = eframe::NativeOptions {
        viewport: ansicht
            .with_title(konfig::NAME)
            .with_inner_size([1040.0, 680.0])
            .with_min_inner_size([760.0, 480.0])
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
