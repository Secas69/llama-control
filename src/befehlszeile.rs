//! Aufrufe ohne Fenster: `--mcp`, `--websuche`, `--arbeitsordner <Ordner>`, `--bildwerkzeug <Port>`, `--plan [Modell-id]`, `--update-pruefen`. In Debug-Builds auch
//! `--einrichten …` (Schritte der Einrichtung) und der Ersatz fuer llama-server (`attrappe`).

use crate::analyse::Analyse;
use crate::konfig::{self, Modell};
use crate::speicher::{Speicher, gb};
use crate::{arbeitsordner, bildwerkzeug, llamacpp, mcp, plan, startbefehl, websuche};
use std::time::Instant;

/// Fuehrt einen solchen Aufruf aus; false, wenn das Fenster gemeint ist
pub fn ausfuehren(argv: &[String]) -> bool {
    let stelle = |name: &str| argv.iter().position(|a| a == name);
    #[cfg(debug_assertions)]
    if crate::attrappe::aktiv() {
        if stelle("--version").is_some() {
            return true;
        }
        if stelle("--alias").is_some() {
            crate::attrappe::lauf(argv);
            return true;
        }
    }
    #[cfg(debug_assertions)]
    if let Some(i) = stelle("--einrichten") {
        einrichten(&argv[i + 1..]);
        return true;
    }
    if stelle("--mcp").is_some() {
        mcp::lauf();
    } else if stelle("--websuche").is_some() {
        websuche::lauf();
    } else if let Some(i) = stelle("--bildwerkzeug") {
        bildwerkzeug::lauf(argv.get(i + 1).map_or("8098", String::as_str));
    } else if let Some(i) = stelle("--arbeitsordner") {
        if let Some(ordner) = argv.get(i + 1) {
            arbeitsordner::lauf(ordner.as_ref(), stelle(arbeitsordner::VERLASSEN).is_some());
        }
    } else if stelle("--update-pruefen").is_some() {
        print!("{}", llamacpp::pruefen_text());
    } else if let Some(i) = stelle("--plan") {
        plaene_ausgeben(argv.get(i + 1));
    } else {
        return false;
    }
    true
}

/// Analyse, Speicherplan und Befehl fuer ein Modell oder alle
fn plaene_ausgeben(nur: Option<&String>) {
    let s = Speicher::jetzt();
    let (gpu, ram) = ((gb(s.gpu_frei), gb(s.gpu_gesamt)), (gb(s.ram_frei), gb(s.ram_gesamt)));
    println!("GPU frei {} von {} GB, RAM frei {} von {} GB", gpu.0, gpu.1, ram.0, ram.1);
    for m in konfig::modelle_laden().modelle.iter().filter(|m| nur.is_none_or(|n| *n == m.id)) {
        println!("\n== {} ({})", m.anzeige(), m.id);
        let beginn = Instant::now();
        match Analyse::lesen(m) {
            Ok(a) => plan_ausgeben(m, &a, beginn.elapsed().as_millis(), &s),
            Err(e) => println!("  nicht lesbar: {e}"),
        }
    }
}

fn plan_ausgeben(m: &Modell, a: &Analyse, ms: u128, speicher: &Speicher) {
    println!(
        "  {} · {} · dicht {} GB · Experten {} GB · Engram {} {} GB · MTP {} · Attn-Schichten {}/{} · KV q8 {:.1} KiB/Token + Fenster {:.1} KiB × {} · Kontext max {} · Bild {} GB  ({ms} ms)",
        a.architektur,
        a.haupt_typ,
        gb(a.dicht_mib),
        gb(a.experten_mib),
        a.ple_typ,
        gb(a.ple_mib),
        a.hat_mtp,
        a.attn_schichten,
        a.schichten,
        a.kv_kib_q8,
        a.kv_swa_kib_q8,
        a.fenster,
        a.kontext_max,
        gb(a.mmproj_mib),
    );
    for f in &a.engramme {
        println!("  Engram: {} · {} GB", f.titel(), gb(f.mib));
    }
    let p = konfig::profil_zuletzt(m);
    let plan = plan::planen(m, a, &p, plan::messungen_laden().get(&m.id), speicher);
    println!(
        "  Profil {} · Kontext {} · Modus {} · GPU {} GB · RAM {} GB · Cache {} MiB · KV {:.1} KiB ({}) · Ampel {:?}",
        p.name,
        p.kontext,
        plan.modus,
        gb(plan.gpu_bedarf()),
        gb(plan.ram_bedarf()),
        plan.cache_mib,
        plan.kv_kib,
        plan.kv_quelle,
        plan.ampel()
    );
    for h in &plan.hinweise {
        println!("  Hinweis: {h}");
    }
    let server = llamacpp::server_finden().unwrap_or_default();
    println!("  {}", startbefehl::als_text(&server, &startbefehl::bauen(m, a, &p, &plan, &konfig::einstellungen_laden())));
}

/// `--einrichten llama | modelle <Ordner> | litellm | comfy <Ordner> | entpacken <7z> <Ziel>`;
/// mit LLAMA_CONTROL_DATEN in einem Testordner
#[cfg(debug_assertions)]
fn einrichten(a: &[String]) {
    use crate::{comfy, kern, litellm, pakete, startmodelle, vorgang::Vorgang};
    use std::path::Path;
    let z = kern::Geteilt::default();
    let angabe = |i: usize| Path::new(a.get(i).map_or("", String::as_str));
    let ergebnis = Vorgang::default().ausfuehren("Start", |v| match a.first().map_or("", String::as_str) {
        "llama" => {
            let f = llamacpp::neueste_fassung()?;
            println!("{} {} {:?}", f.build, f.variante, f.pakete.iter().map(|p| &p.name).collect::<Vec<_>>());
            llamacpp::installieren(&llamacpp::herunterladen(&f, v)?)?;
            Ok(format!("{:?}", llamacpp::installierter_build()))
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
        "startmodell" => {
            let m = &startmodelle::ALLE[a.get(1).and_then(|n| n.parse().ok()).unwrap_or(0)];
            let pfad = m.holen(v)?;
            let mut d = konfig::modelle_laden();
            d.modelle.push(m.eintrag(&pfad, &d.modelle));
            konfig::modelle_speichern(&d).map(|()| pfad.display().to_string())
        }
        "litellm" => litellm::einrichten(v, &z),
        "comfy" => comfy::uebernehmen(angabe(1)),
        // gefundene Bildmodelle und ihre Arbeitsablaeufe, zum Pruefen mit ComfyUI
        "bildmodelle" => {
            let fund = comfy::neue_bildmodelle(&comfy::einstellungen_laden(), &[]);
            let auftrag = comfy::Auftrag { prompt: "a red apple".into(), breite: 832, hoehe: 1216, anzahl: 1, seed: 1 };
            for m in &fund.neu {
                println!("{}", serde_json::json!({"modell": m, "ablauf": comfy::arbeitsablauf(m, &auftrag)}));
            }
            Ok(format!("{:?}", fund.unvollstaendig))
        }
        "entpacken" => pakete::siebenz_entpacken(angabe(1), angabe(2), v).map(|()| format!("{:?}", v.stand().fortschritt)),
        x => Err(format!("unbekannt: {x}")),
    });
    println!("{ergebnis:?}");
    z.lesen().protokoll.iter().for_each(|(zeile, _)| println!("  {zeile}"));
    litellm::stoppen();
}
