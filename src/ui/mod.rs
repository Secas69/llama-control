//! Oberflaeche (egui). `App` haelt den Stand des Fensters, was es zeigt, steht in eigenen Modulen:
//! `rahmen` Kopf und Fuss, `liste` die Modelle links, `modell` ein Modell, `bibliothek` neue Modelle,
//! `einrichtung` der erste Start, `llamacpp` und `dienste` die uebrigen Reiter, `dialoge` Rueckfragen.
//! Darunter liegen `stil` (Farben, Schriften), `elemente` (Bausteine), `hilfe` (Erklaerungen) und `ordner` (Auswahl).

mod analysen;
mod bibliothek;
#[cfg(debug_assertions)]
pub mod bilder;
mod dialoge;
mod dienste;
mod einrichtung;
mod einstellungen;
mod elemente;
mod hilfe;
mod hilfsmodell;
#[cfg(test)]
mod klicktest;
mod liste;
mod llamacpp;
mod modell;
mod ordner;
mod rahmen;
mod stil;

use self::analysen::Analysen;
use self::dialoge::Dialog;
use self::dienste::{Dienst, Dienste};
use self::elemente::*;
use self::llamacpp::LlamaCpp;
use self::ordner::OrdnerWahl;
use crate::fenster::{self, Fenster, Wunsch};
use crate::kern::{Art, Geteilt, Steuerung, Zustand};
use crate::konfig::{self, Einstellungen, Modell, ModellDatei, Profil};
use crate::plan::{self, Messung, Plan};
use crate::vorgang::{Ergebnis, Vorgang};
use crate::{analyse, comfy, hilfsmodelle, litellm, tray};
use eframe::egui;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Hauptreiter im Kopf
#[derive(Debug, Clone, Copy, PartialEq)]
enum Ansicht {
    Modelle,
    Dienst(Dienst),
    Einstellungen,
}

impl Ansicht {
    fn name(self) -> &'static str {
        match self {
            Ansicht::Modelle => "Modelle",
            Ansicht::Dienst(d) => d.name(),
            Ansicht::Einstellungen => "Einstellungen",
        }
    }
}

struct App {
    z: Geteilt,
    kern: Steuerung,
    wuensche: Receiver<Wunsch>,
    einst: Einstellungen,
    ansicht: Ansicht,

    // Modelle und Profile
    daten: ModellDatei,
    gewaehlt: usize,
    /// statt des Modells zeigt das Fenster dieses Hilfsmodell (id)
    hilfsmodell: Option<String>,
    /// ids der Modelle, deren Datei fehlt, und wann zuletzt nachgesehen wurde
    fehlend: Vec<String>,
    fehlend_zeit: Option<Instant>,
    analysen: Analysen,
    messungen: BTreeMap<String, Messung>,
    messungen_zeit: Instant,
    profile: Vec<String>,
    /// mit den ungespeicherten Aenderungen
    profil: Profil,
    profil_gespeichert: Profil,

    // Inhalt der Reiter
    /// Einrichtung statt Modellansicht zeigen
    einrichtung_offen: bool,
    /// gefundene Modelldateien und ob sie angehakt sind
    bibliothek: Option<Vec<(PathBuf, bool)>>,
    startmodelle: Vorgang,
    /// fertig geladenes Startmodell, das noch in die Liste muss
    geladen: Arc<Mutex<Option<(usize, PathBuf)>>>,
    ordner: OrdnerWahl,
    llamacpp: LlamaCpp,
    dienste: Dienste,

    // Fenster
    dialog: Option<Dialog>,
    meldung: Option<(String, Instant)>,
    protokoll_offen: bool,
    beenden: bool,
    /// laeuft nach „Steuerung beenden“: Antwort des Kerns und wann gefragt wurde
    ende: Option<(Receiver<Ergebnis>, Instant)>,
    /// >0: unsichtbar gestartet, nach so vielen Bildern ausblenden
    verstecken_nach: u8,
    /// Fenster liegt noch ausserhalb des Bildschirms (versteckter Start)
    ausserhalb: bool,
    #[cfg(debug_assertions)]
    bilder: Option<bilder::Bilderlauf>,
}

/// Schmaler laesst sich das Fenster nicht ziehen, sonst passen die breitesten Zeilen nicht mehr hinein
const MIN_BREITE: f32 = 1000.0;

/// Oeffnet das Fenster und betreibt es bis zum Programmende
pub fn oeffnen(z: Geteilt, kern: Steuerung, fenster: Fenster, wuensche: Receiver<Wunsch>, versteckt: bool) -> eframe::Result {
    let mut ansicht = egui::ViewportBuilder::default()
        .with_title(konfig::NAME)
        .with_inner_size([1240.0, 820.0])
        .with_min_inner_size([MIN_BREITE, 560.0])
        .with_icon(egui::IconData { rgba: tray::sonne(tray::AKZENT, 64), width: 64, height: 64 })
        .with_visible(!versteckt)
        .with_active(!versteckt);
    if versteckt {
        // eframe zeigt das Fenster nach dem ersten Bild immer; bis die App es ausblendet, liegt es ausserhalb
        ansicht = ansicht.with_position([-32000.0, -32000.0]);
    }
    let optionen = eframe::NativeOptions { viewport: ansicht, ..Default::default() };
    let erzeugen = move |cc: &eframe::CreationContext| {
        fenster.verbinden(cc.egui_ctx.clone());
        App::neu(&cc.egui_ctx, z, kern, wuensche, versteckt)
    };
    eframe::run_native(konfig::NAME, optionen, Box::new(|cc| Ok(Box::new(erzeugen(cc)))))
}

/// Im Hintergrund neu suchen, wenn eines fehlt oder noch nie gesucht wurde
fn hilfsmodelle_pruefen() {
    if hilfsmodelle::bekannte().is_none_or(|alle| alle.iter().any(|m| !m.datei.exists())) {
        std::thread::spawn(hilfsmodelle::neu_suchen);
    }
}

/// ids der Modelle, deren Datei nicht da ist
fn fehlende(modelle: &[Modell]) -> Vec<String> {
    modelle.iter().filter(|m| !m.vorhanden()).map(|m| m.id.clone()).collect()
}

impl App {
    fn neu(ctx: &egui::Context, z: Geteilt, kern: Steuerung, wuensche: Receiver<Wunsch>, versteckt: bool) -> App {
        let einst = konfig::einstellungen_laden();
        stil::schriften_laden(ctx);
        stil::anwenden(ctx, einst.dunkel);
        z.aendern(|z| z.dunkel = einst.dunkel);
        let daten = konfig::modelle_laden();
        let gewaehlt = einst.modell.as_ref().and_then(|id| daten.modelle.iter().position(|m| &m.id == id)).unwrap_or(0);
        let ordner = OrdnerWahl::default();
        let mut app = App {
            einrichtung_offen: daten.modelle.is_empty(),
            llamacpp: LlamaCpp::neu(z.clone(), kern.clone(), ordner.clone()),
            dienste: Dienste::neu(z.clone(), ordner.clone()),
            z,
            kern,
            wuensche,
            einst,
            ansicht: Ansicht::Modelle,
            daten,
            gewaehlt,
            hilfsmodell: None,
            fehlend: Vec::new(),
            fehlend_zeit: None,
            analysen: Analysen::neu(),
            messungen: plan::messungen_laden(),
            messungen_zeit: Instant::now(),
            profile: Vec::new(),
            profil: Profil::default(),
            profil_gespeichert: Profil::default(),
            bibliothek: None,
            startmodelle: Vorgang::default(),
            geladen: Default::default(),
            ordner,
            dialog: None,
            meldung: None,
            protokoll_offen: false,
            beenden: false,
            ende: None,
            verstecken_nach: if versteckt { 3 } else { 0 },
            ausserhalb: versteckt,
            #[cfg(debug_assertions)]
            bilder: None,
        };
        app.modell_waehlen(gewaehlt);
        app
    }

    // ------------------------------------------------------------ Modelle und Profile

    fn modell(&self) -> Option<&Modell> {
        self.daten.modelle.get(self.gewaehlt)
    }

    /// modelle.json, GGUF-Analysen, Messwerte und Profilliste frisch von der Platte lesen.
    /// Ungespeicherte Profilaenderungen bleiben stehen.
    fn neu_einlesen(&mut self) {
        let id = self.modell().map(|m| m.id.clone());
        self.daten = konfig::modelle_laden();
        std::thread::spawn(hilfsmodelle::neu_suchen);
        self.verschobene_nachziehen();
        self.analysen.alle_vergessen();
        self.messungen_lesen();
        let i = id.and_then(|id| self.daten.modelle.iter().position(|m| m.id == id)).unwrap_or(0);
        if self.profil == self.profil_gespeichert {
            self.modell_waehlen(i);
        } else {
            self.gewaehlt = i;
            self.profile = self.modell().map(konfig::profile_liste).unwrap_or_default();
        }
        analyse::faehigkeiten_vergessen();
        litellm::aktualisieren_im_hintergrund(&self.z);
        self.melden("Modelle, Analysen und Messwerte neu eingelesen; LiteLLM-Liste wird erneuert");
    }

    /// Alle paar Sekunden: Sind die Modelldateien noch da? Verschobene bekommen ihren neuen Platz.
    fn dateien_pruefen(&mut self) {
        if self.fehlend_zeit.is_some_and(|t| t.elapsed() < Duration::from_secs(5)) {
            return;
        }
        self.fehlend_zeit = Some(Instant::now());
        hilfsmodelle_pruefen();
        let fehlend = fehlende(&self.daten.modelle);
        if fehlend == self.fehlend {
            return;
        }
        let neu_weg = fehlend.iter().any(|id| !self.fehlend.contains(id));
        self.fehlend = fehlend;
        if neu_weg {
            self.modelldateien_suchen();
        }
    }

    /// Sucht die fehlenden Dateien im Modellordner; wenn sich etwas findet, gilt die Liste sofort neu
    fn modelldateien_suchen(&mut self) {
        let id = self.modell().map(|m| m.id.clone());
        if !self.verschobene_nachziehen() {
            return;
        }
        self.analysen.alle_vergessen();
        self.gewaehlt = id.and_then(|id| self.daten.modelle.iter().position(|m| m.id == id)).unwrap_or(0);
        // das gewaehlte war ein doppelter Eintrag, der jetzt weg ist
        if self.modell().map(|m| &m.id) != self.einst.modell.as_ref() {
            self.modell_waehlen(self.gewaehlt);
        }
        analyse::faehigkeiten_vergessen();
        litellm::aktualisieren_im_hintergrund(&self.z);
    }

    fn verschobene_nachziehen(&mut self) -> bool {
        let umgezogen = konfig::verschobene_nachziehen(&mut self.daten.modelle);
        self.fehlend = fehlende(&self.daten.modelle);
        if umgezogen.is_empty() {
            return false;
        }
        if let Err(e) = konfig::modelle_speichern(&self.daten) {
            self.melden(format!("modelle.json nicht geschrieben: {e}"));
        }
        self.z.log(format!("Dateien verschoben, Einträge angepasst: {}", umgezogen.join(", ")), Art::Ok);
        true
    }

    /// Nimmt Modelle aus der Liste; ihre Dateien, falls es sie noch gibt, bleiben
    fn modelle_entfernen(&mut self, ids: &[String]) {
        self.daten.modelle.retain(|m| !ids.contains(&m.id));
        if let Err(e) = konfig::modelle_speichern(&self.daten) {
            return self.melden(format!("modelle.json nicht geschrieben: {e}"));
        }
        self.fehlend = fehlende(&self.daten.modelle);
        self.z.log(format!("{} Modelle aus der Liste genommen", ids.len()), Art::Info);
        self.modell_waehlen(0);
        litellm::aktualisieren_im_hintergrund(&self.z);
    }

    fn messungen_lesen(&mut self) {
        self.messungen = plan::messungen_laden();
        self.messungen_zeit = Instant::now();
    }

    /// Modell zeigen, mit seinem zuletzt benutzten Profil
    fn modell_waehlen(&mut self, i: usize) {
        self.gewaehlt = i;
        self.hilfsmodell = None;
        let Some(m) = self.daten.modelle.get(i).cloned() else { return };
        self.einstellen(|e| e.modell = Some(m.id.clone()));
        self.profile = konfig::profile_liste(&m);
        let zuletzt = self.einst.profil_je_modell.get(&m.id).filter(|n| self.profile.contains(n));
        let name = zuletzt.unwrap_or(&self.profile[0]).clone();
        self.profil_oeffnen(&m, &name);
    }

    fn profil_oeffnen(&mut self, m: &Modell, name: &str) {
        self.profil = konfig::profil_laden(m, name);
        self.profil_gespeichert = self.profil.clone();
    }

    /// Profil als „zuletzt benutzt“ merken (None = vergessen)
    fn profil_merken(&mut self, modell_id: &str, name: Option<String>) {
        self.einstellen(|e| {
            match name {
                Some(n) => e.profil_je_modell.insert(modell_id.to_string(), n),
                None => e.profil_je_modell.remove(modell_id),
            };
        });
        // OpenCode erfaehrt den Kontext des Profils ueber LiteLLM
        litellm::aktualisieren_im_hintergrund(&self.z);
    }

    /// Speicherplan fuer das gewaehlte Modell mit den Werten im Fenster
    fn plan(&self, z: &Zustand) -> Option<Plan> {
        let m = self.modell()?;
        let a = self.analysen.gelungene(m)?;
        // Es laeuft immer nur ein Modell: was das jetzige belegt, wird beim (Neu-)Start oder Wechsel frei
        let speicher = z.speicher.ohne_modell(z.modell_gpu, z.modell_ram);
        Some(plan::planen(m, a, &self.profil, self.messungen.get(&m.id), &speicher))
    }

    // ------------------------------------------------------------ Einstellungen und Meldungen

    fn einstellen(&mut self, aendern: impl FnOnce(&mut Einstellungen)) {
        self.einst = konfig::einstellungen_aendern(aendern);
    }

    /// Kurze Meldung in der Fusszeile
    fn melden(&mut self, text: impl Into<String>) {
        self.meldung = Some((text.into(), Instant::now()));
    }

    fn dunkel_umschalten(&mut self, ctx: &egui::Context) {
        self.einstellen(|e| e.dunkel = !e.dunkel);
        let dunkel = self.einst.dunkel;
        self.z.aendern(|z| z.dunkel = dunkel);
        stil::anwenden(ctx, dunkel);
    }

    // ------------------------------------------------------------ Fenster

    fn erfuellen(&mut self, wunsch: Wunsch, ctx: &egui::Context) {
        match wunsch {
            Wunsch::Zeigen => {
                if std::mem::take(&mut self.ausserhalb) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(120.0, 60.0)));
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                fenster::zeigen(true);
            }
            Wunsch::DunkelUmschalten => self.dunkel_umschalten(ctx),
            Wunsch::Beenden => {
                self.beenden = true;
                litellm::stoppen();
                comfy::beenden();
                hilfsmodelle::alle_beenden();
                if self.ende.is_none() {
                    // Der Kern beendet seinen llama-server und meldet sich; das Fenster bleibt bis dahin offen
                    // und schliesst in `vorbereiten`, damit die Oberflaeche solange nicht einfriert.
                    self.ende = Some((self.kern.beenden(), Instant::now()));
                }
            }
        }
    }

    /// Nach einem unsichtbaren Start: eframe zeigt das Fenster trotzdem kurz, hier verschwindet es wieder
    fn verstecken(&mut self, ctx: &egui::Context) {
        if self.verstecken_nach == 0 {
            return;
        }
        self.verstecken_nach -= 1;
        if self.verstecken_nach == 0 && !fenster::zeigen(false) {
            self.verstecken_nach = 1; // Fenster noch nicht da: naechstes Bild erneut
        }
        ctx.request_repaint();
    }

    /// Vor jedem Bild, auch bei verborgenem Fenster: was inzwischen angefallen ist
    fn vorbereiten(&mut self, ctx: &egui::Context) {
        self.verstecken(ctx);
        while let Ok(wunsch) = self.wuensche.try_recv() {
            self.erfuellen(wunsch, ctx);
        }
        // nach „Beenden“: Fenster erst schliessen, wenn der Kern den llama-server beendet hat
        let ende_fertig = self.ende.as_ref().is_some_and(|(ende, seit)| match ende.try_recv() {
            Err(std::sync::mpsc::TryRecvError::Empty) => seit.elapsed() > Duration::from_secs(30),
            _ => true,
        });
        if ende_fertig {
            self.ende = None;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        self.startmodell_aufnehmen();
        self.dateien_pruefen();
        // Schliessen heisst: in den Infobereich
        if ctx.input(|i| i.viewport().close_requested()) && !self.beenden {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            fenster::zeigen(false);
        }
        if self.messungen_zeit.elapsed() >= Duration::from_secs(5) {
            self.messungen_lesen();
            self.analysen.fehler_vergessen();
        }
        self.analysen.abholen();
        if let Some(m) = self.daten.modelle.get(self.gewaehlt) {
            self.analysen.anfordern(m);
        }
        self.ordner_uebernehmen();
    }

    fn zeichnen(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        ctx.request_repaint_after(Duration::from_secs(1));
        hilfe::hilfe_setzen(&ctx, self.einst.hilfe);
        let zustand = self.z.lesen();

        let grund = farben(ui).grund;
        let flaeche = |x: i8, y: i8| egui::Frame::new().fill(grund).inner_margin(egui::Margin::symmetric(x, y));
        egui::Panel::top("kopf").frame(flaeche(16, 8)).show(ui, |ui| self.kopf(ui, &zustand));
        egui::Panel::bottom("fuss").frame(flaeche(16, 4)).show(ui, |ui| self.fuss(ui, &zustand));
        if self.ansicht == Ansicht::Modelle && !self.einrichtung_offen {
            let liste = egui::Panel::left("liste").resizable(true).default_size(300.0).size_range(240.0..=420.0);
            liste.show_separator_line(false).frame(flaeche(8, 12)).show(ui, |ui| self.modellliste(ui, &zustand));
        }
        egui::CentralPanel::default().frame(flaeche(16, 12)).show(ui, |ui| match self.ansicht {
            Ansicht::Modelle if self.einrichtung_offen => self.einrichtung(ui),
            Ansicht::Modelle => {
                self.einfuehrung(ui);
                self.llama_fehlt(ui);
                self.neue_modelle_karte(ui);
                self.modellansicht(ui, &zustand);
            }
            Ansicht::Einstellungen => {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    self.einstellungen(ui);
                    ui.add_space(12.0);
                });
            }
            Ansicht::Dienst(d) => {
                self.einfuehrung(ui);
                self.dienste.zeigen(ui, d, &mut self.einst);
            }
        });
        self.dialog_zeigen(&ctx);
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
        self.vorbereiten(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.zeichnen(ui);
    }
}
