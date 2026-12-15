//! Ansicht der Dienste: gemeinsamer Rahmen mit Reitern, Protokoll, Entwuerfen und Hintergrundarbeit.
//! Die Reiter selbst stehen in `litellm` und `comfy`.

mod comfy;
mod litellm;
mod verbrauch;

use super::elemente::*;
use super::llamacpp::{PRUEFEN_ALLE, PRUEFEN_NACH_FEHLER};
use super::ordner::OrdnerWahl;
use crate::kern::{Art, Geteilt};
use crate::konfig::{self, Einstellungen};
use crate::litellm::{AnbieterDatei, Version};
use crate::vorgang::Vorgang;
use crate::{comfy as bilddienst, litellm as proxy, system};
use eframe::egui;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Dienst {
    LiteLLM,
    ComfyUI,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Reiter {
    Uebersicht,
    Modelle,
    Verbrauch,
    Anbieter,
    Schluessel,
    Bildmodelle,
    Startoptionen,
    Protokoll,
    Konfiguration,
}

impl Dienst {
    fn reiter(self) -> &'static [Reiter] {
        match self {
            Dienst::LiteLLM => &[
                Reiter::Uebersicht,
                Reiter::Modelle,
                Reiter::Verbrauch,
                Reiter::Anbieter,
                Reiter::Schluessel,
                Reiter::Protokoll,
                Reiter::Konfiguration,
            ],
            Dienst::ComfyUI => &[Reiter::Uebersicht, Reiter::Bildmodelle, Reiter::Startoptionen, Reiter::Protokoll],
        }
    }
}

impl Reiter {
    fn name(self) -> &'static str {
        match self {
            Reiter::Uebersicht => "Übersicht",
            Reiter::Modelle => "Modelle",
            Reiter::Verbrauch => "Verbrauch",
            Reiter::Anbieter => "Anbieter",
            Reiter::Schluessel => "Schlüssel",
            Reiter::Bildmodelle => "Bildmodelle",
            Reiter::Startoptionen => "Startoptionen",
            Reiter::Protokoll => "Protokoll",
            Reiter::Konfiguration => "config.yaml",
        }
    }
}

/// Eine Datei, die in einem Formular bearbeitet wird, bis sie gespeichert oder verworfen ist
struct Entwurf<T> {
    wert: Option<T>,
    geaendert: bool,
}

impl<T> Entwurf<T> {
    const fn neu() -> Entwurf<T> {
        Entwurf { wert: None, geaendert: false }
    }

    /// Wert zum Bearbeiten (beim ersten Mal geladen) und der Merker „geaendert“
    fn bearbeiten(&mut self, laden: impl FnOnce() -> T) -> (&mut T, &mut bool) {
        (self.wert.get_or_insert_with(laden), &mut self.geaendert)
    }

    /// Der Wert, wenn es etwas zu speichern gibt
    fn zu_speichern(&self) -> Option<&T> {
        self.wert.as_ref().filter(|_| self.geaendert)
    }

    fn verwerfen(&mut self) {
        *self = Entwurf::neu();
    }
}

type Versionen = Option<Result<Vec<Version>, String>>;

/// Antwort der letzten ComfyUI-Pruefung
struct Erreichbar {
    zuletzt: Option<Instant>,
    ja: bool,
    prueft: bool,
}

pub struct Dienste {
    reiter: Reiter,
    installiert: Arc<Mutex<Option<String>>>,
    versionen: Arc<Mutex<Versionen>>,
    wahl_version: String,
    /// Zeitraum im Reiter „Verbrauch“
    verbrauch_tage: i64,
    /// Arbeit an LiteLLM und an ComfyUI; beides geht gleichzeitig
    litellm_vorgang: Vorgang,
    comfy_vorgang: Vorgang,
    comfy_neueste: Arc<Mutex<Option<bilddienst::Fassung>>>,
    /// dorthin wuerde ComfyUI installiert
    comfy_ziel: std::path::PathBuf,
    /// Protokoll: Lesezeit, Datei und Text
    log: Option<(Instant, std::path::PathBuf, String)>,
    modelle: Entwurf<konfig::ModellDatei>,
    anbieter: Entwurf<AnbieterDatei>,
    bilder: Entwurf<bilddienst::BildEinstellungen>,
    env: Entwurf<Vec<(String, String)>>,
    /// Nummern der Schluessel, deren Wert offen zu sehen ist
    env_zeigen: Vec<usize>,
    neu_index: Option<usize>,
    comfy_dateien: Option<BTreeMap<&'static str, Vec<String>>>,
    /// im Hintergrund geprueft, damit das Fenster nicht haengt
    comfy_erreichbar: Arc<Mutex<Erreichbar>>,
}

impl Dienste {
    pub fn neu(z: &Geteilt) -> Dienste {
        let installiert = Arc::new(Mutex::new(None));
        let versionen: Arc<Mutex<Versionen>> = Default::default();
        {
            // beim Start und danach einmal am Tag nach einer neuen LiteLLM-Version sehen
            let (installiert, versionen, z) = (installiert.clone(), versionen.clone(), z.clone());
            std::thread::spawn(move || {
                let v = proxy::version_installiert();
                if v.is_none() {
                    return; // LiteLLM ist nicht eingerichtet
                }
                *installiert.lock().unwrap() = v;
                let mut gemeldet = None;
                loop {
                    let liste = proxy::versionen();
                    let pause = if liste.is_ok() { PRUEFEN_ALLE } else { PRUEFEN_NACH_FEHLER };
                    // eine schon geholte Liste bleibt stehen, wenn PyPI gerade nicht antwortet
                    if liste.is_ok() || versionen.lock().unwrap().is_none() {
                        *versionen.lock().unwrap() = Some(liste);
                    }
                    let neu = update(&installiert, &versionen);
                    if let Some(n) = neu.as_ref().filter(|_| neu != gemeldet) {
                        z.lock().unwrap().log(format!("Neue LiteLLM-Version {n} verfügbar (Reiter LiteLLM)"), Art::Info);
                    }
                    gemeldet = neu;
                    std::thread::sleep(pause);
                }
            });
        }
        let comfy_neueste: Arc<Mutex<Option<bilddienst::Fassung>>> = Default::default();
        {
            let (neueste, z) = (comfy_neueste.clone(), z.clone());
            std::thread::spawn(move || {
                loop {
                    let f = bilddienst::neueste_fassung();
                    let pause = if f.is_ok() { PRUEFEN_ALLE } else { PRUEFEN_NACH_FEHLER };
                    if let Ok(f) = f {
                        let alt = neueste.lock().unwrap().replace(f.clone());
                        let neu = bilddienst::version_installiert().is_some_and(|v| proxy::ist_neuer(&f.version, &v));
                        if neu && alt.is_none_or(|a| a.version != f.version) {
                            z.lock().unwrap().log(format!("Neue ComfyUI-Version {} verfügbar (Reiter ComfyUI)", f.version), Art::Info);
                        }
                    }
                    std::thread::sleep(pause);
                }
            });
        }
        Dienste {
            reiter: Reiter::Uebersicht,
            installiert,
            versionen,
            wahl_version: String::new(),
            verbrauch_tage: 30,
            litellm_vorgang: Default::default(),
            comfy_vorgang: Default::default(),
            comfy_neueste,
            comfy_ziel: konfig::daten_ordner(),
            log: None,
            modelle: Entwurf::neu(),
            anbieter: Entwurf::neu(),
            bilder: Entwurf::neu(),
            env: Entwurf::neu(),
            env_zeigen: Vec::new(),
            neu_index: None,
            comfy_dateien: None,
            comfy_erreichbar: Arc::new(Mutex::new(Erreichbar { zuletzt: None, ja: false, prueft: false })),
        }
    }

    /// Empfohlene LiteLLM-Version, wenn sie neuer ist als die installierte
    pub fn litellm_update(&self) -> Option<String> {
        update(&self.installiert, &self.versionen)
    }

    /// Neuere ComfyUI-Version als die installierte
    pub fn comfy_update(&self) -> Option<String> {
        let neueste = self.comfy_neueste.lock().unwrap().as_ref()?.version.clone();
        proxy::ist_neuer(&neueste, &bilddienst::version_installiert()?).then_some(neueste)
    }

    #[cfg(debug_assertions)]
    pub fn reiter_waehlen(&mut self, ansicht: super::Ansicht, nr: usize) {
        if let super::Ansicht::Dienst(d) = ansicht {
            self.reiter = d.reiter()[nr];
        }
    }

    pub fn zeigen(&mut self, ui: &mut egui::Ui, dienst: Dienst, z: &Geteilt, einst: &mut Einstellungen, ordner: &mut OrdnerWahl) {
        if !self.eingerichtet(ui, dienst, z, ordner) {
            return;
        }
        let reiter = dienst.reiter();
        if !reiter.contains(&self.reiter) {
            self.reiter = Reiter::Uebersicht;
        }
        match dienst {
            Dienst::LiteLLM => self.litellm_kopf(ui, z, einst),
            Dienst::ComfyUI => {
                self.comfy_kopf(ui, z);
                // Speichern der Bildmodelle startet LiteLLM neu
                vorgang_zeile(ui, &self.litellm_vorgang);
            }
        }
        self.reiterzeile(ui, reiter, z);
        // der Kopf bleibt stehen, nur der Inhalt scrollt
        egui::ScrollArea::vertical().id_salt(("dienst", self.reiter.name())).auto_shrink([false, false]).show(ui, |ui| {
            match (self.reiter, dienst) {
                (Reiter::Uebersicht, Dienst::LiteLLM) => self.litellm_uebersicht(ui, z, einst),
                (Reiter::Uebersicht, Dienst::ComfyUI) => self.comfy_uebersicht(ui, z, ordner),
                (Reiter::Protokoll, Dienst::LiteLLM) => self.protokoll(ui, &proxy::log_pfad()),
                (Reiter::Protokoll, Dienst::ComfyUI) => self.protokoll(ui, &bilddienst::log_pfad()),
                (Reiter::Modelle, _) => self.litellm_modelle(ui),
                (Reiter::Verbrauch, _) => self.litellm_verbrauch(ui),
                (Reiter::Anbieter, _) => self.litellm_anbieter(ui),
                (Reiter::Schluessel, _) => self.litellm_schluessel(ui),
                (Reiter::Bildmodelle, _) => self.comfy_bildmodelle(ui),
                (Reiter::Startoptionen, _) => self.comfy_startoptionen(ui, ordner),
                (Reiter::Konfiguration, _) => {
                    hinweis(ui, "Von Llama Control erzeugt, nur zum Lesen. Ändern geht über „Modelle“, „Anbieter“ und „Schlüssel“.");
                    nur_lesen(ui, std::fs::read_to_string(proxy::config_pfad()).unwrap_or_default(), false);
                }
            }
            ui.add_space(12.0);
        });
    }

    /// Fehlt der Dienst noch, erscheint statt der Reiter die Installation
    fn eingerichtet(&mut self, ui: &mut egui::Ui, dienst: Dienst, z: &Geteilt, ordner: &mut OrdnerWahl) -> bool {
        let (da, name, text) = match dienst {
            Dienst::LiteLLM => {
                (proxy::eingerichtet(), "LiteLLM", "Eine gemeinsame Adresse für lokale und Cloud-Modelle, etwa für OpenCode.")
            }
            // ein laufendes ComfyUI woanders ist auch recht
            Dienst::ComfyUI => {
                (bilddienst::eingerichtet() || self.comfy_an(), "ComfyUI", "Erzeugt Bilder, auf Anfrage auch für andere Programme.")
            }
        };
        if da {
            return true;
        }
        ui.horizontal(|ui| {
            ui.heading(name);
            hinweis(ui, "nicht installiert");
        });
        ui.add_space(8.0);
        karte(ui, |ui| {
            hinweis(ui, text);
            match dienst {
                Dienst::LiteLLM => self.litellm_einrichten(ui, z, ordner, true),
                Dienst::ComfyUI => self.comfy_einrichten(ui, z, ordner, true),
            }
        });
        false
    }

    /// Name und Zustand links, Aktionen rechts; darunter Fortschritt oder Ergebnis der letzten Aktion
    fn dienst_kopf(&mut self, ui: &mut egui::Ui, name: &str, ton: Ton, stand: &str, aktionen: impl FnOnce(&mut Self, &mut egui::Ui)) {
        ui.horizontal(|ui| {
            ui.set_min_height(36.0);
            ui.heading(name);
            ui.add_space(4.0);
            punkt(ui, ton);
            hinweis(ui, stand);
            rechts(ui, |ui| aktionen(self, ui));
        });
        vorgang_zeile(ui, if name == "ComfyUI" { &self.comfy_vorgang } else { &self.litellm_vorgang });
    }

    /// Unterreiter; rechts daneben „Speichern“, sobald etwas geaendert ist
    fn reiterzeile(&mut self, ui: &mut egui::Ui, reiter: &[Reiter], z: &Geteilt) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 24.0;
            for r in reiter {
                if unterreiter(ui, self.reiter == *r, r.name()).clicked() {
                    self.reiter = *r;
                }
            }
            let schluessel = self.reiter == Reiter::Schluessel;
            let geaendert =
                if schluessel { self.env.geaendert } else { self.modelle.geaendert || self.anbieter.geaendert || self.bilder.geaendert };
            if !geaendert {
                return;
            }
            ui.spacing_mut().item_spacing.x = 8.0;
            rechts(ui, |ui| {
                if hauptknopf(ui, self.litellm_vorgang.frei(), symbol::SPEICHERN, "Speichern")
                    .on_hover_text("LiteLLM startet neu, wenn sich dort etwas ändert")
                    .clicked()
                {
                    if schluessel {
                        self.schluessel_speichern(z);
                    } else {
                        // Bildmodelle und Startoptionen: LiteLLM nur neu starten, wenn sich dort etwas aendert
                        let nur_bilder = !self.modelle.geaendert && !self.anbieter.geaendert;
                        match self.entwuerfe_schreiben() {
                            Ok(()) if nur_bilder => self.hintergrund("Wird gespeichert …", z, |z| {
                                proxy::aktualisieren(z);
                                Ok("Gespeichert. Startoptionen gelten ab dem nächsten Start von ComfyUI.".into())
                            }),
                            Ok(()) => self.uebernehmen(z, "Gespeichert"),
                            Err(e) => self.melden(Err(format!("Nicht gespeichert: {e}"))),
                        }
                    }
                }
                if knopf(ui, true, None, "Verwerfen").clicked() {
                    if schluessel {
                        self.schluessel_verwerfen();
                    } else {
                        self.modelle.verwerfen();
                        self.anbieter.verwerfen();
                        self.bilder.verwerfen();
                    }
                }
                hinweis(ui, "nicht gespeichert");
                punkt(ui, Ton::Warnung);
            });
        });
        ui.add_space(8.0);
    }

    fn protokoll(&mut self, ui: &mut egui::Ui, pfad: &Path) {
        if !self.log.as_ref().is_some_and(|(seit, p, _)| p == pfad && seit.elapsed().as_secs() < 2) {
            self.log = Some((Instant::now(), pfad.to_path_buf(), system::datei_ende(pfad, 400)));
        }
        ui.horizontal(|ui| {
            hinweis(ui, pfad.display().to_string());
            rechts(ui, |ui| {
                if knopf(ui, true, None, "Im Editor öffnen").clicked() {
                    system::im_editor(pfad);
                }
            });
        });
        nur_lesen(ui, self.log.as_ref().map(|l| l.2.clone()).unwrap_or_default(), true);
    }

    /// Schreibt jede geaenderte Datei; was geschrieben ist, gilt nicht mehr als Entwurf
    fn entwuerfe_schreiben(&mut self) -> Result<(), String> {
        if let Some(d) = self.modelle.zu_speichern() {
            // nur die LiteLLM-Felder uebernehmen; das Fenster kann modelle.json inzwischen geaendert haben
            let mut frisch = konfig::modelle_laden();
            for m in frisch.modelle.iter_mut() {
                if let Some(b) = d.modelle.iter().find(|x| x.id == m.id) {
                    let vorgabe = proxy::name_lokal(&konfig::Modell { litellm_name: None, ..b.clone() });
                    m.litellm = b.litellm;
                    m.litellm_name = b.litellm_name.clone().filter(|n| *n != vorgabe);
                    m.werkzeuge = b.werkzeuge;
                    m.denken = b.denken;
                }
            }
            konfig::modelle_speichern(&frisch).map_err(|e| format!("modelle.json: {e}"))?;
        }
        self.modelle.verwerfen();
        if let Some(d) = self.anbieter.zu_speichern() {
            proxy::anbieter_speichern(d).map_err(|e| format!("anbieter.json: {e}"))?;
        }
        self.anbieter.verwerfen();
        if let Some(b) = self.bilder.zu_speichern() {
            bilddienst::bilder_speichern(b).map_err(|e| format!("bilder.json: {e}"))?;
        }
        self.bilder.verwerfen();
        Ok(())
    }

    /// Konfiguration neu schreiben und LiteLLM neu starten (im Hintergrund)
    fn uebernehmen(&mut self, z: &Geteilt, was: &'static str) {
        self.hintergrund("LiteLLM wird neu konfiguriert …", z, move |z| {
            proxy::neu_starten(z);
            Ok(format!("{was}; LiteLLM neu gestartet."))
        });
    }

    fn melden(&self, e: Result<String, String>) {
        self.litellm_vorgang.melden(e);
    }

    /// Laeuft ComfyUI (auch ausserhalb gestartet)? Fragt alle 3 s im Hintergrund nach.
    pub fn comfy_an(&self) -> bool {
        let mut c = self.comfy_erreichbar.lock().unwrap();
        if !c.prueft && c.zuletzt.is_none_or(|t| t.elapsed() >= Duration::from_secs(3)) {
            c.prueft = true;
            let ziel = self.comfy_erreichbar.clone();
            std::thread::spawn(move || {
                let ja = bilddienst::erreichbar(&bilddienst::bilder_laden().comfy_url);
                *ziel.lock().unwrap() = Erreichbar { zuletzt: Some(Instant::now()), ja, prueft: false };
            });
        }
        bilddienst::pid().is_some() || c.ja
    }

    /// Arbeit an LiteLLM ausserhalb des Fensters; Text und Ergebnis stehen solange unter dem Kopf
    fn hintergrund(&self, text: &str, z: &Geteilt, f: impl FnOnce(&Geteilt) -> Result<String, String> + Send + 'static) {
        let z = z.clone();
        self.litellm_vorgang.starten(text, move |_| f(&z));
    }
}

fn update(installiert: &Mutex<Option<String>>, versionen: &Mutex<Versionen>) -> Option<String> {
    let jetzt = installiert.lock().unwrap().clone()?;
    let versionen = versionen.lock().unwrap();
    let v = proxy::empfohlen(versionen.as_ref()?.as_ref().ok()?)?;
    proxy::ist_neuer(&v.nummer, &jetzt).then(|| v.nummer.clone())
}

/// Langer Text zum Lesen und Markieren
fn nur_lesen(ui: &mut egui::Ui, mut text: String, ans_ende: bool) {
    let hoehe = (ui.ctx().content_rect().height() - 290.0).max(200.0);
    egui::ScrollArea::vertical().id_salt("nur_lesen").max_height(hoehe).stick_to_bottom(ans_ende).show(ui, |ui| {
        ui.add(egui::TextEdit::multiline(&mut text).code_editor().interactive(false).desired_width(f32::INFINITY));
    });
}
