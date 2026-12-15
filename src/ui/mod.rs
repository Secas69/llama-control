//! Oberflaeche (egui): Rahmen mit Kopf, Modellliste und Fuss. Der Inhalt liegt in
//! `einrichtung` (erster Start), `modell` (ein Modell), `llamacpp` (Version und Update), `dienste` (LiteLLM, ComfyUI) und `dialoge`.

#[cfg(debug_assertions)]
pub mod bilder;
mod dialoge;
mod dienste;
mod einrichtung;
mod elemente;
mod hilfe;
mod llamacpp;
mod modell;
mod ordner;

use self::dienste::{Dienst, Dienste};
use self::elemente::*;
use self::llamacpp::LlamaCpp;
use self::ordner::OrdnerWahl;
use crate::api::UiWunsch;
use crate::kern::{self, Art, Befehl, Geteilt, Zustand};
use crate::konfig::{self, Einstellungen, Modell, ModellDatei, Profil};
use crate::plan::{self, Analyse, EngramFassung, Messung, Plan, Umgebung};
use crate::{comfy, litellm, system, weiche};
use eframe::egui::{self, Color32, RichText, Vec2};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Instant;

type AnalyseErgebnis = Result<(Analyse, Vec<EngramFassung>), String>;

/// Hauptreiter im Kopf
#[derive(Debug, Clone, Copy, PartialEq)]
enum Ansicht {
    Modelle,
    LlamaCpp,
    Dienst(Dienst),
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
    meldung: Option<(String, Instant)>,
    protokoll_offen: bool,
    /// >0: unsichtbar gestartet, nach dem ersten Bild ausblenden
    verstecken_nach: u8,
    /// Fenster liegt noch ausserhalb des Bildschirms (versteckter Start)
    ausserhalb: bool,
    ansicht: Ansicht,
    /// Einrichtung statt Modellansicht zeigen
    einrichtung_offen: bool,
    /// Startbefehl, der auf ein „Trotzdem“ wartet, und der Kontext, der passen wuerde
    startfrage: Option<(Befehl, u32)>,
    ordner: OrdnerWahl,
    llamacpp: LlamaCpp,
    dienste: Dienste,
    #[cfg(debug_assertions)]
    pub bilder: Option<bilder::Bilderlauf>,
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
        schriften(&cc.egui_ctx);
        stil(&cc.egui_ctx, einst.dunkel);
        let daten = konfig::modelle_laden();
        let gewaehlt = einst.modell.as_ref().and_then(|id| daten.modelle.iter().position(|m| &m.id == id)).unwrap_or(0);
        let (analyse_tx, analyse_rx) = channel();
        let llamacpp = LlamaCpp::neu(z.clone(), kern.clone());
        let dienste = Dienste::neu(&z);
        let leer = daten.modelle.is_empty();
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
            meldung: None,
            protokoll_offen: false,
            verstecken_nach: if versteckt { 3 } else { 0 },
            ausserhalb: versteckt,
            ansicht: Ansicht::Modelle,
            einrichtung_offen: leer,
            startfrage: None,
            ordner: OrdnerWahl::default(),
            llamacpp,
            dienste,
            #[cfg(debug_assertions)]
            bilder: None,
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

    /// OpenCode erfaehrt den Kontext ueber LiteLLM; das startet nur neu, wenn sich dadurch etwas aendert
    fn kontext_weitergeben(&self) {
        let z = self.z.clone();
        std::thread::spawn(move || litellm::aktualisieren(&z));
    }

    /// Profil als „zuletzt benutzt“ merken (None = vergessen)
    fn profil_merken(&mut self, modell_id: &str, name: Option<String>) {
        self.einst = konfig::einstellungen_aendern(|e| {
            match name {
                Some(n) => e.profil_je_modell.insert(modell_id.to_string(), n),
                None => e.profil_je_modell.remove(modell_id),
            };
        });
        self.kontext_weitergeben();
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
        // Es laeuft immer nur ein Modell: was das jetzige belegt, wird beim (Neu-)Start oder Wechsel frei
        let (gpu, ram) = if zustand.laeuft { (zustand.modell_gpu, zustand.modell_ram) } else { (0.0, 0.0) };
        let u = Umgebung {
            gpu_frei: zustand.gpu_frei + gpu,
            gpu_gesamt: zustand.gpu_gesamt,
            ram_frei: zustand.ram_frei + ram,
            ram_gesamt: zustand.ram_gesamt,
        };
        Some((plan::planen(m, a, &self.profil, e, self.messungen.get(&m.id), &u), a.clone()))
    }
}

impl eframe::App for App {
    #[cfg(debug_assertions)]
    fn raw_input_hook(&mut self, _ctx: &egui::Context, eingabe: &mut egui::RawInput) {
        self.klick_einspeisen(eingabe);
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        #[cfg(debug_assertions)]
        self.bilderlauf(ctx);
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

        let grund = farben(ui).grund;
        let flaeche = |x: i8, y: i8| egui::Frame::new().fill(grund).inner_margin(egui::Margin::symmetric(x, y));
        egui::Panel::top("kopf").frame(flaeche(16, 8)).show(ui, |ui| self.kopf(ui, &zustand));
        egui::Panel::bottom("fuss").frame(flaeche(16, 4)).show(ui, |ui| self.fuss(ui, &zustand));
        hilfe::hilfe_setzen(&ctx, self.einst.hilfe);
        if let Some((zweck, pfad)) = self.ordner.abholen() {
            self.ordner_gewaehlt(zweck, pfad);
        }
        if self.ansicht == Ansicht::Modelle && !self.einrichtung_offen {
            let liste = egui::Panel::left("liste").resizable(true).default_size(300.0).size_range(240.0..=420.0);
            liste.show_separator_line(false).frame(flaeche(8, 12)).show(ui, |ui| self.modellliste(ui, &zustand));
        }
        egui::CentralPanel::default().frame(flaeche(16, 12)).show(ui, |ui| match self.ansicht {
            Ansicht::Modelle if self.einrichtung_offen => self.einrichtung(ui),
            Ansicht::Modelle => {
                self.einfuehrung(ui, "Modelle");
                self.llama_fehlt(ui);
                if self.bibliothek.is_some() {
                    karte(ui, |ui| {
                        titel(ui, "Neue Modelle");
                        self.funde(ui);
                    });
                }
                self.mitte(ui, &zustand);
            }
            Ansicht::LlamaCpp => {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    self.einfuehrung(ui, "llama.cpp");
                    self.llamacpp.zeigen(ui, &mut self.ordner);
                });
            }
            Ansicht::Dienst(d) => {
                self.einfuehrung(ui, if d == Dienst::LiteLLM { "LiteLLM" } else { "ComfyUI" });
                self.dienste.zeigen(ui, d, &self.z, &mut self.einst, &mut self.ordner);
            }
        });
        self.dialoge(&ctx);
    }
}

impl App {
    /// Eine Zeile: Name, Hauptreiter mit Zustand, Speicheranzeigen, Hell/Dunkel
    fn kopf(&mut self, ui: &mut egui::Ui, zustand: &Zustand) {
        ui.horizontal(|ui| {
            ui.set_min_height(52.0);
            ui.spacing_mut().item_spacing.x = 4.0;
            let breit = ui.available_width();
            if breit > 1080.0 {
                ui.label(fett(konfig::NAME).size(18.0));
                ui.add_space(16.0);
            }
            for (ansicht, name, stand) in self.hauptreiter(zustand) {
                if hauptreiter(ui, self.ansicht == ansicht, name, &stand).clicked() {
                    self.ansicht = ansicht;
                }
            }
            rechts(ui, |ui| {
                ui.spacing_mut().item_spacing.x = 20.0;
                let (zeichen, name) = if self.einst.dunkel { (symbol::SONNE, "Helles Design") } else { (symbol::MOND, "Dunkles Design") };
                if symbolknopf(ui, true, zeichen, name).clicked() {
                    self.dunkel_umschalten(ui.ctx());
                }
                let name = if self.einst.hilfe { "Hilfe ausblenden" } else { "Hilfe und Einführungen zeigen" };
                let farbe = if self.einst.hilfe { farben(ui).akzent } else { farben(ui).text_leise };
                if symbolknopf_farbig(ui, true, symbol::HILFE, name, farbe).clicked() {
                    self.einst = konfig::einstellungen_aendern(|e| {
                        e.hilfe = !e.hilfe;
                        // wieder eingeschaltet: auch die Einfuehrungen noch einmal
                        e.hilfe_gelesen.clear();
                    });
                }
                if breit > 960.0 {
                    let z = zustand;
                    speicher_anzeige(ui, "RAM", z.modell_ram, z.ram_gesamt - z.ram_frei, z.ram_gesamt);
                    speicher_anzeige(ui, "GPU", z.modell_gpu, z.gpu_belegt, z.gpu_gesamt);
                }
            });
        });
    }

    /// Einfuehrung des Reiters, solange Hilfe an und noch nicht „Verstanden“
    fn einfuehrung(&mut self, ui: &mut egui::Ui, reiter: &str) {
        if self.einst.hilfe && !self.einst.hilfe_gelesen.iter().any(|r| r == reiter) && hilfe::einfuehrung(ui, reiter) {
            self.einst = konfig::einstellungen_aendern(|e| e.hilfe_gelesen.push(reiter.to_string()));
        }
    }

    /// Die Hauptreiter mit dem Zustand, der unter ihrem Namen steht
    fn hauptreiter(&self, z: &Zustand) -> [(Ansicht, &'static str, ReiterStand); 4] {
        let stand = |ton, text: String, update| ReiterStand { ton: Some(ton), text, update };
        let name = z.modell_name.clone().unwrap_or_else(|| "Modell".into());
        let modell = match (z.laeuft, z.bereit) {
            (true, true) => stand(Ton::Gut, name, None),
            (true, false) => stand(Ton::Warnung, format!("lädt {} %", z.fortschritt), None),
            _ => stand(Ton::Aus, "keins geladen".into(), None),
        };
        let dienst = |an: bool, da: bool, update| match (an, da) {
            (true, _) => stand(Ton::Gut, "läuft".into(), update),
            (false, true) => stand(Ton::Aus, "gestoppt".into(), update),
            (false, false) => ReiterStand { ton: None, text: "nicht installiert".into(), update: None },
        };
        let llamacpp = ReiterStand { ton: None, text: self.llamacpp.version(), update: self.llamacpp.update() };
        [
            (Ansicht::Modelle, "Modelle", modell),
            (Ansicht::LlamaCpp, "llama.cpp", llamacpp),
            (
                Ansicht::Dienst(Dienst::LiteLLM),
                "LiteLLM",
                dienst(litellm::pid().is_some(), litellm::eingerichtet(), self.dienste.litellm_update()),
            ),
            (
                Ansicht::Dienst(Dienst::ComfyUI),
                "ComfyUI",
                dienst(self.dienste.comfy_an(), comfy::eingerichtet(), self.dienste.comfy_update()),
            ),
        ]
    }

    fn modellliste(&mut self, ui: &mut egui::Ui, zustand: &Zustand) {
        // unten fest: was fuer alle Modelle gilt
        egui::Panel::bottom("liste_fuss").show_separator_line(false).frame(egui::Frame::new().inner_margin(8)).show(ui, |ui| {
            let mut auto = weiche::auto_laden();
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if schalter(ui, &mut auto, "Bei Anfragen laden").changed() {
                    weiche::auto_laden_setzen(auto, &self.z);
                }
                hilfe::info(ui, "Bei Anfragen laden");
            });
            ui.horizontal(|ui| {
                hinweis(ui, "Entladen nach");
                hilfe::info(ui, "Entladen nach");
                let wahl = [(0, "nie"), (10, "10 Minuten"), (30, "30 Minuten"), (60, "1 Stunde"), (180, "3 Stunden")];
                let mut min = self.einst.entladen_nach_min;
                let text = wahl.iter().find(|w| w.0 == min).map_or_else(|| format!("{min} Minuten"), |w| w.1.to_string());
                egui::ComboBox::from_id_salt("entladen").selected_text(text).width(130.0).show_ui(ui, |ui| {
                    for (w, text) in wahl {
                        ui.selectable_value(&mut min, w, text);
                    }
                });
                if min != self.einst.entladen_nach_min {
                    self.einst = konfig::einstellungen_aendern(|e| e.entladen_nach_min = min);
                }
            })
            .response
            .on_hover_text("Kommt so lange keine Anfrage, gibt das Modell den Grafikspeicher frei. Ebenso ComfyUI nach dem letzten Bild.");
            ui.horizontal(|ui| {
                if knopf(ui, true, Some(symbol::SUCHEN), "Modelle suchen")
                    .on_hover_text("neue GGUF-Dateien in die Liste aufnehmen")
                    .clicked()
                {
                    self.modelle_suchen();
                }
                let ordner = format!("Modellordner ändern\n{}", konfig::modell_ordner().display());
                if symbolknopf(ui, self.ordner.frei(), symbol::ORDNER, &ordner).clicked() {
                    self.ordner.oeffnen(ordner::Zweck::Modelle);
                }
            });
        });
        let mut wahl = None;
        egui::ScrollArea::vertical().id_salt("liste_scroll").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            for (i, m) in self.daten.modelle.iter().enumerate() {
                let laeuft = zustand.laeuft && zustand.modell_id.as_deref() == Some(&m.id);
                let ton = laeuft.then_some(if zustand.bereit { Ton::Gut } else { Ton::Warnung });
                let analyse = self.analysen.get(&m.id).and_then(|a| a.as_ref().ok());
                if listeneintrag(ui, m, analyse, i == self.gewaehlt, ton).clicked() {
                    wahl = Some(i);
                }
            }
        });
        if let Some(i) = wahl {
            self.modell_waehlen(i);
        }
        // Analysen der uebrigen Modelle im Hintergrund nachladen
        if self.in_arbeit.is_empty()
            && let Some(m) = self.daten.modelle.iter().find(|m| !self.analysen.contains_key(&m.id)).cloned()
        {
            self.analyse_anfordern(&m);
        }
    }

    /// Schmale Statusleiste: letzte Meldung, auf Klick das ganze Protokoll
    fn fuss(&mut self, ui: &mut egui::Ui, zustand: &Zustand) {
        let f = farben(ui);
        let ton = |art: &Art| match art {
            Art::Ok => f.gut,
            Art::Warn => f.warnung,
            Art::Fehler => f.fehler,
            Art::Info => f.text_leise,
        };
        if self.protokoll_offen {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                titel(ui, "Protokoll");
                rechts(ui, |ui| {
                    if knopf(ui, true, None, "Startprotokoll öffnen").clicked() {
                        system::im_editor(&kern::log_pfad());
                    }
                    if knopf(ui, !zustand.befehl.is_empty(), None, "Letzten Befehl kopieren").clicked() {
                        ui.ctx().copy_text(zustand.befehl.clone());
                    }
                });
            });
            egui::ScrollArea::vertical().id_salt("log").max_height(180.0).auto_shrink([false, true]).stick_to_bottom(true).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for (t, art) in &zustand.protokoll {
                    ui.label(RichText::new(t).monospace().color(ton(art)));
                }
            });
        }
        for m in konfig::unlesbare() {
            meldung(ui, Ton::Fehler, m);
        }
        ui.horizontal(|ui| {
            let pfeil = if self.protokoll_offen { symbol::RUNTER } else { symbol::HOCH };
            if symbolknopf(ui, true, pfeil, "Protokoll").clicked() {
                self.protokoll_offen = !self.protokoll_offen;
            }
            let meldung_jetzt = self.meldung.as_ref().filter(|(_, seit)| seit.elapsed().as_secs() < 6);
            let (text, farbe) = match (meldung_jetzt, zustand.protokoll.back()) {
                (Some((t, _)), _) => (t.clone(), f.akzent),
                // bei offenem Protokoll steht die Zeile schon darueber
                (None, Some((t, art))) if !self.protokoll_offen => (t.clone(), ton(art)),
                _ => (String::new(), f.text_leise),
            };
            let breite = (ui.available_width() - 230.0).max(100.0);
            ui.allocate_ui(Vec2::new(breite, 32.0), |ui| {
                ui.add(egui::Label::new(RichText::new(text).small().color(farbe)).truncate());
            });
            rechts(ui, |ui| match &zustand.api_meldung {
                Some(m) => {
                    meldung(ui, Ton::Warnung, m);
                }
                None => {
                    hinweis(ui, format!("Weiche {} · API {}", self.einst.weiche_port, zustand.api_port))
                        .on_hover_text("Ports auf diesem PC: Weiche für OpenAI-kompatible Programme, API zum Steuern von Llama Control");
                }
            });
        });
    }
}

/// Ein Modell in der Liste: Name und Merkmale, ganz anklickbar
fn listeneintrag(
    ui: &mut egui::Ui,
    m: &Modell,
    analyse: Option<&(Analyse, Vec<EngramFassung>)>,
    gewaehlt: bool,
    laeuft: Option<Ton>,
) -> egui::Response {
    let f = farben(ui);
    let id = ui.make_persistent_id(("modell", &m.id));
    let beruehrt = ui.ctx().read_response(id).is_some_and(|r| r.hovered());
    let flaeche = if gewaehlt || beruehrt { f.karte } else { Color32::TRANSPARENT };
    let rand = egui::Margin { left: 14, right: 8, top: 8, bottom: 10 };
    let rahmen = egui::Frame::new().fill(flaeche).corner_radius(8).inner_margin(rand).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.style_mut().interaction.selectable_labels = false;
        ui.spacing_mut().item_spacing.y = 8.0;
        textzeile(ui, |ui| {
            if let Some(ton) = laeuft {
                punkt(ui, ton);
            }
            let name = if gewaehlt { fett(m.anzeige()) } else { RichText::new(m.anzeige()) };
            ui.add(egui::Label::new(name).wrap());
        });
        if let Some((a, e)) = analyse {
            marken(ui, |ui| {
                marke(ui, &format!("{} GB", system::gb(a.gewichte_mib() + a.ple_mib)));
                let merkmale = [("MoE", a.ist_moe()), ("Engram", !e.is_empty()), ("MTP", a.hat_mtp), ("Bild", a.mmproj_mib > 0.0)];
                for (name, _) in merkmale.iter().filter(|(_, da)| *da) {
                    marke(ui, name);
                }
            });
        }
    });
    let rect = rahmen.response.rect;
    if gewaehlt {
        let strich = egui::Rect::from_center_size(egui::pos2(rect.left() + 3.0, rect.center().y), Vec2::new(3.0, 22.0));
        ui.painter().rect_filled(strich, 1.5, f.akzent);
    }
    let r = ui.interact(rect, id, egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(m.anzeige());
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, gewaehlt, m.anzeige()));
    r
}

/// Fuer main: Fenstersymbol
pub fn fenster_symbol() -> egui::IconData {
    egui::IconData { rgba: crate::tray::sonne(crate::tray::AKZENT, 64), width: 64, height: 64 }
}
