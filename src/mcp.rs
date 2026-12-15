//! MCP-Server (stdio, JSON-RPC 2.0): `LlamaControl.exe --mcp`.
//! Analysen, Speicherplaene und Profile rechnet er selbst; Start/Stopp/Wechsel gehen an die
//! laufende Steuerung (API 8099). Laeuft keine, startet er sie unsichtbar (--versteckt),
//! damit nie ein Fenster den Fokus nimmt.

use crate::analyse::Analyse;
use crate::konfig::{self, Modell, Profil};
use crate::plan::{Plan, Teil};
use crate::speicher::Speicher;
use crate::{felder, kern, llamacpp, netz, plan, prozess, startbefehl, system};
use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::path::Path;
use std::time::{Duration, Instant};

const VERSION: &str = "2025-06-18";

// ---------------------------------------------------------------- JSON-RPC

pub fn lauf() {
    let steuerung = Fernsteuerung { port: konfig::modelle_laden().api_port };
    bedienen(|methode, parameter| beantworten(&steuerung, methode, parameter));
}

/// Liest Anfragen von stdin und schreibt die Antworten nach stdout; `Err` heisst unbekannte Methode
pub fn bedienen(beantworten: impl Fn(&str, &Value) -> Result<Value, String>) {
    let mut ausgang = std::io::stdout().lock();
    for zeile in std::io::stdin().lock().lines().map_while(Result::ok).filter(|z| !z.trim().is_empty()) {
        let antwort = match serde_json::from_str::<Value>(&zeile) {
            Err(_) => json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": "Parse error"}}),
            Ok(anfrage) => {
                let Some(id) = anfrage.get("id") else { continue }; // Benachrichtigung
                match beantworten(felder::text(&anfrage, "method"), &anfrage["params"]) {
                    Ok(r) => json!({"jsonrpc": "2.0", "id": id, "result": r}),
                    Err(m) => json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": m}}),
                }
            }
        };
        let _ = writeln!(ausgang, "{antwort}");
        let _ = ausgang.flush();
    }
}

/// Antwort auf „initialize“
pub fn begruessung(parameter: &Value, name: &str, anleitung: &str) -> Value {
    json!({
        "protocolVersion": parameter.get("protocolVersion").and_then(Value::as_str).unwrap_or(VERSION),
        "capabilities": {"tools": {"listChanged": false}},
        "serverInfo": {"name": name, "version": env!("CARGO_PKG_VERSION")},
        "instructions": anleitung
    })
}

/// Fehler = unbekannte Methode. Scheitert ein Werkzeug, steht das im Ergebnis.
fn beantworten(steuerung: &Fernsteuerung, methode: &str, parameter: &Value) -> Result<Value, String> {
    Ok(match methode {
        "initialize" => begruessung(
            parameter,
            "llama-control",
            "Steuert die lokalen llama.cpp-Modelle über Llama Control. Vor dem Start mit `speicherplan` prüfen, ob es passt (ampel). Laufende Modelle belegen die GPU; `wechseln` stoppt das alte Modell. Nie ohne Auftrag ein Modell stoppen, das jemand benutzt.",
        ),
        "ping" => json!({}),
        "tools/list" => json!({"tools": werkzeuge()}),
        "tools/call" => match aufrufen(steuerung, felder::text(parameter, "name"), &Angaben(&parameter["arguments"])) {
            Ok(wert) => json!({"content": [{"type": "text", "text": format!("{wert:#}")}]}),
            Err(e) => json!({"content": [{"type": "text", "text": e}], "isError": true}),
        },
        "resources/list" => json!({"resources": []}),
        "prompts/list" => json!({"prompts": []}),
        _ => return Err(format!("Methode unbekannt: {methode}")),
    })
}

// ---------------------------------------------------------------- Werkzeuge

fn werkzeuge() -> Value {
    let modell = json!({"type": "string", "description": "Modell-id aus `modelle` (z. B. qwen4)"});
    let profil = json!({"type": "string", "description": "Profilname (Standard, wenn leer: zuletzt benutztes Profil)"});
    json!([
        {"name": "status", "description": "Zustand der Steuerung: läuft ein Modell, ist es bereit, welches, Port, PID, Token/s, freier GPU-/RAM-Speicher.",
         "inputSchema": {"type": "object", "properties": {}}},
        {"name": "modelle", "description": "Alle eingetragenen Modelle mit id, Name, Datei, Standard-Kontext und ob geladen.",
         "inputSchema": {"type": "object", "properties": {}}},
        {"name": "modell_analyse", "description": "Liest den GGUF-Kopf: Architektur, Quantisierung, Gewichte, Experten (MoE), Engram-Tabelle (per_layer_token_embd) und alle vorhandenen Engram-Fassungen, MTP, Kontext, KV je Token, Sliding Window.",
         "inputSchema": {"type": "object", "properties": {"modell": modell}, "required": ["modell"]}},
        {"name": "speicherplan", "description": "Speicherplan (GPU/RAM/SSD, Ampel gruen/gelb/rot, Hinweise) und der fertige llama-server-Befehl für ein Modell und Profil. Mit `aenderungen` lassen sich Profilwerte probehalber überschreiben, ohne zu speichern (z. B. {\"kontext\":131072,\"modus\":\"gpu\",\"engram\":\"eingebaut\"}).",
         "inputSchema": {"type": "object", "properties": {"modell": modell, "profil": profil,
            "aenderungen": {"type": "object", "description": "Profilfelder wie in profil_lesen"}}, "required": ["modell"]}},
        {"name": "profile", "description": "Namen der gespeicherten Profile eines Modells.",
         "inputSchema": {"type": "object", "properties": {"modell": modell}, "required": ["modell"]}},
        {"name": "profil_lesen", "description": "Alle Werte eines Profils. Felder: kontext, kv (q8_0|f16|q4_0), denken, ohne_bild, modus (auto|gpu|cache|cpu), mtp (auto|an|aus), mtp_n, port, parameter{ngl,threads,threads_batch,batch,ubatch,flash,temp,top_p,top_k,min_p,repeat_penalty,presence_penalty,frequency_penalty,seed,n_predict}, ohne_denken{temp,top_p,top_k,min_p,presence_penalty}, engram (auto|eingebaut|Dateipfad), engram_ablage (ssd|ram), cache_mib (0=auto), cpu_share, cache_ram_mib, bild_ort (auto|gpu|cpu), extra.",
         "inputSchema": {"type": "object", "properties": {"modell": modell, "profil": profil}, "required": ["modell"]}},
        {"name": "profil_speichern", "description": "Speichert ein Profil. `werte` wird in das bestehende Profil (oder `basis`) eingemischt; nicht genannte Felder bleiben. Neuer Name legt ein neues Profil an.",
         "inputSchema": {"type": "object", "properties": {"modell": modell,
            "profil": {"type": "string", "description": "Name, unter dem gespeichert wird"},
            "basis": {"type": "string", "description": "Profil, von dem ausgegangen wird (Standard: gleicher Name, sonst Standard)"},
            "werte": {"type": "object"}}, "required": ["modell", "profil", "werte"]}},
        {"name": "starten", "description": "Startet ein Modell, wenn kein anderes läuft. Kehrt sofort zurück; mit `warten`=true wartet es, bis das Modell bereit ist (bis 240 s).",
         "inputSchema": {"type": "object", "properties": {"modell": modell, "profil": profil,
            "warten": {"type": "boolean"}}, "required": ["modell"]}},
        {"name": "wechseln", "description": "Stoppt das laufende Modell und startet das gewünschte (optional mit Profil). `warten`=true wartet auf Bereitschaft.",
         "inputSchema": {"type": "object", "properties": {"modell": modell, "profil": profil,
            "warten": {"type": "boolean"}}, "required": ["modell"]}},
        {"name": "stoppen", "description": "Beendet den llama-server; VRAM und RAM werden frei.",
         "inputSchema": {"type": "object", "properties": {}}},
        {"name": "neustarten", "description": "Startet das laufende Modell mit seinem Profil neu.",
         "inputSchema": {"type": "object", "properties": {"warten": {"type": "boolean"}}}},
        {"name": "protokoll", "description": "Letzte Zeilen des Steuerungs-Protokolls und des llama-server-Startprotokolls (Fehler, Puffergrößen).",
         "inputSchema": {"type": "object", "properties": {"zeilen": {"type": "integer", "description": "Standard 40"}}}},
        {"name": "messwerte", "description": "Gemessene Werte vom letzten Start je Modell (KV, Puffer, GPU gesamt), mit denen der Speicherplan rechnet.",
         "inputSchema": {"type": "object", "properties": {}}},
        {"name": "testanfrage", "description": "Schickt einen Prompt an das laufende Modell (OpenAI-Schnittstelle) und gibt Antwort und Tempo (Token/s) zurück.",
         "inputSchema": {"type": "object", "properties": {"text": {"type": "string"},
            "max_tokens": {"type": "integer", "description": "Standard 300"},
            "denken": {"type": "string", "description": "reasoning_effort: off|low|high (Standard low)"}}, "required": ["text"]}}
    ])
}

/// Angaben zu einem Werkzeugaufruf
struct Angaben<'a>(&'a Value);

impl<'a> Angaben<'a> {
    fn text(&self, name: &str) -> Option<&'a str> {
        Some(felder::text(self.0, name)).filter(|t| !t.is_empty())
    }

    fn noetig(&self, name: &str) -> Result<&'a str, String> {
        self.text(name).ok_or_else(|| format!("{name} fehlt"))
    }

    fn modell(&self) -> Result<Modell, String> {
        konfig::modell_finden(self.noetig("modell")?)
    }

    /// das genannte Profil, sonst das zuletzt benutzte
    fn profil(&self, m: &Modell) -> Profil {
        self.text("profil").map_or_else(|| konfig::profil_zuletzt(m), |n| konfig::profil_laden(m, n))
    }
}

fn aufrufen(steuerung: &Fernsteuerung, werkzeug: &str, a: &Angaben) -> Result<Value, String> {
    let warten = felder::ja(a.0, "warten");
    match werkzeug {
        "status" => {
            let mut status = steuerung.holen("/status")?;
            let s = Speicher::jetzt();
            if s.gpu_gesamt > 0.0 {
                status["gpu_frei_gib"] = gib(s.gpu_frei);
                status["gpu_gesamt_gib"] = gib(s.gpu_gesamt);
            }
            status["ram_frei_gib"] = gib(s.ram_frei);
            status["ram_gesamt_gib"] = gib(s.ram_gesamt);
            Ok(status)
        }
        "modelle" => steuerung.holen("/modelle"),
        "modell_analyse" => {
            let m = a.modell()?;
            Ok(analyse_json(&m, &Analyse::lesen(&m)?))
        }
        "speicherplan" => {
            let m = a.modell()?;
            let profil = mit_aenderungen(&a.profil(&m), &a.0["aenderungen"])?;
            let analyse = Analyse::lesen(&m)?;
            let plan = plan::planen(&m, &analyse, &profil, plan::messungen_laden().get(&m.id), &Speicher::jetzt());
            Ok(plan_json(&m, &analyse, &profil, &plan))
        }
        "profile" => Ok(json!(konfig::profile_liste(&a.modell()?))),
        "profil_lesen" => als_json(&a.profil(&a.modell()?)),
        "profil_speichern" => {
            let m = a.modell()?;
            let name = a.noetig("profil")?;
            if !konfig::profilname_gueltig(name) {
                return Err("Ungültiger Profilname.".into());
            }
            let gibt_es = konfig::profile_liste(&m).iter().any(|n| n == name);
            let basis = a.text("basis").unwrap_or(if gibt_es { name } else { konfig::STANDARD });
            let mut p = mit_aenderungen(&konfig::profil_laden(&m, basis), &a.0["werte"])?;
            p.name = name.to_string();
            konfig::profil_speichern(&m, &p)?;
            Ok(json!({"ok": true, "profil": p}))
        }
        "starten" | "wechseln" => {
            let pfad = if werkzeug == "starten" { "/start" } else { "/wechsel" };
            steuerung.befehlen(pfad, json!({"modell": a.noetig("modell")?, "profil": a.text("profil")}), warten)
        }
        "stoppen" => steuerung.befehlen("/stopp", json!({}), false),
        "neustarten" => steuerung.befehlen("/neustart", json!({}), warten),
        "protokoll" => {
            let anzahl = felder::zahl(a.0, "zeilen").unwrap_or(40) as usize;
            let start = prozess::letzte_zeilen(&kern::log_pfad(), anzahl, |z| !z.contains("unused tensor"));
            Ok(json!({"steuerung": steuerung.holen("/protokoll").ok(), "start_log": start}))
        }
        "messwerte" => als_json(&plan::messungen_laden()),
        "testanfrage" => testanfrage(steuerung, a),
        _ => Err(format!("Unbekanntes Werkzeug: {werkzeug}")),
    }
}

fn als_json(wert: &impl serde::Serialize) -> Result<Value, String> {
    serde_json::to_value(wert).map_err(|e| e.to_string())
}

fn gib(mib: f64) -> Value {
    json!(mib / 1024.0)
}

fn mit_aenderungen(p: &Profil, aenderungen: &Value) -> Result<Profil, String> {
    let mut v = als_json(p)?;
    if !aenderungen.is_null() {
        einmischen(&mut v, aenderungen);
    }
    serde_json::from_value(v).map_err(|e| format!("Ungültige Profilwerte: {e}"))
}

/// Uebernimmt nur die genannten Felder, auch in verschachtelten Objekten
fn einmischen(basis: &mut Value, aenderung: &Value) {
    match (basis, aenderung) {
        (Value::Object(b), Value::Object(a)) => a.iter().for_each(|(k, v)| einmischen(b.entry(k.clone()).or_insert(Value::Null), v)),
        (b, a) => *b = a.clone(),
    }
}

fn analyse_json(m: &Modell, a: &Analyse) -> Value {
    let eingebaut = (a.ple_mib > 0.0).then(|| json!({"typ": a.ple_typ, "gib": gib(a.ple_mib)}));
    let fassungen: Vec<Value> =
        a.engramme.iter().map(|f| json!({"schluessel": f.schluessel, "typ": f.typ, "gib": gib(f.mib), "kld_unsloth": f.kld()})).collect();
    json!({
        "modell": m.id, "name": m.anzeige(), "datei": m.datei, "dateien": a.dateien,
        "architektur": a.architektur, "quantisierung": a.haupt_typ,
        "gewichte_gib": gib(a.gewichte_mib()), "dicht_gib": gib(a.dicht_mib),
        "experten_gib": gib(a.experten_mib), "moe": a.ist_moe(),
        "engram_eingebaut": eingebaut, "engram_fassungen": fassungen,
        "mtp": a.hat_mtp, "kontext_max": a.kontext_max,
        "attention_schichten": a.attn_schichten, "schichten": a.schichten,
        "kv_kib_je_token_q8_geschaetzt": a.kv_kib_q8,
        "sliding_window": a.fenster, "kv_fenster_kib_q8": a.kv_swa_kib_q8,
        "bildteil_gib": gib(a.mmproj_mib),
    })
}

fn plan_json(m: &Modell, a: &Analyse, p: &Profil, plan: &Plan) -> Value {
    let teile = |t: &[(Teil, f64)]| -> Vec<Value> { t.iter().map(|(x, mib)| json!({"teil": x.name(), "gib": gib(*mib)})).collect() };
    let server = llamacpp::server_finden().unwrap_or_default();
    json!({
        "modell": m.id, "profil": p.name, "modus": plan.modus.to_string(),
        "ampel": format!("{:?}", plan.ampel()).to_lowercase(),
        "gpu_bedarf_gib": gib(plan.gpu_bedarf()), "gpu_frei_gib": gib(plan.speicher.gpu_frei),
        "ram_bedarf_gib": gib(plan.ram_bedarf()), "ram_frei_gib": gib(plan.speicher.ram_frei),
        "gpu": teile(&plan.gpu), "ram": teile(&plan.ram), "ssd": teile(&plan.ssd),
        "experten_cache_mib": plan.cache_mib, "mtp": plan.mtp_an,
        "bildteil": if !plan.bild_an { "aus" } else if plan.bild_gpu { "gpu" } else { "cpu" },
        "engram": plan.engram.as_ref().map(|f| json!({"typ": f.typ, "datei": f.pfad, "gib": gib(f.mib)})),
        "kontext_ganz_auf_gpu_bis": plan.kontext_gpu, "kv_kib_je_token": plan.kv_kib, "kv_quelle": plan.kv_quelle,
        "hinweise": plan.hinweise,
        "befehl": startbefehl::als_text(&server, &startbefehl::bauen(m, a, p, plan, &konfig::einstellungen_laden())),
        "hinweis_status": "Laeuft dieses Modell gerade, zaehlt sein Speicher als belegt; dann zeigt der Plan zu wenig frei.",
    })
}

/// Fragt das laufende Modell direkt und misst dabei das Tempo
fn testanfrage(steuerung: &Fernsteuerung, a: &Angaben) -> Result<Value, String> {
    let status = steuerung.holen("/status")?;
    if !felder::ja(&status, "bereit") {
        return Err("Kein Modell bereit.".into());
    }
    let anfrage = json!({
        "model": status["modell"],
        "messages": [{"role": "user", "content": a.noetig("text")?}],
        "max_tokens": felder::zahl(a.0, "max_tokens").unwrap_or(300),
        "reasoning_effort": a.text("denken").unwrap_or("low"),
    });
    let url = format!("http://127.0.0.1:{}/v1/chat/completions", felder::zahl(&status, "port").unwrap_or(8080));
    let antwort = netz::json(netz::agent_lokal(Duration::from_secs(600)).post(&url).send_json(&anfrage))?;
    let (nachricht, tempo) = (&antwort["choices"][0]["message"], &antwort["timings"]);
    Ok(json!({
        "antwort": nachricht["content"], "denken": nachricht["reasoning_content"],
        "prompt_token": tempo["prompt_n"], "prompt_tok_s": tempo["prompt_per_second"],
        "ausgabe_token": tempo["predicted_n"], "ausgabe_tok_s": tempo["predicted_per_second"],
        "fehler": antwort["error"],
    }))
}

// ---------------------------------------------------------------- Laufende Steuerung

/// Spricht mit der Steuer-API und startet die Steuerung, wenn keine laeuft
struct Fernsteuerung {
    port: u16,
}

impl Fernsteuerung {
    fn url(&self, pfad: &str) -> String {
        format!("http://127.0.0.1:{}{pfad}", self.port)
    }

    fn erreichbar(&self) -> bool {
        netz::agent_lokal(Duration::from_millis(800)).get(&self.url("/health")).call().is_ok()
    }

    fn sicherstellen(&self) -> Result<(), String> {
        if self.erreichbar() {
            return Ok(());
        }
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let mut befehl = system::befehl(&exe);
        befehl.arg("--versteckt").current_dir(exe.parent().unwrap_or(Path::new(".")));
        befehl.spawn().map_err(|e| format!("Steuerung nicht startbar: {e}"))?;
        let beginn = Instant::now();
        while beginn.elapsed() < Duration::from_secs(15) {
            std::thread::sleep(Duration::from_millis(300));
            if self.erreichbar() {
                return Ok(());
            }
        }
        Err("Steuerung startet nicht (API nicht erreichbar).".into())
    }

    fn holen(&self, pfad: &str) -> Result<Value, String> {
        self.sicherstellen()?;
        netz::json(netz::agent_lokal(Duration::from_secs(120)).get(&self.url(pfad)).call())
    }

    /// Befehl geben; mit `warten` auch abwarten, bis das Modell bereit ist (hoechstens 240 s)
    fn befehlen(&self, pfad: &str, angaben: Value, warten: bool) -> Result<Value, String> {
        self.sicherstellen()?;
        let mut antwort = netz::json(netz::agent_lokal(Duration::from_secs(120)).post(&self.url(pfad)).send_json(&angaben))?;
        if warten && felder::ja(&antwort, "ok") {
            antwort["status"] = self.bereit_abwarten(Duration::from_secs(240));
        }
        Ok(antwort)
    }

    fn bereit_abwarten(&self, frist: Duration) -> Value {
        let beginn = Instant::now();
        loop {
            let status = self.holen("/status").unwrap_or_default();
            let fertig = felder::ja(&status, "bereit") || (status.is_object() && !felder::ja(&status, "laeuft"));
            if fertig || beginn.elapsed() >= frist {
                let mut status = if status.is_object() { status } else { json!({}) };
                status["gewartet_s"] = json!(beginn.elapsed().as_secs());
                return status;
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nur_genannte_felder_aendern() {
        let p = mit_aenderungen(&Profil::default(), &json!({"kontext": 4096, "parameter": {"temp": 0.25}})).unwrap();
        assert_eq!((p.kontext, p.parameter.temp, p.parameter.top_k), (4096, 0.25, 40));
        assert_eq!(mit_aenderungen(&p, &Value::Null).unwrap(), p);
        assert!(mit_aenderungen(&p, &json!({"kontext": "viel"})).unwrap_err().contains("Ungültige Profilwerte"));
    }

    #[test]
    fn unbekanntes_wird_gemeldet() {
        let f = Fernsteuerung { port: 1 };
        assert_eq!(beantworten(&f, "ping", &Value::Null), Ok(json!({})));
        assert!(beantworten(&f, "gibts/nicht", &Value::Null).is_err());
        let r = beantworten(&f, "tools/call", &json!({"name": "speicherplan", "arguments": {}})).unwrap();
        assert_eq!((&r["isError"], &r["content"][0]["text"]), (&json!(true), &json!("modell fehlt")));
        assert_eq!(beantworten(&f, "tools/list", &Value::Null).unwrap()["tools"].as_array().unwrap().len(), 14);
    }
}
