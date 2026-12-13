//! Kern: eigener Thread, der den llama-server startet, stoppt, beobachtet und
//! den gemeinsamen Zustand fuer Oberflaeche, Infobereich und API pflegt.
//! Laeuft unabhaengig davon, ob das Fenster sichtbar ist.

use crate::konfig::{self, Modell, Profil};
use crate::plan::{self, Analyse, EngramFassung, Messung, Umgebung};
use crate::system;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Art {
    Info,
    Ok,
    Warn,
    Fehler,
}

#[derive(Debug, Clone, Default)]
pub struct Zustand {
    pub laeuft: bool,
    pub bereit: bool,
    pub pid: Option<u32>,
    pub port: u16,
    pub modell_id: Option<String>,
    pub modell_name: Option<String>,
    pub fortschritt: u8,
    pub sekunden: u64,
    pub ram_gesamt: f64,
    pub ram_frei: f64,
    pub modell_ram: f64,
    pub gpu_gesamt: f64,
    pub gpu_belegt: f64,
    pub gpu_frei: f64,
    pub gpu_name: String,
    pub modell_gpu: f64,
    pub tok_prompt: f64,
    pub tok_ausgabe: f64,
    pub protokoll: VecDeque<(String, Art)>,
    pub befehl: String,
    pub api_meldung: Option<String>,
    pub api_port: u16,
    /// zaehlt hoch bei jeder Aenderung, damit Infobereich/Oberflaeche nur bei Bedarf neu zeichnen
    pub stand: u64,
}

impl Zustand {
    pub fn log(&mut self, text: impl Into<String>, art: Art) {
        let zeit = jetzt_text();
        self.protokoll.push_back((format!("{zeit}  {}", text.into()), art));
        while self.protokoll.len() > 400 {
            self.protokoll.pop_front();
        }
        self.stand += 1;
    }

    pub fn kurztext(&self) -> String {
        let name = self.modell_name.clone().unwrap_or_else(|| "Modell".into());
        if self.laeuft && self.bereit {
            format!("{name} läuft (Port {})", self.port)
        } else if self.laeuft {
            format!("{name} lädt … {} %", self.fortschritt)
        } else {
            format!("Gestoppt – Port {} frei", self.port)
        }
    }
}

pub fn jetzt_text() -> String {
    // Ortszeit ohne Zusatzbibliothek: GetLocalTime
    unsafe {
        let mut t: windows_sys::Win32::Foundation::SYSTEMTIME = std::mem::zeroed();
        windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t);
        format!("{:02}:{:02}:{:02}", t.wHour, t.wMinute, t.wSecond)
    }
}

fn datum_text() -> String {
    unsafe {
        let mut t: windows_sys::Win32::Foundation::SYSTEMTIME = std::mem::zeroed();
        windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t);
        format!("{:02}.{:02}.{} {:02}:{:02}", t.wDay, t.wMonth, t.wYear, t.wHour, t.wMinute)
    }
}

pub type Antwort = Sender<(bool, String)>;

pub enum Befehl {
    /// Profil = None: zuletzt benutztes Profil des Modells
    Start { modell: String, profil: Option<Profil>, antwort: Option<Antwort> },
    Stopp { antwort: Option<Antwort> },
    Neustart { antwort: Option<Antwort> },
    Wechsel { modell: String, profil: Option<Profil>, antwort: Option<Antwort> },
    Ende,
}

pub type Geteilt = Arc<Mutex<Zustand>>;

pub struct Kern {
    z: Geteilt,
    rx: Receiver<Befehl>,
    kind: Option<Child>,
    gestartet: Option<Instant>,
    aktiv: Option<(String, Profil)>,
    zuletzt: Option<(String, Profil)>,
    gemessen: bool,
    gpu_basis: f64,
    analysen: HashMap<String, (Analyse, Vec<EngramFassung>)>,
    agent: ureq::Agent,
    weckruf: Box<dyn Fn() + Send>,
}

pub fn log_pfad() -> PathBuf {
    konfig::daten_ordner().join("logs").join("start.log")
}

pub fn starten(weckruf: Box<dyn Fn() + Send>) -> (Geteilt, Sender<Befehl>) {
    let (tx, rx) = channel();
    let z: Geteilt = Arc::new(Mutex::new(Zustand { port: 8080, ..Zustand::default() }));
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_millis(1200)))
        .http_status_as_error(false)
        .build()
        .into();
    let mut kern = Kern {
        z: z.clone(),
        rx,
        kind: None,
        gestartet: None,
        aktiv: None,
        zuletzt: None,
        gemessen: true,
        gpu_basis: 0.0,
        analysen: HashMap::new(),
        agent,
        weckruf,
    };
    std::thread::Builder::new()
        .name("kern".into())
        .spawn(move || kern.lauf())
        .expect("Kern-Thread");
    (z, tx)
}

/// Analyse und Engram-Fassungen eines Modells (fuer Oberflaeche und Kern)
pub fn analyse_holen(modell: &Modell) -> Result<(Analyse, Vec<EngramFassung>), String> {
    let a = plan::analysieren(modell)?;
    let e = plan::engram_fassungen(modell, &a);
    Ok((a, e))
}

fn gleicher_pfad(a: &str, b: &str) -> bool {
    let n = |s: &str| s.replace('/', "\\").to_lowercase();
    n(a) == n(b)
}

impl Kern {
    fn lauf(&mut self) {
        let mut naechste = Instant::now();
        loop {
            let warte = naechste.saturating_duration_since(Instant::now());
            match self.rx.recv_timeout(warte) {
                Ok(Befehl::Ende) => {
                    return;
                }
                Ok(b) => {
                    self.ausfuehren(b);
                    self.pruefen();
                    naechste = Instant::now() + Duration::from_millis(1500);
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    self.pruefen();
                    let laedt = {
                        let z = self.z.lock().unwrap();
                        z.laeuft && !z.bereit
                    };
                    naechste = Instant::now() + Duration::from_millis(if laedt { 700 } else { 2000 });
                }
                Err(_) => return,
            }
            (self.weckruf)();
        }
    }

    fn log(&self, text: impl Into<String>, art: Art) {
        self.z.lock().unwrap().log(text, art);
    }

    fn port(&self) -> u16 {
        self.aktiv
            .as_ref()
            .map(|(_, p)| p.port)
            .or_else(|| self.zuletzt.as_ref().map(|(_, p)| p.port))
            .unwrap_or(8080)
    }

    fn kind_laeuft(&mut self) -> bool {
        match &mut self.kind {
            Some(k) => matches!(k.try_wait(), Ok(None)),
            None => false,
        }
    }

    fn ausfuehren(&mut self, b: Befehl) {
        let (ok, meldung, antwort) = match b {
            Befehl::Start { modell, profil, antwort } => {
                let (ok, m) = self.start(&modell, profil);
                (ok, m, antwort)
            }
            Befehl::Stopp { antwort } => {
                let (ok, m) = self.stopp();
                (ok, m, antwort)
            }
            Befehl::Neustart { antwort } => {
                let ziel = self.aktiv.clone().or_else(|| self.zuletzt.clone());
                let (ok, m) = match ziel {
                    Some((id, p)) => {
                        let _ = self.stopp();
                        if self.warte_port_frei(p.port) {
                            self.start(&id, Some(p))
                        } else {
                            (false, "Port wurde nicht rechtzeitig frei.".into())
                        }
                    }
                    None => (false, "Kein Modell zum Neustarten bekannt.".into()),
                };
                (ok, m, antwort)
            }
            Befehl::Wechsel { modell, profil, antwort } => {
                let port = self.port();
                let laeuft = system::port_pid(port).is_some() || self.kind_laeuft();
                let (ok, m) = if laeuft {
                    let (ok, m) = self.stopp();
                    if !ok {
                        (false, m)
                    } else if !self.warte_port_frei(port) {
                        (false, "Port wurde nicht rechtzeitig frei.".into())
                    } else {
                        self.start(&modell, profil)
                    }
                } else {
                    self.start(&modell, profil)
                };
                (ok, m, antwort)
            }
            Befehl::Ende => return,
        };
        if let Some(a) = antwort {
            let _ = a.send((ok, meldung));
        }
    }

    fn warte_port_frei(&self, port: u16) -> bool {
        for _ in 0..24 {
            if system::port_pid(port).is_none() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        false
    }

    fn start(&mut self, modell_id: &str, profil: Option<Profil>) -> (bool, String) {
        let daten = konfig::modelle_laden();
        let Some(modell) = daten.modelle.iter().find(|m| m.id == modell_id).cloned() else {
            let m = format!("Unbekanntes Modell: {modell_id}");
            self.log(&m, Art::Fehler);
            return (false, m);
        };
        let profil = profil.unwrap_or_else(|| {
            let e = konfig::einstellungen_laden();
            let name = e.profil_je_modell.get(modell_id).cloned().unwrap_or_else(|| "Standard".into());
            konfig::profil_laden(&modell, &name)
        });
        if let Some(pid) = system::port_pid(profil.port) {
            let name = system::prozess_name(pid).unwrap_or_else(|| "?".into());
            let m = format!("Port {} ist schon besetzt (PID {pid}, {name}).", profil.port);
            self.log(&m, Art::Fehler);
            return (false, m);
        }
        let Some(server) = system::llama_server_finden() else {
            let m = format!("llama-server.exe nicht gefunden unter {}.", konfig::LLAMA_ORDNER);
            self.log(&m, Art::Fehler);
            return (false, m);
        };
        let (analyse, engramme) = match self.analysen.get(modell_id) {
            Some(x) => x.clone(),
            None => match analyse_holen(&modell) {
                Ok(x) => {
                    self.analysen.insert(modell_id.to_string(), x.clone());
                    x
                }
                Err(e) => {
                    let m = format!("Modell nicht lesbar: {e}");
                    self.log(&m, Art::Fehler);
                    return (false, m);
                }
            },
        };
        let gpu = system::gpu();
        let (ram_gesamt, ram_frei) = system::ram_mib();
        let umgebung = Umgebung {
            gpu_frei: gpu.as_ref().map(|g| g.frei).unwrap_or(0.0),
            gpu_gesamt: gpu.as_ref().map(|g| g.gesamt).unwrap_or(0.0),
            ram_frei,
            ram_gesamt,
        };
        let messungen = plan::messungen_laden();
        let p = plan::planen(&modell, &analyse, &profil, &engramme, messungen.get(modell_id), &umgebung);
        let args = plan::argumente(&modell, &analyse, &profil, &p);
        let text = plan::befehl_text(&server, &args);
        self.log(format!("Starte {} ({}, Profil {})", modell.anzeige(), p.modus, profil.name), Art::Ok);
        self.log(&text, Art::Info);
        let pfad = log_pfad();
        let _ = std::fs::create_dir_all(pfad.parent().unwrap_or(Path::new(".")));
        let datei = match std::fs::File::create(&pfad) {
            Ok(d) => d,
            Err(e) => {
                let m = format!("Startprotokoll nicht schreibbar: {e}");
                self.log(&m, Art::Fehler);
                return (false, m);
            }
        };
        let fehler_datei = datei.try_clone().ok();
        let mut c = system::befehl(&server.to_string_lossy());
        c.args(&args).current_dir(konfig::LLAMA_ORDNER).stdin(Stdio::null()).stdout(Stdio::from(datei));
        if let Some(f) = fehler_datei {
            c.stderr(Stdio::from(f));
        }
        match c.spawn() {
            Ok(kind) => {
                self.log(format!("Prozess-PID {}", kind.id()), Art::Info);
                self.kind = Some(kind);
                self.gestartet = Some(Instant::now());
                self.aktiv = Some((modell.id.clone(), profil.clone()));
                self.zuletzt = self.aktiv.clone();
                self.gemessen = false;
                let mut e = konfig::einstellungen_laden();
                e.profil_je_modell.insert(modell.id.clone(), profil.name.clone());
                e.modell = Some(modell.id.clone());
                konfig::einstellungen_speichern(&e);
                let mut z = self.z.lock().unwrap();
                z.befehl = text;
                z.port = profil.port;
                (true, format!("{} startet auf Port {}.", modell.anzeige(), profil.port))
            }
            Err(e) => {
                let m = format!("Start fehlgeschlagen: {e}");
                self.log(&m, Art::Fehler);
                (false, m)
            }
        }
    }

    fn stopp(&mut self) -> (bool, String) {
        let port = self.port();
        let pid = system::port_pid(port);
        let kind_aktiv = self.kind_laeuft();
        if pid.is_none() && !kind_aktiv {
            self.aktiv = None;
            return (true, "Es läuft kein Server.".into());
        }
        if let Some(pid) = pid {
            let name = system::prozess_name(pid).unwrap_or_default();
            if !name.to_lowercase().contains("llama") {
                let m = format!("Auf Port {port} sitzt {name} (PID {pid}) – nicht beendet.");
                self.log(&m, Art::Fehler);
                return (false, m);
            }
            self.log(format!("Beende {name} (PID {pid}) auf Port {port}"), Art::Warn);
            system::beenden(pid, false);
        }
        if kind_aktiv {
            if let Some(k) = &mut self.kind {
                system::beenden(k.id(), true);
                let _ = k.kill();
                let _ = k.wait();
            }
        }
        self.kind = None;
        self.aktiv = None;
        self.gestartet = None;
        (true, "Server beendet.".into())
    }

    fn get_text(&self, port: u16, pfad: &str) -> Option<(u16, String)> {
        let mut r = self.agent.get(&format!("http://127.0.0.1:{port}{pfad}")).call().ok()?;
        let code = r.status().as_u16();
        let text = r.body_mut().read_to_string().ok()?;
        Some((code, text))
    }

    fn pruefen(&mut self) {
        // Ende des eigenen Prozesses bemerken
        if let Some(k) = &mut self.kind {
            if let Ok(Some(status)) = k.try_wait() {
                let code = status.code().unwrap_or(-1);
                self.kind = None;
                if self.aktiv.is_some() {
                    let art = if code == 0 { Art::Info } else { Art::Fehler };
                    self.log(format!("llama-server beendet (Code {code})."), art);
                    if code != 0 {
                        if let Ok(t) = std::fs::read_to_string(log_pfad()) {
                            for z in t.lines().rev().take(6).collect::<Vec<_>>().into_iter().rev() {
                                self.log(format!("  {z}"), Art::Fehler);
                            }
                        }
                    }
                    self.aktiv = None;
                }
            }
        }
        let port = self.port();
        let pid = system::port_pid(port);
        let kind_aktiv = self.kind_laeuft();
        let mut modell_pfad = None;
        let mut bereit = false;
        if pid.is_some() {
            if let Some((_, t)) = self.get_text(port, "/props") {
                modell_pfad = serde_json::from_str::<serde_json::Value>(&t)
                    .ok()
                    .and_then(|v| v.get("model_path").and_then(|x| x.as_str()).map(str::to_string));
            }
            if let Some((code, t)) = self.get_text(port, "/health") {
                bereit = code == 200 && t.contains("ok");
            }
        }
        let laeuft = pid.is_some() || kind_aktiv;
        let daten = konfig::modelle_laden();
        let modell = modell_pfad
            .as_deref()
            .and_then(|p| daten.modelle.iter().find(|m| gleicher_pfad(&m.datei, p)).cloned())
            .or_else(|| {
                if laeuft {
                    self.aktiv.as_ref().and_then(|(id, _)| daten.modelle.iter().find(|m| &m.id == id).cloned())
                } else {
                    None
                }
            });
        let anzeige = modell.as_ref().map(|m| m.anzeige().to_string()).or_else(|| {
            modell_pfad.as_ref().map(|p| {
                Path::new(p).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
            })
        });

        let fortschritt = if laeuft && !bereit { self.lade_fortschritt() } else { 0 };
        let sekunden = self.gestartet.map(|g| g.elapsed().as_secs()).unwrap_or(0);

        // Speicher
        let (ram_gesamt, ram_frei) = system::ram_mib();
        let modell_ram = pid.map(system::prozess_ram_mib).unwrap_or(0.0);
        let gpu = system::gpu();
        let (gg, gb, gf, gn) = gpu
            .map(|g| (g.gesamt, g.belegt, g.frei, g.name))
            .unwrap_or((0.0, 0.0, 0.0, String::new()));
        let modell_gpu = if laeuft {
            (gb - self.gpu_basis).max(0.0)
        } else {
            self.gpu_basis = gb;
            0.0
        };

        // Leistung (llama-server mit --metrics)
        let (mut tp, mut ta) = (0.0, 0.0);
        if bereit {
            if let Some((200, t)) = self.get_text(port, "/metrics") {
                let wert = |name: &str| -> f64 {
                    t.lines()
                        .find_map(|z| z.strip_prefix(name).and_then(|w| w.trim().parse().ok()))
                        .unwrap_or(0.0)
                };
                let (pn, ps) = (wert("llamacpp:prompt_tokens_total "), wert("llamacpp:prompt_seconds_total "));
                let (an, as_) = (wert("llamacpp:tokens_predicted_total "), wert("llamacpp:tokens_predicted_seconds_total "));
                tp = if ps > 0.0 { pn / ps } else { wert("llamacpp:prompt_tokens_seconds ") };
                ta = if as_ > 0.0 { an / as_ } else { wert("llamacpp:predicted_tokens_seconds ") };
            }
        }

        // nach dem ersten "bereit" die Puffer aus dem Protokoll merken
        if bereit && !self.gemessen {
            self.gemessen = true;
            if let Some((id, profil)) = &self.aktiv {
                if let Ok(t) = std::fs::read_to_string(log_pfad()) {
                    if let Some((m, kv, rechen)) = plan::protokoll_auswerten(&t) {
                        plan::messung_speichern(
                            id,
                            Messung {
                                kontext: profil.kontext,
                                kv: profil.kv.clone(),
                                ubatch: profil.parameter.ubatch,
                                kv_mib: kv,
                                rechen_mib: rechen,
                                gpu_modell_mib: m,
                                gpu_gesamt_mib: modell_gpu,
                                datum: datum_text(),
                            },
                        );
                        self.log(
                            format!(
                                "Gemessen: Gewichte {} GB, KV {} GB, Puffer {} GB, GPU gesamt ≈ {} GB",
                                system::gb(m),
                                system::gb(kv),
                                system::gb(rechen),
                                system::gb(modell_gpu)
                            ),
                            Art::Info,
                        );
                    }
                }
                let s = self.gestartet.map(|g| g.elapsed().as_secs()).unwrap_or(0);
                self.log(format!("Bereit nach {s} s."), Art::Ok);
            }
        }

        let mut z = self.z.lock().unwrap();
        let vorher = (z.laeuft, z.bereit, z.modell_id.clone(), z.fortschritt);
        z.laeuft = laeuft;
        z.bereit = bereit;
        z.pid = pid.or_else(|| self.kind.as_ref().map(|k| k.id()));
        z.port = port;
        z.modell_id = modell.as_ref().map(|m| m.id.clone());
        z.modell_name = anzeige;
        z.fortschritt = fortschritt;
        z.sekunden = sekunden;
        z.ram_gesamt = ram_gesamt;
        z.ram_frei = ram_frei;
        z.modell_ram = modell_ram;
        z.gpu_gesamt = gg;
        z.gpu_belegt = gb;
        z.gpu_frei = gf;
        z.gpu_name = gn;
        z.modell_gpu = modell_gpu;
        z.tok_prompt = tp;
        z.tok_ausgabe = ta;
        if vorher != (z.laeuft, z.bereit, z.modell_id.clone(), z.fortschritt) {
            z.stand += 1;
        }
        if !laeuft {
            self.gestartet = None;
        }
    }

    fn lade_fortschritt(&self) -> u8 {
        let text = std::fs::read_to_string(log_pfad()).unwrap_or_default();
        let mut stufe = 3u8;
        for (marke, wert) in [
            ("loading model", 8u8),
            ("lazy read enabled", 15),
            ("load_tensors", 30),
            ("llama_kv_cache", 70),
            ("compute buffer", 75),
            ("draft context", 80),
            ("mtmd_context", 85),
            ("model loaded", 92),
            ("listening", 95),
        ] {
            if text.contains(marke) && wert > stufe {
                stufe = wert;
            }
        }
        if let Some(g) = self.gestartet {
            if stufe < 85 {
                stufe = stufe.max((5 + g.elapsed().as_secs()).min(85) as u8);
            }
        }
        stufe.min(95)
    }
}
