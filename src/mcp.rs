//! MCP-Server (stdio, JSON-RPC 2.0): `LlamaControl.exe --mcp`.
//! Analysen, Speicherplaene und Profile rechnet er selbst; Start/Stopp/Wechsel gehen an die
//! laufende Steuerung (API 8099). Laeuft keine, startet er sie unsichtbar (--versteckt),
//! damit nie ein Fenster den Fokus nimmt.

use crate::konfig::{self, Modell, Profil};
use crate::{kern, plan, system};
use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::time::{Duration, Instant};

const VERSION: &str = "2025-06-18";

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
        {"name": "profil_lesen", "description": "Alle Werte eines Profils. Felder: kontext, kv (q8_0|f16|q4_0), denken, ohne_bild, modus (auto|gpu|cache), mtp (auto|an|aus), mtp_n, port, parameter{ngl,threads,threads_batch,batch,ubatch,flash,temp,top_p,top_k,min_p,repeat_penalty,presence_penalty,frequency_penalty,seed,n_predict}, ohne_denken{temp,top_p,top_k,min_p,presence_penalty}, engram (auto|eingebaut|Dateipfad), engram_ablage (ssd|ram), cache_mib (0=auto), cpu_share, cache_ram_mib, bild_ort (auto|gpu|cpu), extra.",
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

struct Verbindung {
    port: u16,
    agent: ureq::Agent,
}

impl Verbindung {
    fn neu() -> Verbindung {
        let port = konfig::modelle_laden().api_port;
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(120)))
            .http_status_as_error(false)
            .build()
            .into();
        Verbindung { port, agent }
    }

    fn erreichbar(&self) -> bool {
        let a: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_millis(800)))
            .build()
            .into();
        a.get(&format!("http://127.0.0.1:{}/health", self.port)).call().is_ok()
    }

    /// Steuerung bei Bedarf unsichtbar starten
    fn sicherstellen(&self) -> Result<(), String> {
        if self.erreichbar() {
            return Ok(());
        }
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        std::process::Command::new(&exe)
            .arg("--versteckt")
            .current_dir(exe.parent().unwrap_or(std::path::Path::new(".")))
            .spawn()
            .map_err(|e| format!("Steuerung nicht startbar: {e}"))?;
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(15) {
            std::thread::sleep(Duration::from_millis(300));
            if self.erreichbar() {
                return Ok(());
            }
        }
        Err("Steuerung startet nicht (API nicht erreichbar).".into())
    }

    fn get(&self, pfad: &str) -> Result<Value, String> {
        self.sicherstellen()?;
        let mut r = self
            .agent
            .get(&format!("http://127.0.0.1:{}{pfad}", self.port))
            .call()
            .map_err(|e| e.to_string())?;
        r.body_mut().read_json::<Value>().map_err(|e| e.to_string())
    }

    fn post(&self, pfad: &str, koerper: Value) -> Result<Value, String> {
        self.sicherstellen()?;
        let mut r = self
            .agent
            .post(&format!("http://127.0.0.1:{}{pfad}", self.port))
            .send_json(&koerper)
            .map_err(|e| e.to_string())?;
        r.body_mut().read_json::<Value>().map_err(|e| e.to_string())
    }

    fn warten_bereit(&self, sekunden: u64) -> Value {
        let t = Instant::now();
        loop {
            if let Ok(s) = self.get("/status") {
                let bereit = s.get("bereit").and_then(|b| b.as_bool()).unwrap_or(false);
                let laeuft = s.get("laeuft").and_then(|b| b.as_bool()).unwrap_or(false);
                // direkt nach dem Startbefehl meldet die Steuerung "laeuft" erst nach ihrer naechsten Pruefung
                let anlauf = t.elapsed().as_secs() < 8;
                if bereit || (!laeuft && !anlauf) || t.elapsed().as_secs() >= sekunden {
                    let mut s = s;
                    s["gewartet_s"] = json!(t.elapsed().as_secs());
                    return s;
                }
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    }
}

fn modell_finden(id: &str) -> Result<Modell, String> {
    konfig::modelle_laden()
        .modelle
        .into_iter()
        .find(|m| m.id == id)
        .ok_or_else(|| format!("Unbekanntes Modell: {id}"))
}

fn profil_fuer(m: &Modell, name: Option<&str>) -> Profil {
    let name = name.map(str::to_string).unwrap_or_else(|| {
        konfig::einstellungen_laden()
            .profil_je_modell
            .get(&m.id)
            .cloned()
            .unwrap_or_else(|| "Standard".into())
    });
    konfig::profil_laden(m, &name)
}

fn einmischen(basis: &mut Value, aenderung: &Value) {
    match (basis, aenderung) {
        (Value::Object(b), Value::Object(a)) => {
            for (k, v) in a {
                einmischen(b.entry(k.clone()).or_insert(Value::Null), v);
            }
        }
        (b, a) => *b = a.clone(),
    }
}

fn mit_aenderungen(p: &Profil, aenderungen: Option<&Value>) -> Result<Profil, String> {
    let Some(a) = aenderungen else { return Ok(p.clone()) };
    let mut v = serde_json::to_value(p).map_err(|e| e.to_string())?;
    einmischen(&mut v, a);
    serde_json::from_value(v).map_err(|e| format!("Ungültige Profilwerte: {e}"))
}

fn analyse_json(m: &Modell) -> Result<Value, String> {
    let (a, e) = kern::analyse_holen(m)?;
    Ok(json!({
        "modell": m.id, "name": m.anzeige(), "datei": m.datei, "dateien": a.dateien,
        "architektur": a.architektur, "quantisierung": a.haupt_typ,
        "gewichte_gib": a.gewichte_mib() / 1024.0, "dicht_gib": a.dicht_mib / 1024.0,
        "experten_gib": a.experten_mib / 1024.0, "moe": a.ist_moe(),
        "engram_eingebaut": if a.ple_mib > 0.0 { json!({"typ": a.ple_typ, "gib": a.ple_mib / 1024.0}) } else { Value::Null },
        "engram_fassungen": e.iter().map(|f| json!({
            "schluessel": f.schluessel, "typ": f.typ, "gib": f.mib / 1024.0,
            "kld_unsloth": plan::engram_kld(&f.typ)})).collect::<Vec<_>>(),
        "mtp": a.hat_mtp, "kontext_max": a.kontext_max,
        "attention_schichten": a.attn_schichten, "schichten": a.schichten,
        "kv_kib_je_token_q8_geschaetzt": a.kv_kib_q8_geschaetzt,
        "sliding_window": a.fenster, "kv_fenster_kib_q8": a.kv_swa_kib_q8,
        "bildteil_gib": a.mmproj_mib / 1024.0,
    }))
}

fn plan_json(m: &Modell, p: &Profil) -> Result<Value, String> {
    let (a, e) = kern::analyse_holen(m)?;
    let gpu = system::gpu();
    let (ram_gesamt, ram_frei) = system::ram_mib();
    let u = plan::Umgebung {
        gpu_frei: gpu.as_ref().map(|g| g.frei).unwrap_or(0.0),
        gpu_gesamt: gpu.as_ref().map(|g| g.gesamt).unwrap_or(0.0),
        ram_frei,
        ram_gesamt,
    };
    let messungen = plan::messungen_laden();
    let pl = plan::planen(m, &a, p, &e, messungen.get(&m.id), &u);
    let teile = |t: &[(plan::Teil, f64)]| -> Vec<Value> {
        t.iter().map(|(x, mib)| json!({"teil": x.name(), "gib": mib / 1024.0})).collect()
    };
    let server = system::llama_server_finden().unwrap_or_default();
    Ok(json!({
        "modell": m.id, "profil": p.name, "modus": pl.modus,
        "ampel": format!("{:?}", pl.ampel()).to_lowercase(),
        "gpu_bedarf_gib": pl.gpu_bedarf() / 1024.0, "gpu_frei_gib": pl.gpu_frei / 1024.0,
        "ram_bedarf_gib": pl.ram_bedarf() / 1024.0, "ram_frei_gib": pl.ram_frei / 1024.0,
        "gpu": teile(&pl.gpu), "ram": teile(&pl.ram), "ssd": teile(&pl.ssd),
        "experten_cache_mib": pl.cache_mib, "mtp": pl.mtp_an,
        "bildteil": if !pl.bild_an { "aus" } else if pl.bild_gpu { "gpu" } else { "cpu" },
        "engram": pl.engram.as_ref().map(|f| json!({"typ": f.typ, "datei": f.pfad, "gib": f.mib / 1024.0})),
        "kv_kib_je_token": pl.kv_kib, "kv_quelle": pl.kv_quelle,
        "hinweise": pl.hinweise,
        "befehl": plan::befehl_text(&server, &plan::argumente(m, &a, p, &pl)),
        "hinweis_status": "Laeuft dieses Modell gerade, zaehlt sein Speicher als belegt; dann zeigt der Plan zu wenig frei.",
    }))
}

fn tail(pfad: &std::path::Path, n: usize) -> Vec<String> {
    let t = std::fs::read_to_string(pfad).unwrap_or_default();
    let z: Vec<&str> = t.lines().filter(|l| !l.contains("unused tensor")).collect();
    z[z.len().saturating_sub(n)..].iter().map(|s| s.to_string()).collect()
}

fn aufrufen(v: &Verbindung, name: &str, arg: &Value) -> Result<Value, String> {
    let s = |k: &str| arg.get(k).and_then(|x| x.as_str()).filter(|x| !x.is_empty());
    let warten = arg.get("warten").and_then(|x| x.as_bool()).unwrap_or(false);
    match name {
        "status" => {
            let mut st = v.get("/status")?;
            if let Some(g) = system::gpu() {
                st["gpu_frei_gib"] = json!(g.frei / 1024.0);
                st["gpu_gesamt_gib"] = json!(g.gesamt / 1024.0);
            }
            let (rg, rf) = system::ram_mib();
            st["ram_frei_gib"] = json!(rf / 1024.0);
            st["ram_gesamt_gib"] = json!(rg / 1024.0);
            Ok(st)
        }
        "modelle" => v.get("/modelle"),
        "modell_analyse" => analyse_json(&modell_finden(s("modell").ok_or("modell fehlt")?)?),
        "speicherplan" => {
            let m = modell_finden(s("modell").ok_or("modell fehlt")?)?;
            let p = mit_aenderungen(&profil_fuer(&m, s("profil")), arg.get("aenderungen"))?;
            plan_json(&m, &p)
        }
        "profile" => Ok(json!(konfig::profile_liste(&modell_finden(s("modell").ok_or("modell fehlt")?)?))),
        "profil_lesen" => {
            let m = modell_finden(s("modell").ok_or("modell fehlt")?)?;
            serde_json::to_value(profil_fuer(&m, s("profil"))).map_err(|e| e.to_string())
        }
        "profil_speichern" => {
            let m = modell_finden(s("modell").ok_or("modell fehlt")?)?;
            let name = s("profil").ok_or("profil fehlt")?;
            if name.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|']) {
                return Err("Ungültiger Profilname.".into());
            }
            let basis_name = s("basis").map(str::to_string).unwrap_or_else(|| {
                if konfig::profile_liste(&m).iter().any(|n| n == name) { name.to_string() } else { "Standard".into() }
            });
            let mut p = mit_aenderungen(&konfig::profil_laden(&m, &basis_name), arg.get("werte"))?;
            p.name = name.to_string();
            konfig::profil_speichern(&m, &p)?;
            Ok(json!({"ok": true, "profil": p}))
        }
        "starten" | "wechseln" => {
            let id = s("modell").ok_or("modell fehlt")?;
            let mut k = json!({"modell": id});
            if let Some(p) = s("profil") {
                k["profil"] = json!(p);
            }
            let mut r = v.post(if name == "starten" { "/start" } else { "/wechsel" }, k)?;
            if warten && r.get("ok").and_then(|x| x.as_bool()).unwrap_or(false) {
                r["status"] = v.warten_bereit(240);
            }
            Ok(r)
        }
        "stoppen" => v.post("/stopp", json!({})),
        "neustarten" => {
            let mut r = v.post("/neustart", json!({}))?;
            if warten && r.get("ok").and_then(|x| x.as_bool()).unwrap_or(false) {
                r["status"] = v.warten_bereit(240);
            }
            Ok(r)
        }
        "protokoll" => {
            let n = arg.get("zeilen").and_then(|x| x.as_u64()).unwrap_or(40) as usize;
            let steuerung = v.get("/protokoll").ok();
            Ok(json!({"steuerung": steuerung, "start_log": tail(&kern::log_pfad(), n)}))
        }
        "messwerte" => serde_json::to_value(plan::messungen_laden()).map_err(|e| e.to_string()),
        "testanfrage" => {
            let st = v.get("/status")?;
            if !st.get("bereit").and_then(|x| x.as_bool()).unwrap_or(false) {
                return Err("Kein Modell bereit.".into());
            }
            let port = st.get("port").and_then(|x| x.as_u64()).unwrap_or(8080);
            let modell = st.get("modell").and_then(|x| x.as_str()).unwrap_or("").to_string();
            let koerper = json!({
                "model": modell,
                "messages": [{"role": "user", "content": s("text").ok_or("text fehlt")?}],
                "max_tokens": arg.get("max_tokens").and_then(|x| x.as_u64()).unwrap_or(300),
                "reasoning_effort": s("denken").unwrap_or("low"),
            });
            let agent: ureq::Agent = ureq::Agent::config_builder()
                .timeout_global(Some(Duration::from_secs(600)))
                .http_status_as_error(false)
                .build()
                .into();
            let mut r = agent
                .post(&format!("http://127.0.0.1:{port}/v1/chat/completions"))
                .send_json(&koerper)
                .map_err(|e| e.to_string())?;
            let a: Value = r.body_mut().read_json().map_err(|e| e.to_string())?;
            let msg = &a["choices"][0]["message"];
            Ok(json!({
                "antwort": msg["content"], "denken": msg.get("reasoning_content"),
                "prompt_token": a["timings"]["prompt_n"], "prompt_tok_s": a["timings"]["prompt_per_second"],
                "ausgabe_token": a["timings"]["predicted_n"], "ausgabe_tok_s": a["timings"]["predicted_per_second"],
                "fehler": a.get("error"),
            }))
        }
        _ => Err(format!("Unbekanntes Werkzeug: {name}")),
    }
}

pub fn lauf() {
    let v = Verbindung::neu();
    let stdin = std::io::stdin();
    let mut aus = std::io::stdout().lock();
    for zeile in stdin.lock().lines() {
        let Ok(zeile) = zeile else { break };
        if zeile.trim().is_empty() {
            continue;
        }
        let Ok(anfrage) = serde_json::from_str::<Value>(&zeile) else {
            let _ = writeln!(aus, "{}", json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": "Parse error"}}));
            let _ = aus.flush();
            continue;
        };
        let Some(id) = anfrage.get("id").cloned() else { continue }; // Benachrichtigung
        let methode = anfrage.get("method").and_then(|m| m.as_str()).unwrap_or("");
        let params = anfrage.get("params").cloned().unwrap_or(json!({}));
        let ergebnis: Result<Value, (i64, String)> = match methode {
            "initialize" => Ok(json!({
                "protocolVersion": params.get("protocolVersion").and_then(|x| x.as_str()).unwrap_or(VERSION),
                "capabilities": {"tools": {"listChanged": false}},
                "serverInfo": {"name": "llama-control", "version": env!("CARGO_PKG_VERSION")},
                "instructions": "Steuert die lokalen llama.cpp-Modelle über Llama Control. Vor dem Start mit `speicherplan` prüfen, ob es passt (ampel). Laufende Modelle belegen die GPU; `wechseln` stoppt das alte Modell. Nie ohne Auftrag ein Modell stoppen, das jemand benutzt."
            })),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({"tools": werkzeuge()})),
            "tools/call" => {
                let name = params.get("name").and_then(|n| n.as_str()).unwrap_or("");
                let arg = params.get("arguments").cloned().unwrap_or(json!({}));
                Ok(match aufrufen(&v, name, &arg) {
                    Ok(wert) => json!({"content": [{"type": "text",
                        "text": serde_json::to_string_pretty(&wert).unwrap_or_default()}]}),
                    Err(e) => json!({"content": [{"type": "text", "text": e}], "isError": true}),
                })
            }
            "resources/list" => Ok(json!({"resources": []})),
            "prompts/list" => Ok(json!({"prompts": []})),
            _ => Err((-32601, format!("Methode unbekannt: {methode}"))),
        };
        let antwort = match ergebnis {
            Ok(r) => json!({"jsonrpc": "2.0", "id": id, "result": r}),
            Err((c, m)) => json!({"jsonrpc": "2.0", "id": id, "error": {"code": c, "message": m}}),
        };
        let _ = writeln!(aus, "{antwort}");
        let _ = aus.flush();
    }
}
