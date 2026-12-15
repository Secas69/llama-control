//! Oberflaeche (egui): Rahmen mit Kopf, Modellliste und Fuss. Der Inhalt liegt in
//! `modell` (ein Modell), `dienste` (LiteLLM, ComfyUI) und `dialoge`.

mod dialoge;
mod dienste;
mod elemente;
mod modell;

use self::dialoge::UpdateZustand;
use self::dienste::{Dienst, Dienste};
use self::elemente::*;
use crate::api::UiWunsch;
use crate::kern::{self, Art, Befehl, Geteilt, Zustand};
use crate::konfig::{self, Einstellungen, Modell, ModellDatei, Profil};
use crate::plan::{self, Analyse, EngramFassung, Messung, Plan, Teil, Umgebung};
use crate::{comfy, litellm, system, updater, weiche};
use eframe::egui::{self, Color32, RichText, Vec2};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Instant;

type AnalyseErgebnis = Result<(Analyse, Vec<EngramFassung>), String>;

pub struct App {
    z: Geteilt,
    kern: Sender<Befehl>,
    ui_rx: Receiver<UiWunsch>,
    dunkel: Arc<AtomicBool>,
    einst: Einstellungen,
    daten: ModellDatei,
    gewaehlt: usize,
    profile: Vec<String>,
    profil: Profil,
    profil_gespeichert: Profil,
    analysen: HashMap<String, AnalyseErgebnis>,
    analyse_tx: Sender<(String, AnalyseErgebnis)>,
    analyse_rx: Receiver<(String, AnalyseErgebnis)>,
    in_arbeit: Vec<String>,
    messungen: BTreeMap<String, Messung>,
    messungen_zeit: Instant,
    beenden: bool,
    neu_name: Option<String>,
    loeschen_frage: bool,
    bibliothek: Option<Vec<(PathBuf, bool)>>,
    update_offen: bool,
    update: Arc<Mutex<UpdateZustand>>,
    build: Arc<Mutex<Option<u32>>>,
    meldung: Option<(String, Instant)>,
    protokoll_offen: bool,
    /// >0: unsichtbar gestartet, nach dem ersten Bild ausblenden
    verstecken_nach: u8,
    /// Fenster liegt noch ausserhalb des Bildschirms (versteckter Start)
    ausserhalb: bool,
    /// Some = Ansicht „Dienste“ statt Modell
    dienst: Option<Dienst>,
    dienste: Dienste,
}

impl App {
    pub fn neu(
        cc: &eframe::CreationContext<'_>,
        z: Geteilt,
        kern: Sender<Befehl>,
        ui_rx: Receiver<UiWunsch>,
        dunkel: Arc<AtomicBool>,
        versteckt: bool,
    ) -> App {
        let einst = konfig::einstellungen_laden();
        dunkel.store(einst.dunkel, Ordering::Relaxed);
        stil(&cc.egui_ctx, einst.dunkel);
        let daten = konfig::modelle_laden();
        let gewaehlt = einst.modell.as_ref().and_then(|id| daten.modelle.iter().position(|m| &m.id == id)).unwrap_or(0);
        let (analyse_tx, analyse_rx) = channel();
        let build = Arc::new(Mutex::new(None));
        {
            let b = build.clone();
            std::thread::spawn(move || *b.lock().unwrap() = updater::lokaler_build());
        }
        let mut app = App {
            z,
            kern,
            ui_rx,
            dunkel,
            einst,
            daten,
            gewaehlt,
            profile: Vec::new(),
            profil: Profil::default(),
            profil_gespeichert: Profil::default(),
            analysen: HashMap::new(),
            analyse_tx,
            analyse_rx,
            in_arbeit: Vec::new(),
            messungen: plan::messungen_laden(),
            messungen_zeit: Instant::now(),
            beenden: false,
            neu_name: None,
            loeschen_frage: false,
            bibliothek: None,
            update_offen: false,
            update: Arc::new(Mutex::new(UpdateZustand::default())),
            build,
            meldung: None,
            protokoll_offen: false,
            verstecken_nach: if versteckt { 3 } else { 0 },
            ausserhalb: versteckt,
            dienst: None,
            dienste: Dienste::default(),
        };
        app.modell_waehlen(gewaehlt);
        app
    }

    fn modell(&self) -> Option<&Modell> {
        self.daten.modelle.get(self.gewaehlt)
    }

    /// modelle.json, GGUF-Analysen, Messwerte und Profilliste frisch von der Platte lesen.
    /// Ungespeicherte Profiländerungen bleiben stehen.
    fn neu_einlesen(&mut self) {
        let id = self.modell().map(|m| m.id.clone());
        self.daten = konfig::modelle_laden();
        self.analysen.clear();
        self.messungen = plan::messungen_laden();
        self.messungen_zeit = Instant::now();
        let i = id.and_then(|id| self.daten.modelle.iter().position(|m| m.id == id)).unwrap_or(0);
        if self.profil != self.profil_gespeichert {
            self.gewaehlt = i;
            if let Some(m) = self.modell().cloned() {
                self.profile = konfig::profile_liste(&m);
                self.analyse_anfordern(&m);
            }
        } else {
            self.modell_waehlen(i);
        }
        weiche::faehigkeiten_vergessen();
        let z = self.z.clone();
        std::thread::spawn(move || litellm::aktualisieren(&z));
        self.melden("Modelle, Analysen und Messwerte neu eingelesen; LiteLLM-Liste wird erneuert");
    }

    fn modell_waehlen(&mut self, i: usize) {
        self.gewaehlt = i;
        let Some(m) = self.daten.modelle.get(i).cloned() else { return };
        self.einst = konfig::einstellungen_aendern(|e| e.modell = Some(m.id.clone()));
        self.profile = konfig::profile_liste(&m);
        let name =
            self.einst.profil_je_modell.get(&m.id).filter(|n| self.profile.contains(n)).cloned().unwrap_or_else(|| self.profile[0].clone());
        self.profil = konfig::profil_laden(&m, &name);
        self.profil_gespeichert = self.profil.clone();
        self.analyse_anfordern(&m);
    }

    /// Profil als „zuletzt benutzt“ merken (None = vergessen)
    fn profil_merken(&mut self, modell_id: &str, name: Option<String>) {
        self.einst = konfig::einstellungen_aendern(|e| {
            match name {
                Some(n) => e.profil_je_modell.insert(modell_id.to_string(), n),
                None => e.profil_je_modell.remove(modell_id),
            };
        });
    }

    fn analyse_anfordern(&mut self, m: &Modell) {
        if self.analysen.contains_key(&m.id) || self.in_arbeit.contains(&m.id) {
            return;
        }
        self.in_arbeit.push(m.id.clone());
        let tx = self.analyse_tx.clone();
        let m = m.clone();
        std::thread::spawn(move || {
            let r = kern::analyse_holen(&m);
            let _ = tx.send((m.id.clone(), r));
        });
    }

    fn melden(&mut self, text: impl Into<String>) {
        self.meldung = Some((text.into(), Instant::now()));
    }

    fn dunkel_umschalten(&mut self, ctx: &egui::Context) {
        self.einst = konfig::einstellungen_aendern(|e| e.dunkel = !e.dunkel);
        self.dunkel.store(self.einst.dunkel, Ordering::Relaxed);
        stil(ctx, self.einst.dunkel);
    }

    fn plan_fuer(&self, zustand: &Zustand) -> Option<(Plan, Analyse)> {
        let m = self.modell()?;
        let (a, e) = self.analysen.get(&m.id)?.as_ref().ok()?;
        // laeuft genau dieses Modell, gehoert sein Speicher zum freien Platz dazu
        let eigen = zustand.modell_id.as_deref() == Some(&m.id) && zustand.laeuft;
        let u = Umgebung {
            gpu_frei: zustand.gpu_frei + if eigen { zustand.modell_gpu } else { 0.0 },
            gpu_gesamt: zustand.gpu_gesamt,
            ram_frei: zustand.ram_frei + if eigen { zustand.modell_ram } else { 0.0 },
            ram_gesamt: zustand.ram_gesamt,
        };
        Some((plan::planen(m, a, &self.profil, e, self.messungen.get(&m.id), &u), a.clone()))
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.verstecken_nach > 0 {
            self.verstecken_nach -= 1;
            if self.verstecken_nach == 0 && !system::fenster_zeigen(false) {
                self.verstecken_nach = 1; // Fenster noch nicht da: naechstes Bild erneut
            }
            ctx.request_repaint();
        }
        while let Ok(w) = self.ui_rx.try_recv() {
            match w {
                UiWunsch::Fenster => {
                    if self.ausserhalb {
                        self.ausserhalb = false;
                        ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(120.0, 60.0)));
                    }
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    system::fenster_zeigen(true);
                }
                UiWunsch::Dunkel => self.dunkel_umschalten(ctx),
                UiWunsch::Beenden => {
                    self.beenden = true;
                    litellm::stoppen();
                    comfy::beenden();
                    let _ = self.kern.send(Befehl::Ende);
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
        if ctx.input(|i| i.viewport().close_requested()) && !self.beenden {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            system::fenster_zeigen(false);
        }
        while let Ok((id, r)) = self.analyse_rx.try_recv() {
            self.in_arbeit.retain(|x| x != &id);
            self.analysen.insert(id, r);
        }
        if self.messungen_zeit.elapsed().as_secs() >= 5 {
            self.messungen = plan::messungen_laden();
            self.messungen_zeit = Instant::now();
            // fehlgeschlagene Analysen neu versuchen (z. B. Download inzwischen fertig)
            self.analysen.retain(|_, r| r.is_ok());
            if let Some(m) = self.modell().cloned() {
                self.analyse_anfordern(&m);
            }
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        ctx.request_repaint_after(std::time::Duration::from_millis(1000));
        let zustand = self.z.lock().unwrap().clone();

        egui::Panel::top("kopf").show(ui, |ui| self.kopf(ui, &zustand));
        if self.dienst.is_none() {
            egui::Panel::top("knoepfe").show(ui, |ui| {
                ui.add_space(4.0);
                self.knoepfe(ui, &zustand);
                ui.add_space(4.0);
            });
        }
        egui::Panel::bottom("fuss").show(ui, |ui| {
            ui.add_space(6.0);
            self.fuss(ui, &zustand);
            ui.add_space(4.0);
        });
        if self.dienst.is_none() {
            egui::Panel::left("liste").resizable(true).default_size(270.0).show(ui, |ui| self.modellliste(ui, &zustand));
        }
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical().id_salt("mitte").auto_shrink([false, false]).show(ui, |ui| {
                ui.add_space(6.0);
                match self.dienst {
                    Some(d) => self.dienste.zeigen(ui, d, &self.z, &mut self.einst),
                    None => self.mitte(ui, &zustand),
                }
                ui.add_space(12.0);
            });
        });
        self.dialoge(&ctx);
    }
}

impl App {
    /// Name, Hauptreiter, Leistung und Statuszeile
    fn kopf(&mut self, ui: &mut egui::Ui, zustand: &Zustand) {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(22.0), egui::Sense::hover());
            ui.painter().circle_filled(r.center(), 8.0, AKZENT);
            ui.label(RichText::new(konfig::NAME).size(20.0).strong());
            ui.add_space(18.0);
            // Hauptreiter: Modelle und die Dienste
            for (wert, name) in [(None, "Modelle"), (Some(Dienst::LiteLLM), "LiteLLM"), (Some(Dienst::ComfyUI), "ComfyUI")] {
                if reiter_knopf(ui, self.dienst == wert, name).clicked() {
                    self.dienst = wert;
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let symbol = if self.einst.dunkel { "Hell" } else { "Dunkel" };
                if ui.button(symbol).clicked() {
                    self.dunkel_umschalten(ui.ctx());
                }
                if zustand.bereit && (zustand.tok_ausgabe > 0.0 || zustand.tok_prompt > 0.0) {
                    ui.label(
                        RichText::new(format!("Ausgabe {:.1} tok/s · Prompt {:.0} tok/s", zustand.tok_ausgabe, zustand.tok_prompt)).weak(),
                    );
                }
            });
        });
        ui.add_space(6.0);
        self.statuszeile(ui, zustand);
        ui.add_space(4.0);
    }

    /// Modellserver und Dienste nebeneinander
    fn statuszeile(&self, ui: &mut egui::Ui, zustand: &Zustand) {
        ui.horizontal_wrapped(|ui| {
            let aus = Color32::GRAY;
            let modell = match (zustand.laeuft, zustand.bereit) {
                (true, true) => (GRUEN, zustand.kurztext()),
                (true, false) => (GELB, zustand.kurztext()),
                _ => (aus, format!("llama.cpp gestoppt (Port {} frei)", zustand.port)),
            };
            let litellm = if litellm::pid().is_some() {
                (GRUEN, format!("LiteLLM läuft (Port {})", self.einst.litellm_port))
            } else {
                (aus, "LiteLLM gestoppt".to_string())
            };
            let comfy = if self.dienste.comfy_an() { (GRUEN, "ComfyUI läuft") } else { (aus, "ComfyUI gestoppt") };
            for (n, (farbe, text)) in [modell, litellm, (comfy.0, comfy.1.to_string())].into_iter().enumerate() {
                if n > 0 {
                    ui.add_space(6.0);
                    ui.separator();
                    ui.add_space(6.0);
                }
                punkt(ui, farbe);
                let t = RichText::new(text);
                ui.label(if farbe == aus { t.weak() } else { t.color(farbe) });
            }
        });
    }

    fn modellliste(&mut self, ui: &mut egui::Ui, zustand: &Zustand) {
        ui.add_space(6.0);
        titel(ui, "Modelle");
        ui.add_space(4.0);
        egui::ScrollArea::vertical().id_salt("liste_scroll").show(ui, |ui| {
            let mut wahl = None;
            for (i, m) in self.daten.modelle.iter().enumerate() {
                let aktiv = zustand.modell_id.as_deref() == Some(&m.id) && zustand.laeuft;
                let mut text = RichText::new(m.anzeige());
                if aktiv {
                    text = text.color(if zustand.bereit { GRUEN } else { GELB }).strong();
                }
                let r = ui.add_sized([ui.available_width(), 24.0], egui::Button::selectable(i == self.gewaehlt, text));
                if r.clicked() {
                    wahl = Some(i);
                }
                if let Some(Ok((a, e))) = self.analysen.get(&m.id) {
                    marken(ui, |ui| {
                        marke(ui, &format!("{} GB", system::gb(a.gewichte_mib() + a.ple_mib)), None)
                            .on_hover_text("Größe der Modelldateien");
                        if a.ist_moe() {
                            marke(ui, "MoE", Some(teil_farbe(Teil::Experten)))
                                .on_hover_text("Mixture of Experts: Experten können in den RAM ausgelagert werden");
                        }
                        if !e.is_empty() {
                            marke(ui, "Engram", Some(teil_farbe(Teil::Engram)))
                                .on_hover_text("n-Gramm-Tabelle, braucht keinen Grafikspeicher");
                        }
                        if a.hat_mtp {
                            marke(ui, "MTP", Some(teil_farbe(Teil::Kv))).on_hover_text("schnelleres Decodieren");
                        }
                        if a.mmproj_mib > 0.0 {
                            marke(ui, "Bild", Some(teil_farbe(Teil::Bild))).on_hover_text("versteht Bilder");
                        }
                    });
                }
                ui.add_space(8.0);
            }
            if let Some(i) = wahl {
                self.modell_waehlen(i);
            }
            // Analysen der uebrigen Modelle im Hintergrund nachladen
            if self.in_arbeit.is_empty()
                && let Some(m) = self.daten.modelle.iter().find(|m| !self.analysen.contains_key(&m.id)).cloned()
            {
                self.analyse_anfordern(&m);
            }
            ui.add_space(8.0);
            if ui.button("Bibliothek durchsuchen …").clicked() {
                let funde = konfig::bibliothek_durchsuchen(&self.daten.modelle);
                self.bibliothek = Some(funde.into_iter().map(|p| (p, false)).collect());
            }
        });
    }

    fn knoepfe(&mut self, ui: &mut egui::Ui, zustand: &Zustand) {
        ui.horizontal(|ui| {
            let modell_id = self.modell().map(|m| m.id.clone());
            let start = ui.add_enabled(
                !zustand.laeuft && modell_id.is_some(),
                egui::Button::new(RichText::new("Start").strong()).fill(AKZENT.gamma_multiply(0.85)),
            );
            if start.clicked()
                && let Some(id) = modell_id.clone()
            {
                let _ = self.kern.send(Befehl::Start { modell: id, profil: Some(self.profil.clone()), antwort: None });
            }
            if ui.add_enabled(zustand.laeuft, egui::Button::new("Stopp")).clicked() {
                let _ = self.kern.send(Befehl::Stopp { antwort: None });
            }
            let anderes = zustand.laeuft && zustand.modell_id != modell_id;
            let text = if anderes { "Zu diesem Modell wechseln" } else { "Neustart mit diesen Werten" };
            if ui.add_enabled(zustand.laeuft, egui::Button::new(text)).clicked()
                && let Some(id) = modell_id
            {
                let _ = self.kern.send(Befehl::Wechsel { modell: id, profil: Some(self.profil.clone()), antwort: None });
            }
            if zustand.laeuft && !zustand.bereit {
                ui.add(
                    egui::ProgressBar::new(zustand.fortschritt as f32 / 100.0)
                        .desired_width(220.0)
                        .text(format!("lädt … {} % · {} s", zustand.fortschritt, zustand.sekunden)),
                );
            }
            ui.separator();
            let mut auto = weiche::auto_laden();
            let hilfe = "An: Verlangt OpenCode oder ein anderes Programm ein Modell, wird es geladen oder gewechselt; laufende Antworten \
                         werden vorher fertig. Auch Bilder sind dann möglich.\n\
                         Aus (z. B. beim Spielen): Anfragen laden nichts, nur das schon geladene Modell antwortet.";
            if ui.checkbox(&mut auto, "Modelle bei Anfragen automatisch laden").on_hover_text(hilfe).changed() {
                weiche::auto_laden_setzen(auto, &self.z);
            }
        });
    }

    fn fuss(&mut self, ui: &mut egui::Ui, zustand: &Zustand) {
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("llama.cpp aktualisieren …").clicked() {
                    self.update_offen = true;
                }
                let build = *self.build.lock().unwrap();
                ui.label(
                    RichText::new(match build {
                        Some(b) => format!("llama.cpp b{b}"),
                        None => "llama.cpp ?".into(),
                    })
                    .weak(),
                );
                match &zustand.api_meldung {
                    Some(m) => ui.label(RichText::new(m).color(GELB).small()),
                    None => ui.label(RichText::new(format!("API :{}", zustand.api_port)).weak().small()),
                };
                ui.label(RichText::new(format!("Weiche :{}", self.einst.weiche_port)).weak().small());
            });
        });
        ui.add_space(4.0);
        ui.columns(2, |c| {
            live_balken(&mut c[0], "RAM", zustand.modell_ram, zustand.ram_gesamt - zustand.ram_frei, zustand.ram_gesamt);
            live_balken(&mut c[1], "GPU", zustand.modell_gpu, zustand.gpu_belegt, zustand.gpu_gesamt);
        });
        if let Some((text, seit)) = &self.meldung
            && seit.elapsed().as_secs() < 6
        {
            ui.label(RichText::new(text).color(AKZENT));
        }
        for m in konfig::unlesbare() {
            ui.label(RichText::new(m).color(ROT));
        }
        egui::CollapsingHeader::new(format!("Protokoll ({})", zustand.protokoll.len()))
            .id_salt("protokoll")
            .default_open(self.protokoll_offen)
            .show(ui, |ui| {
                self.protokoll_offen = true;
                egui::ScrollArea::vertical().id_salt("log").max_height(160.0).stick_to_bottom(true).show(ui, |ui| {
                    for (t, art) in &zustand.protokoll {
                        let farbe = match art {
                            Art::Ok => GRUEN,
                            Art::Warn => GELB,
                            Art::Fehler => ROT,
                            Art::Info => ui.visuals().text_color(),
                        };
                        ui.label(RichText::new(t).monospace().color(farbe));
                    }
                });
                ui.horizontal(|ui| {
                    if ui.small_button("Startprotokoll öffnen").clicked() {
                        system::im_editor(&kern::log_pfad());
                    }
                    if !zustand.befehl.is_empty() && ui.small_button("Letzten Befehl kopieren").clicked() {
                        ui.ctx().copy_text(zustand.befehl.clone());
                    }
                });
            });
    }
}

/// Fuer main: Fenstersymbol
pub fn fenster_symbol() -> egui::IconData {
    egui::IconData { rgba: crate::tray::sonne(crate::tray::AKZENT, 64), width: 64, height: 64 }
}
