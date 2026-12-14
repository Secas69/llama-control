//! Oberflaeche (egui): Modellliste, Profile, Speicherplan, Engram-Wahl,
//! Lade- und Sampling-Werte, Live-Anzeige, Protokoll und Updater.

use crate::api::UiWunsch;
use crate::kern::{self, Art, Befehl, Geteilt, Zustand};
use crate::konfig::{self, Einstellungen, Modell, ModellDatei, Profil};
use crate::plan::{self, Ampel, Analyse, EngramFassung, Messung, Plan, Teil, Umgebung};
use crate::{system, updater};
use eframe::egui::{self, Color32, RichText, Vec2};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Instant;

const AKZENT: Color32 = Color32::from_rgb(0xD9, 0x77, 0x57);
const GRUEN: Color32 = Color32::from_rgb(0x5f, 0xb8, 0x65);
const GELB: Color32 = Color32::from_rgb(0xe6, 0xa1, 0x3a);
const ROT: Color32 = Color32::from_rgb(0xe0, 0x5a, 0x4f);

type AnalyseErgebnis = Result<(Analyse, Vec<EngramFassung>), String>;

#[derive(Default)]
struct UpdateZustand {
    pruefe: bool,
    neu: Option<updater::Release>,
    eintraege: Vec<updater::Eintrag>,
    fortschritt: Option<(u64, u64)>,
    zip: Option<PathBuf>,
    meldung: String,
    fertig: bool,
}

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
        let gewaehlt = einst
            .modell
            .as_ref()
            .and_then(|id| daten.modelle.iter().position(|m| &m.id == id))
            .unwrap_or(0);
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
        let i = id
            .and_then(|id| self.daten.modelle.iter().position(|m| m.id == id))
            .unwrap_or(0);
        if self.profil != self.profil_gespeichert {
            self.gewaehlt = i;
            if let Some(m) = self.modell().cloned() {
                self.profile = konfig::profile_liste(&m);
                self.analyse_anfordern(&m);
            }
        } else {
            self.modell_waehlen(i);
        }
        self.melden("Modelle, Analysen und Messwerte neu eingelesen");
    }

    fn modell_waehlen(&mut self, i: usize) {
        self.gewaehlt = i;
        let Some(m) = self.daten.modelle.get(i).cloned() else { return };
        self.profile = konfig::profile_liste(&m);
        let name = self
            .einst
            .profil_je_modell
            .get(&m.id)
            .filter(|n| self.profile.contains(n))
            .cloned()
            .unwrap_or_else(|| self.profile[0].clone());
        self.profil = konfig::profil_laden(&m, &name);
        self.profil_gespeichert = self.profil.clone();
        self.einst.modell = Some(m.id.clone());
        konfig::einstellungen_speichern(&self.einst);
        self.analyse_anfordern(&m);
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
        self.einst.dunkel = !self.einst.dunkel;
        self.dunkel.store(self.einst.dunkel, Ordering::Relaxed);
        konfig::einstellungen_speichern(&self.einst);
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

pub fn stil(ctx: &egui::Context, dunkel: bool) {
    let mut v = if dunkel { egui::Visuals::dark() } else { egui::Visuals::light() };
    v.selection.bg_fill = AKZENT.gamma_multiply(if dunkel { 0.55 } else { 0.4 });
    v.hyperlink_color = AKZENT;
    if dunkel {
        v.panel_fill = Color32::from_rgb(0x1e, 0x1e, 0x1f);
        v.window_fill = Color32::from_rgb(0x26, 0x26, 0x28);
        v.extreme_bg_color = Color32::from_rgb(0x16, 0x16, 0x17);
        v.faint_bg_color = Color32::from_rgb(0x24, 0x24, 0x26);
    }
    ctx.set_visuals(v);
    ctx.global_style_mut(|s| {
        s.spacing.item_spacing = Vec2::new(8.0, 6.0);
        s.spacing.button_padding = Vec2::new(10.0, 4.0);
    });
}

fn teil_farbe(t: Teil) -> Color32 {
    match t {
        Teil::Dicht => AKZENT,
        Teil::Experten => Color32::from_rgb(0xc2, 0x5b, 0x3c),
        Teil::Cache => Color32::from_rgb(0xe8, 0x9a, 0x7c),
        Teil::Kv => Color32::from_rgb(0x5b, 0x8d, 0xd6),
        Teil::Rechen => Color32::from_rgb(0x8f, 0x76, 0xc9),
        Teil::Bild => Color32::from_rgb(0x4f, 0xa8, 0x9a),
        Teil::Reserve => Color32::from_rgb(0x7d, 0x7d, 0x82),
        Teil::Engram => Color32::from_rgb(0xc9, 0xa2, 0x3f),
    }
}

/// Gestapelter Balken; gesamt = Kapazitaet, frei-Marke zeigt die Grenze
fn stapel(ui: &mut egui::Ui, teile: &[(Teil, f64)], gesamt: f64, grenze: f64) {
    let breite = ui.available_width().max(100.0);
    let (rect, antwort) = ui.allocate_exact_size(Vec2::new(breite, 18.0), egui::Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 4.0, ui.visuals().extreme_bg_color);
    let summe: f64 = teile.iter().map(|t| t.1).sum();
    let skala = gesamt.max(summe).max(1.0);
    let mut x = rect.left();
    for (t, mib) in teile {
        let w = (*mib / skala) as f32 * rect.width();
        if w >= 0.5 {
            let r = egui::Rect::from_min_size(egui::pos2(x, rect.top()), Vec2::new(w, rect.height()));
            p.rect_filled(r, 0.0, teil_farbe(*t));
            x += w;
        }
    }
    if grenze > 0.0 && grenze < skala {
        let gx = rect.left() + (grenze / skala) as f32 * rect.width();
        p.line_segment(
            [egui::pos2(gx, rect.top() - 3.0), egui::pos2(gx, rect.bottom() + 3.0)],
            egui::Stroke::new(2.0, ui.visuals().strong_text_color()),
        );
    }
    let text: Vec<String> = teile.iter().map(|(t, m)| format!("{}: {} GB", t.name(), system::gb(*m))).collect();
    antwort.on_hover_text(text.join("\n"));
}

fn legende(ui: &mut egui::Ui, teile: &[(Teil, f64)]) {
    ui.horizontal_wrapped(|ui| {
        for (t, m) in teile {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(10.0), egui::Sense::hover());
            ui.painter().rect_filled(r, 2.0, teil_farbe(*t));
            ui.label(RichText::new(format!("{} {}", t.name(), system::gb(*m))).small());
            ui.add_space(6.0);
        }
    });
}

fn live_balken(ui: &mut egui::Ui, titel: &str, modell: f64, belegt: f64, gesamt: f64) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(titel).strong());
        let breite = (ui.available_width() - 4.0).max(60.0);
        let (rect, _) = ui.allocate_exact_size(Vec2::new(breite, 10.0), egui::Sense::hover());
        let p = ui.painter();
        p.rect_filled(rect, 3.0, ui.visuals().extreme_bg_color);
        if gesamt > 0.0 {
            let wm = (modell / gesamt).clamp(0.0, 1.0) as f32 * rect.width();
            let wa = ((belegt - modell).max(0.0) / gesamt).clamp(0.0, 1.0) as f32 * rect.width();
            p.rect_filled(egui::Rect::from_min_size(rect.min, Vec2::new(wm, 10.0)), 3.0, AKZENT);
            p.rect_filled(
                egui::Rect::from_min_size(egui::pos2(rect.left() + wm, rect.top()), Vec2::new(wa, 10.0)),
                0.0,
                Color32::from_gray(120),
            );
        }
    });
    let pct = |x: f64| if gesamt > 0.0 { (100.0 * x / gesamt).round() } else { 0.0 };
    ui.label(
        RichText::new(format!(
            "{} von {} GB ({} %) · Modell {} GB · übriges System {} GB",
            system::gb(belegt),
            system::gb(gesamt),
            pct(belegt),
            system::gb(modell),
            system::gb((belegt - modell).max(0.0))
        ))
        .small()
        .weak(),
    );
}

fn zahl_feld<T: egui::emath::Numeric>(ui: &mut egui::Ui, wert: &mut T, von: T, bis: T, schritt: f64) {
    ui.add(egui::DragValue::new(wert).range(von..=bis).speed(schritt));
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.verstecken_nach > 0 {
            self.verstecken_nach -= 1;
            if self.verstecken_nach == 0 {
                if !system::fenster_zeigen(false) {
                    self.verstecken_nach = 1; // Fenster noch nicht da: naechstes Bild erneut
                }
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

        // ---------------------------------------------------------- Kopf
        egui::Panel::top("kopf").show(ui, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(22.0), egui::Sense::hover());
                ui.painter().circle_filled(r.center(), 8.0, AKZENT);
                ui.label(RichText::new(konfig::NAME).size(20.0).strong());
                ui.add_space(12.0);
                let (farbe, text) = if zustand.laeuft && zustand.bereit {
                    (GRUEN, zustand.kurztext())
                } else if zustand.laeuft {
                    (GELB, zustand.kurztext())
                } else {
                    (Color32::GRAY, zustand.kurztext())
                };
                let (r, _) = ui.allocate_exact_size(Vec2::splat(12.0), egui::Sense::hover());
                ui.painter().circle_filled(r.center(), 5.0, farbe);
                ui.label(RichText::new(text).color(farbe));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let symbol = if self.einst.dunkel { "Hell" } else { "Dunkel" };
                    if ui.button(symbol).clicked() {
                        self.dunkel_umschalten(&ctx);
                    }
                    if zustand.bereit && (zustand.tok_ausgabe > 0.0 || zustand.tok_prompt > 0.0) {
                        ui.label(
                            RichText::new(format!(
                                "Ausgabe {:.1} tok/s · Prompt {:.0} tok/s",
                                zustand.tok_ausgabe, zustand.tok_prompt
                            ))
                            .weak(),
                        );
                    }
                });
            });
            ui.add_space(4.0);
        });

        egui::Panel::top("knoepfe").show(ui, |ui| {
            ui.add_space(4.0);
            self.knoepfe(ui, &zustand);
            ui.add_space(4.0);
        });

        // ---------------------------------------------------------- Fuss
        egui::Panel::bottom("fuss").show(ui, |ui| {
            ui.add_space(6.0);
            self.fuss(ui, &zustand);
            ui.add_space(4.0);
        });

        // ---------------------------------------------------------- Modellliste
        egui::Panel::left("liste").resizable(true).default_size(250.0).show(ui, |ui| {
            ui.add_space(6.0);
            ui.label(RichText::new("Modelle").strong());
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
                        let mut merkmale = vec![format!("{} GB", system::gb(a.gewichte_mib() + a.ple_mib))];
                        if a.ist_moe() {
                            merkmale.push("MoE".into());
                        }
                        if !e.is_empty() {
                            merkmale.push("Engram".into());
                        }
                        if a.hat_mtp {
                            merkmale.push("MTP".into());
                        }
                        if a.mmproj_mib > 0.0 {
                            merkmale.push("Bild".into());
                        }
                        ui.label(RichText::new(merkmale.join(" · ")).small().weak());
                    }
                }
                if let Some(i) = wahl {
                    self.modell_waehlen(i);
                }
                // Analysen der uebrigen Modelle im Hintergrund nachladen
                let fehlend: Vec<Modell> = self
                    .daten
                    .modelle
                    .iter()
                    .filter(|m| !self.analysen.contains_key(&m.id))
                    .cloned()
                    .collect();
                if let Some(m) = fehlend.first() {
                    if self.in_arbeit.is_empty() {
                        self.analyse_anfordern(m);
                    }
                }
                ui.add_space(8.0);
                if ui.button("Bibliothek durchsuchen …").clicked() {
                    let funde = konfig::bibliothek_durchsuchen(&self.daten.modelle);
                    self.bibliothek = Some(funde.into_iter().map(|p| (p, false)).collect());
                }
            });
        });

        // ---------------------------------------------------------- Mitte
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical().id_salt("mitte").auto_shrink([false, false]).show(ui, |ui| {
                ui.add_space(6.0);
                self.mitte(ui, &zustand);
                ui.add_space(12.0);
            });
        });

        self.dialoge(&ctx);
    }
}

impl App {
    fn knoepfe(&mut self, ui: &mut egui::Ui, zustand: &Zustand) {
        ui.horizontal(|ui| {
            let modell_id = self.modell().map(|m| m.id.clone());
            let start = ui.add_enabled(
                !zustand.laeuft && modell_id.is_some(),
                egui::Button::new(RichText::new("Start").strong()).fill(AKZENT.gamma_multiply(0.85)),
            );
            if start.clicked() {
                if let Some(id) = modell_id.clone() {
                    let _ = self.kern.send(Befehl::Start { modell: id, profil: Some(self.profil.clone()), antwort: None });
                }
            }
            if ui.add_enabled(zustand.laeuft, egui::Button::new("Stopp")).clicked() {
                let _ = self.kern.send(Befehl::Stopp { antwort: None });
            }
            let anderes = zustand.laeuft && zustand.modell_id != modell_id;
            let text = if anderes { "Zu diesem Modell wechseln" } else { "Neustart mit diesen Werten" };
            if ui.add_enabled(zustand.laeuft, egui::Button::new(text)).clicked() {
                if let Some(id) = modell_id {
                    let kern = self.kern.clone();
                    let profil = self.profil.clone();
                    // Stopp, dann Start mit den Werten im Fenster
                    std::thread::spawn(move || {
                        let (tx, rx) = channel();
                        let _ = kern.send(Befehl::Stopp { antwort: Some(tx) });
                        let _ = rx.recv_timeout(std::time::Duration::from_secs(30));
                        for _ in 0..24 {
                            if system::port_pid(profil.port).is_none() {
                                break;
                            }
                            std::thread::sleep(std::time::Duration::from_millis(500));
                        }
                        let _ = kern.send(Befehl::Start { modell: id, profil: Some(profil), antwort: None });
                    });
                }
            }
            if zustand.laeuft && !zustand.bereit {
                ui.add(
                    egui::ProgressBar::new(zustand.fortschritt as f32 / 100.0)
                        .desired_width(220.0)
                        .text(format!("lädt … {} % · {} s", zustand.fortschritt, zustand.sekunden)),
                );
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
                ui.label(RichText::new(match build {
                    Some(b) => format!("llama.cpp b{b}"),
                    None => "llama.cpp ?".into(),
                }).weak());
                match &zustand.api_meldung {
                    Some(m) => ui.label(RichText::new(m).color(GELB).small()),
                    None => ui.label(RichText::new(format!("API :{}", zustand.api_port)).weak().small()),
                };
            });
        });
        ui.add_space(4.0);
        ui.columns(2, |c| {
            live_balken(&mut c[0], "RAM", zustand.modell_ram, zustand.ram_gesamt - zustand.ram_frei, zustand.ram_gesamt);
            live_balken(&mut c[1], "GPU", zustand.modell_gpu, zustand.gpu_belegt, zustand.gpu_gesamt);
        });
        if let Some((text, seit)) = &self.meldung {
            if seit.elapsed().as_secs() < 6 {
                ui.label(RichText::new(text).color(AKZENT));
            }
        }
        let titel = format!("Protokoll ({})", zustand.protokoll.len());
        egui::CollapsingHeader::new(titel).id_salt("protokoll").default_open(self.protokoll_offen).show(ui, |ui| {
            self.protokoll_offen = true;
            egui::ScrollArea::vertical().id_salt("log").max_height(160.0).stick_to_bottom(true).show(ui, |ui| {
                for (t, art) in &zustand.protokoll {
                    let farbe = match art {
                        Art::Ok => GRUEN,
                        Art::Warn => GELB,
                        Art::Fehler => ROT,
                        Art::Info => ui.visuals().text_color(),
                    };
                    ui.label(RichText::new(t).monospace().size(11.5).color(farbe));
                }
            });
            ui.horizontal(|ui| {
                if ui.small_button("Startprotokoll öffnen").clicked() {
                    let _ = system::befehl("notepad.exe").arg(kern::log_pfad()).spawn();
                }
                if !zustand.befehl.is_empty() && ui.small_button("Letzten Befehl kopieren").clicked() {
                    ui.ctx().copy_text(zustand.befehl.clone());
                }
            });
        });
    }

    fn mitte(&mut self, ui: &mut egui::Ui, zustand: &Zustand) {
        let Some(modell) = self.modell().cloned() else {
            ui.label("Keine Modelle in modelle.json. „Bibliothek durchsuchen …“ links.");
            return;
        };
        let analyse = self.analysen.get(&modell.id).cloned();
        let mut neu = false;
        ui.horizontal(|ui| {
            ui.label(RichText::new(modell.anzeige()).size(22.0).strong());
            neu = ui
                .button("Neu einlesen")
                .on_hover_text("modelle.json, GGUF-Dateien, Messwerte und Profile neu von der Platte lesen")
                .clicked();
        });
        if neu {
            self.neu_einlesen();
            return;
        }
        match &analyse {
            None => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("GGUF-Kopf wird gelesen …");
                });
            }
            Some(Err(e)) => {
                ui.label(RichText::new(format!("Modell nicht lesbar: {e}")).color(ROT));
            }
            Some(Ok((a, _))) => {
                let mut t = vec![a.architektur.clone()];
                if !a.haupt_typ.is_empty() {
                    t.push(a.haupt_typ.clone());
                }
                t.push(format!("Gewichte {} GB", system::gb(a.gewichte_mib())));
                if a.ist_moe() {
                    t.push(format!("davon Experten {} GB", system::gb(a.experten_mib)));
                }
                if a.ple_mib > 0.0 {
                    t.push(format!("Engram {} {} GB", a.ple_typ, system::gb(a.ple_mib)));
                }
                if a.kontext_max > 0 {
                    t.push(format!("Kontext bis {}K", a.kontext_max / 1024));
                }
                ui.label(RichText::new(t.join(" · ")).weak());
            }
        }
        ui.label(RichText::new(&modell.datei).small().weak());
        ui.add_space(8.0);

        // ---------------- Profile
        ui.horizontal(|ui| {
            ui.label(RichText::new("Profil").strong());
            let mut wahl = None;
            egui::ComboBox::from_id_salt("profil").selected_text(&self.profil.name).show_ui(ui, |ui| {
                for n in &self.profile {
                    if ui.selectable_label(*n == self.profil.name, n).clicked() {
                        wahl = Some(n.clone());
                    }
                }
            });
            if let Some(n) = wahl {
                self.profil = konfig::profil_laden(&modell, &n);
                self.profil_gespeichert = self.profil.clone();
                self.einst.profil_je_modell.insert(modell.id.clone(), n);
                konfig::einstellungen_speichern(&self.einst);
            }
            let geaendert = self.profil != self.profil_gespeichert;
            if ui.add_enabled(geaendert, egui::Button::new("Speichern")).clicked() {
                match konfig::profil_speichern(&modell, &self.profil) {
                    Ok(()) => {
                        self.profil_gespeichert = self.profil.clone();
                        self.melden(format!("Profil „{}“ gespeichert.", self.profil.name));
                    }
                    Err(e) => self.melden(format!("Speichern fehlgeschlagen: {e}")),
                }
            }
            if ui.button("Neu …").clicked() {
                self.neu_name = Some(String::new());
            }
            if ui.add_enabled(self.profile.len() > 1, egui::Button::new("Löschen")).clicked() {
                self.loeschen_frage = true;
            }
            if geaendert {
                ui.label(RichText::new("ungespeichert").color(GELB).small());
                if ui.small_button("verwerfen").clicked() {
                    self.profil = self.profil_gespeichert.clone();
                }
            }
        });
        ui.add_space(8.0);

        let plan_a = self.plan_fuer(zustand);

        // ---------------- Speicherplan
        if let Some((plan, a)) = &plan_a {
            egui::Frame::group(ui.style()).inner_margin(10.0).show(ui, |ui| {
                ui.set_width(ui.available_width());
                let (farbe, urteil) = match plan.ampel() {
                    Ampel::Gruen => (GRUEN, "passt"),
                    Ampel::Gelb => (GELB, "knapp"),
                    Ampel::Rot => (ROT, "passt nicht"),
                };
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Speicherplan").strong());
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(12.0), egui::Sense::hover());
                    ui.painter().circle_filled(r.center(), 5.0, farbe);
                    ui.label(RichText::new(urteil).color(farbe).strong());
                    let modus = if plan.modus == "cache" {
                        format!(
                            "Experten-Cache {} GB (~{:.0} % der Experten auf der GPU)",
                            system::gb(plan.cache_mib),
                            100.0 * plan.cache_mib / a.experten_mib.max(1.0)
                        )
                    } else {
                        "alles auf der GPU".into()
                    };
                    ui.label(RichText::new(modus).weak());
                });
                ui.add_space(4.0);
                ui.label(format!(
                    "GPU: {} GB von {} GB frei",
                    system::gb(plan.gpu_bedarf()),
                    system::gb(plan.gpu_frei)
                ));
                stapel(ui, &plan.gpu, plan.gpu_gesamt, plan.gpu_frei);
                legende(ui, &plan.gpu);
                if !plan.ram.is_empty() {
                    ui.add_space(4.0);
                    ui.label(format!(
                        "RAM: {} GB von {} GB frei",
                        system::gb(plan.ram_bedarf()),
                        system::gb(plan.ram_frei)
                    ));
                    stapel(ui, &plan.ram, plan.ram_gesamt, plan.ram_frei);
                    legende(ui, &plan.ram);
                }
                if !plan.ssd.is_empty() {
                    ui.add_space(4.0);
                    ui.label(format!("SSD (wird bei Bedarf gelesen): {} GB", system::gb(Plan::summe(&plan.ssd))));
                    legende(ui, &plan.ssd);
                }
                ui.add_space(2.0);
                ui.label(
                    RichText::new(format!(
                        "KV {:.1} KiB je Token ({}), Rechenpuffer {}, Reserve {} GB. MTP {}, Bildteil {}.",
                        plan.kv_kib,
                        plan.kv_quelle,
                        plan.rechen_quelle,
                        system::gb(plan.gpu.iter().find(|t| t.0 == Teil::Reserve).map(|t| t.1).unwrap_or(0.0)),
                        if plan.mtp_an { "an" } else { "aus" },
                        if !plan.bild_an { "aus" } else if plan.bild_gpu { "GPU" } else { "CPU" }
                    ))
                    .small()
                    .weak(),
                );
                for h in &plan.hinweise {
                    ui.label(RichText::new(h).color(GELB));
                }
            });
            ui.add_space(8.0);
        }
        let analyse_ok = plan_a.as_ref().map(|(_, a)| a.clone());
        let engramme: Vec<EngramFassung> = match &analyse {
            Some(Ok((_, e))) => e.clone(),
            _ => Vec::new(),
        };

        // ---------------- Laden
        let p = &mut self.profil;
        egui::CollapsingHeader::new(RichText::new("Laden").strong()).id_salt("laden").default_open(true).show(ui, |ui| {
            egui::Grid::new("laden_grid").num_columns(2).spacing([16.0, 8.0]).show(ui, |ui| {
                ui.label("Kontext");
                let max = analyse_ok.as_ref().map(|a| a.kontext_max).filter(|k| *k > 0).unwrap_or(262144).max(8192);
                ui.horizontal(|ui| {
                    ui.add(egui::Slider::new(&mut p.kontext, 2048..=max).logarithmic(true).step_by(1024.0));
                    for (t, w) in [("32K", 32768u32), ("64K", 65536), ("128K", 131072)] {
                        if w <= max && ui.small_button(t).clicked() {
                            p.kontext = w;
                        }
                    }
                });
                ui.end_row();
                ui.label("KV-Cache");
                egui::ComboBox::from_id_salt("kv").selected_text(&p.kv).show_ui(ui, |ui| {
                    for k in ["q8_0", "f16", "q4_0"] {
                        ui.selectable_value(&mut p.kv, k.to_string(), k);
                    }
                });
                ui.end_row();
                let moe = analyse_ok.as_ref().map(|a| a.ist_moe()).unwrap_or(false);
                ui.label("Verteilung");
                ui.horizontal(|ui| {
                    ui.radio_value(&mut p.modus, "auto".to_string(), "automatisch");
                    ui.radio_value(&mut p.modus, "gpu".to_string(), "alles auf GPU");
                    ui.add_enabled_ui(moe, |ui| {
                        ui.radio_value(&mut p.modus, "cache".to_string(), "Experten-Cache");
                    });
                });
                ui.end_row();
                if moe {
                    let experten = analyse_ok.as_ref().map(|a| a.experten_mib).unwrap_or(0.0) as u32;
                    ui.label("Cache-Größe");
                    ui.horizontal(|ui| {
                        let mut auto = p.cache_mib == 0;
                        if ui.checkbox(&mut auto, "automatisch").changed() {
                            p.cache_mib = if auto { 0 } else { (experten / 2).max(2000) };
                        }
                        if !auto {
                            ui.add(egui::Slider::new(&mut p.cache_mib, 2000..=experten.max(2001)).suffix(" MiB").step_by(256.0));
                        }
                    });
                    ui.end_row();
                    ui.label("CPU-Anteil bei Fehlgriff");
                    ui.add(egui::Slider::new(&mut p.cpu_share, 0.0..=1.0).step_by(0.05))
                        .on_hover_text("Anteil der Cache-Fehlgriffe, die die CPU rechnet statt die Experten auf die GPU zu laden (Reddit-Messung: 0,90 am besten).");
                    ui.end_row();
                }
                let hat_mtp = analyse_ok.as_ref().map(|a| a.hat_mtp).unwrap_or(false);
                ui.label("MTP (schnelleres Decodieren)");
                ui.add_enabled_ui(hat_mtp, |ui| {
                    ui.horizontal(|ui| {
                        for (w, t) in [("auto", "auto"), ("an", "an"), ("aus", "aus")] {
                            ui.radio_value(&mut p.mtp, w.to_string(), t);
                        }
                        ui.label("Tiefe");
                        zahl_feld(ui, &mut p.mtp_n, 1, 4, 0.05);
                    });
                });
                ui.end_row();
                let hat_bild = analyse_ok.as_ref().map(|a| a.mmproj_mib > 0.0).unwrap_or(false);
                ui.label("Bildteil");
                ui.add_enabled_ui(hat_bild, |ui| {
                    ui.horizontal(|ui| {
                        let mut an = !p.ohne_bild;
                        if ui.checkbox(&mut an, "laden").changed() {
                            p.ohne_bild = !an;
                        }
                        for (w, t) in [("auto", "auto"), ("gpu", "GPU"), ("cpu", "CPU")] {
                            ui.radio_value(&mut p.bild_ort, w.to_string(), t);
                        }
                    });
                });
                ui.end_row();
            });
        });

        // ---------------- Engram
        if !engramme.is_empty() {
            egui::CollapsingHeader::new(RichText::new("Engram").strong()).id_salt("engram").default_open(true).show(ui, |ui| {
                ui.label(RichText::new("Die n-Gramm-Tabelle (per_layer_token_embd) braucht keinen Grafikspeicher. Genauere Fassungen verringern die Abweichung vom Original; KLD-Werte laut Unsloth, gemessen an Qwen4 UD-Q4_K_XL.").small().weak());
                ui.add_space(4.0);
                let beste = plan::engram_waehlen(&engramme, "auto").map(|e| e.titel()).unwrap_or_default();
                ui.radio_value(&mut p.engram, "auto".to_string(), format!("automatisch (genaueste: {beste})"));
                for e in &engramme {
                    let kld = plan::engram_kld(&e.typ).map(|k| format!(" · KLD {k:.4}")).unwrap_or_default();
                    ui.radio_value(&mut p.engram, e.schluessel.clone(), format!("{} · {} GB{kld}", e.titel(), system::gb(e.mib)));
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label("Ablage");
                    ui.radio_value(&mut p.engram_ablage, "ssd".to_string(), "SSD, bei Bedarf lesen")
                        .on_hover_text("--lazy-mode on: je Token werden nur wenige Zeilen gelesen; kostet keinen RAM.");
                    ui.radio_value(&mut p.engram_ablage, "ram".to_string(), "ganz in den RAM")
                        .on_hover_text("--lazy-mode off: etwas schneller, belegt aber die volle Größe im RAM.");
                });
            });
        }

        // ---------------- Sampling
        egui::CollapsingHeader::new(RichText::new("Sampling").strong()).id_salt("sampling").default_open(true).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.checkbox(&mut p.denken, "Denken (Reasoning)");
                if let Some(e) = &modell.sampling {
                    if ui.small_button("Empfehlung des Modells").on_hover_text(e.kurz()).clicked() {
                        e.anwenden(&mut p.parameter);
                        p.ohne_denken = konfig::SamplingOhneDenken::default();
                    }
                }
            });
            egui::Grid::new("sampling_grid").num_columns(6).spacing([12.0, 6.0]).show(ui, |ui| {
                if p.denken {
                    let q = &mut p.parameter;
                    ui.label("Temperatur");
                    zahl_feld(ui, &mut q.temp, 0.0, 2.0, 0.01);
                    ui.label("Top-P");
                    zahl_feld(ui, &mut q.top_p, 0.0, 1.0, 0.01);
                    ui.label("Top-K");
                    zahl_feld(ui, &mut q.top_k, 0, 200, 0.2);
                    ui.end_row();
                    ui.label("Min-P");
                    zahl_feld(ui, &mut q.min_p, 0.0, 1.0, 0.01);
                    ui.label("Presence");
                    zahl_feld(ui, &mut q.presence_penalty, 0.0, 2.0, 0.01);
                    ui.label("Repeat");
                    zahl_feld(ui, &mut q.repeat_penalty, 0.5, 2.0, 0.01);
                    ui.end_row();
                    ui.label("Frequency");
                    zahl_feld(ui, &mut q.frequency_penalty, 0.0, 2.0, 0.01);
                    ui.end_row();
                } else {
                    let s = &mut p.ohne_denken;
                    ui.label("Temperatur");
                    zahl_feld(ui, &mut s.temp, 0.0, 2.0, 0.01);
                    ui.label("Top-P");
                    zahl_feld(ui, &mut s.top_p, 0.0, 1.0, 0.01);
                    ui.label("Top-K");
                    zahl_feld(ui, &mut s.top_k, 0, 200, 0.2);
                    ui.end_row();
                    ui.label("Min-P");
                    zahl_feld(ui, &mut s.min_p, 0.0, 1.0, 0.01);
                    ui.label("Presence");
                    zahl_feld(ui, &mut s.presence_penalty, 0.0, 2.0, 0.01);
                    ui.end_row();
                }
            });
        });

        // ---------------- Erweitert
        egui::CollapsingHeader::new(RichText::new("Erweitert").strong()).id_salt("erweitert").default_open(false).show(ui, |ui| {
            let q = &mut p.parameter;
            egui::Grid::new("erw_grid").num_columns(6).spacing([12.0, 6.0]).show(ui, |ui| {
                ui.label("GPU-Layer");
                zahl_feld(ui, &mut q.ngl, 0, 999, 0.5);
                ui.label("Threads");
                zahl_feld(ui, &mut q.threads, 1, 64, 0.1);
                ui.label("Threads-Batch");
                zahl_feld(ui, &mut q.threads_batch, 1, 64, 0.1);
                ui.end_row();
                ui.label("Batch");
                zahl_feld(ui, &mut q.batch, 32, 8192, 8.0);
                ui.label("UBatch");
                zahl_feld(ui, &mut q.ubatch, 32, 8192, 8.0);
                ui.label("Flash-Attention");
                egui::ComboBox::from_id_salt("fa").selected_text(&q.flash).show_ui(ui, |ui| {
                    for f in ["on", "off", "auto"] {
                        ui.selectable_value(&mut q.flash, f.to_string(), f);
                    }
                });
                ui.end_row();
                ui.label("Seed");
                zahl_feld(ui, &mut q.seed, -1, i64::MAX, 1.0);
                ui.label("Max. Tokens");
                zahl_feld(ui, &mut q.n_predict, -1, 1_000_000, 10.0);
                ui.label("Port");
                zahl_feld(ui, &mut p.port, 1024, 65535, 1.0);
                ui.end_row();
                ui.label("Prompt-Cache RAM (MiB)").on_hover_text("--cache-ram: llama.cpp hält frühere Prompts im RAM, Standard dort 8192. 0 = aus.");
                zahl_feld(ui, &mut p.cache_ram_mib, 0, 32768, 64.0);
                ui.end_row();
            });
            ui.horizontal(|ui| {
                ui.label("Weitere Argumente");
                ui.add(egui::TextEdit::singleline(&mut p.extra).desired_width(f32::INFINITY).hint_text("z. B. --cache-reuse 256"));
            });
        });

        // ---------------- Befehl
        if let (Some((plan, a)), Some(server)) = (&plan_a, system::llama_server_finden()) {
            egui::CollapsingHeader::new(RichText::new("Befehl").strong()).id_salt("befehl").default_open(false).show(ui, |ui| {
                let text = plan::befehl_text(&server, &plan::argumente(&modell, a, &self.profil, plan));
                ui.add(egui::Label::new(RichText::new(&text).monospace().size(11.5)).wrap());
                if ui.small_button("Kopieren").clicked() {
                    ui.ctx().copy_text(text);
                }
            });
        }
    }

    fn dialoge(&mut self, ctx: &egui::Context) {
        // Neues Profil
        if let Some(mut name) = self.neu_name.take() {
            let mut offen = true;
            let mut fertig = false;
            egui::Window::new("Neues Profil").collapsible(false).resizable(false).open(&mut offen).show(ctx, |ui| {
                ui.label("Name (übernimmt die aktuellen Werte):");
                let r = ui.text_edit_singleline(&mut name);
                r.request_focus();
                if ui.button("Anlegen").clicked() || ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    fertig = true;
                }
            });
            let name_ok = !name.trim().is_empty() && !name.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|']);
            if fertig && name_ok {
                if let Some(m) = self.modell().cloned() {
                    self.profil.name = name.trim().to_string();
                    if konfig::profil_speichern(&m, &self.profil).is_ok() {
                        self.profil_gespeichert = self.profil.clone();
                        self.profile = konfig::profile_liste(&m);
                        self.einst.profil_je_modell.insert(m.id.clone(), self.profil.name.clone());
                        konfig::einstellungen_speichern(&self.einst);
                        self.melden(format!("Profil „{}“ angelegt.", self.profil.name));
                    }
                }
            } else if offen && !fertig {
                self.neu_name = Some(name);
            }
        }
        // Profil loeschen
        if self.loeschen_frage {
            let mut offen = true;
            let mut ja = false;
            egui::Window::new("Profil löschen").collapsible(false).resizable(false).open(&mut offen).show(ctx, |ui| {
                ui.label(format!("Profil „{}“ wirklich löschen?", self.profil.name));
                ui.horizontal(|ui| {
                    if ui.button("Löschen").clicked() {
                        ja = true;
                    }
                });
            });
            if ja {
                if let Some(m) = self.modell().cloned() {
                    let _ = konfig::profil_loeschen(&m, &self.profil.name);
                    let i = self.gewaehlt;
                    self.einst.profil_je_modell.remove(&m.id);
                    self.modell_waehlen(i);
                }
                self.loeschen_frage = false;
            } else {
                self.loeschen_frage = offen;
            }
        }
        // Bibliothek
        if let Some(mut funde) = self.bibliothek.take() {
            let mut offen = true;
            let mut uebernehmen = false;
            egui::Window::new("Bibliothek").collapsible(false).default_width(640.0).open(&mut offen).show(ctx, |ui| {
                if funde.is_empty() {
                    ui.label(format!("Keine neuen GGUF-Dateien unter {}.", konfig::MODELL_WURZEL));
                    return;
                }
                ui.label("Neue GGUF-Dateien – anhaken, was in die Liste soll:");
                egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                    for (p, an) in funde.iter_mut() {
                        ui.checkbox(an, p.to_string_lossy());
                    }
                });
                if ui.button("Übernehmen").clicked() {
                    uebernehmen = true;
                }
            });
            if uebernehmen {
                let neu: Vec<Modell> = funde.iter().filter(|(_, an)| *an).map(|(p, _)| konfig::modell_aus_datei(p)).collect();
                let n = neu.len();
                self.daten.modelle.extend(neu);
                match konfig::modelle_speichern(&self.daten) {
                    Ok(()) => self.melden(format!("{n} Modell(e) in modelle.json übernommen.")),
                    Err(e) => self.melden(format!("modelle.json nicht geschrieben: {e}")),
                }
            } else if offen {
                self.bibliothek = Some(funde);
            }
        }
        // Updater
        if self.update_offen {
            let mut offen = true;
            egui::Window::new("llama.cpp aktualisieren").collapsible(false).default_width(560.0).open(&mut offen).show(ctx, |ui| {
                self.update_ui(ui);
            });
            self.update_offen = offen;
        }
    }

    fn update_ui(&mut self, ui: &mut egui::Ui) {
        let lokal = *self.build.lock().unwrap();
        let u = self.update.clone();
        let mut s = u.lock().unwrap();
        ui.label(format!(
            "Installiert: {}",
            lokal.map(|b| format!("b{b}")).unwrap_or_else(|| "unbekannt".into())
        ));
        if let Some(n) = &s.neu {
            ui.label(format!("Neueste Windows-CUDA-Version: b{} vom {}", n.build, n.datum));
            ui.hyperlink_to("Release-Seite", &n.seite);
        }
        if !s.meldung.is_empty() {
            ui.label(RichText::new(&s.meldung).color(AKZENT));
        }
        if let Some((g, t)) = s.fortschritt {
            let f = if t > 0 { g as f32 / t as f32 } else { 0.0 };
            ui.add(egui::ProgressBar::new(f).text(format!("{} / {} MB", g / 1_048_576, t / 1_048_576)));
        }
        ui.horizontal(|ui| {
            if ui.add_enabled(!s.pruefe, egui::Button::new("Prüfen")).clicked() {
                s.pruefe = true;
                s.meldung = "Prüfe GitHub …".into();
                let u2 = u.clone();
                std::thread::spawn(move || {
                    let r = updater::neueste_version();
                    let mut s = u2.lock().unwrap();
                    s.pruefe = false;
                    match r {
                        Ok(Some(n)) => {
                            s.meldung = match lokal {
                                Some(b) if b >= n.build => "Schon aktuell.".into(),
                                _ => "Neue Version verfügbar.".into(),
                            };
                            let von = lokal.unwrap_or(n.build.saturating_sub(1));
                            let bis = n.build;
                            s.neu = Some(n);
                            drop(s);
                            if von < bis {
                                if let Ok(e) = updater::changelog(von, bis) {
                                    u2.lock().unwrap().eintraege = e;
                                }
                            }
                        }
                        Ok(None) => s.meldung = "Kein passendes Release gefunden.".into(),
                        Err(e) => s.meldung = format!("Fehler: {e}"),
                    }
                });
            }
            let laden_ok = s.neu.as_ref().map(|n| lokal.map(|b| b < n.build).unwrap_or(true)).unwrap_or(false);
            if ui.add_enabled(laden_ok && !s.pruefe && s.zip.is_none(), egui::Button::new("Herunterladen")).clicked() {
                if let Some(n) = s.neu.clone() {
                    s.pruefe = true;
                    let u2 = u.clone();
                    std::thread::spawn(move || {
                        let ziel = updater::update_ordner().join(&n.zip_name);
                        let u3 = u2.clone();
                        let r = updater::herunterladen(&n.zip_url, &ziel, move |g, t| {
                            u3.lock().unwrap().fortschritt = Some((g, t));
                        });
                        let mut s = u2.lock().unwrap();
                        s.pruefe = false;
                        match r {
                            Ok(()) => {
                                s.zip = Some(ziel);
                                s.meldung = "Geladen. Zum Installieren wird der Server gestoppt.".into();
                            }
                            Err(e) => s.meldung = format!("Download fehlgeschlagen: {e}"),
                        }
                    });
                }
            }
            if ui.add_enabled(s.zip.is_some() && !s.fertig && !s.pruefe, egui::Button::new("Installieren")).clicked() {
                if let Some(zip) = s.zip.clone() {
                    s.pruefe = true;
                    let u2 = u.clone();
                    let kern = self.kern.clone();
                    let build = self.build.clone();
                    std::thread::spawn(move || {
                        let (tx, rx) = channel();
                        let _ = kern.send(Befehl::Stopp { antwort: Some(tx) });
                        let _ = rx.recv_timeout(std::time::Duration::from_secs(30));
                        std::thread::sleep(std::time::Duration::from_secs(1));
                        let r = updater::installieren(&zip);
                        let mut s = u2.lock().unwrap();
                        s.pruefe = false;
                        match r {
                            Ok(_) => {
                                s.fertig = true;
                                s.meldung = "Installiert. Alte llama-server.exe liegt als .alt daneben.".into();
                                drop(s);
                                *build.lock().unwrap() = updater::lokaler_build();
                            }
                            Err(e) => s.meldung = format!("Installation fehlgeschlagen: {e}"),
                        }
                    });
                }
            }
        });
        if !s.eintraege.is_empty() {
            ui.separator();
            ui.label(RichText::new(format!("Änderungen ({})", s.eintraege.len())).strong());
            egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                for e in &s.eintraege {
                    ui.label(RichText::new(format!("{}  {}  ({})", e.datum, e.text, e.autor)).small());
                }
            });
        }
        if s.pruefe {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
        }
    }
}

/// Fuer main: Fenstersymbol
pub fn fenster_symbol() -> egui::IconData {
    egui::IconData { rgba: crate::tray::sonne(crate::tray::AKZENT, 64), width: 64, height: 64 }
}

#[allow(dead_code)]
fn _unbenutzt(_: Teil) {}
