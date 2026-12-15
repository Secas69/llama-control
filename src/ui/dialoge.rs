//! Dialogfenster: neues Profil, Profil loeschen, Bibliothek und llama.cpp-Updater.

use super::App;
use super::elemente::AKZENT;
use crate::kern::Befehl;
use crate::konfig::{self, Modell};
use crate::updater;
use eframe::egui::{self, RichText};
use std::path::PathBuf;
use std::sync::mpsc::channel;

#[derive(Default)]
pub struct UpdateZustand {
    pruefe: bool,
    neu: Option<updater::Release>,
    eintraege: Vec<updater::Eintrag>,
    fortschritt: Option<(u64, u64)>,
    zip: Option<PathBuf>,
    meldung: String,
    fertig: bool,
}

impl App {
    pub(super) fn dialoge(&mut self, ctx: &egui::Context) {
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
            if fertig && konfig::profilname_gueltig(&name) {
                if let Some(m) = self.modell().cloned() {
                    self.profil.name = name.trim().to_string();
                    if konfig::profil_speichern(&m, &self.profil).is_ok() {
                        self.profil_gespeichert = self.profil.clone();
                        self.profile = konfig::profile_liste(&m);
                        self.profil_merken(&m.id, Some(self.profil.name.clone()));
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
                    self.profil_merken(&m.id, None);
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
        ui.label(format!("Installiert: {}", lokal.map(|b| format!("b{b}")).unwrap_or_else(|| "unbekannt".into())));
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
                            if von < bis
                                && let Ok(e) = updater::changelog(von, bis)
                            {
                                u2.lock().unwrap().eintraege = e;
                            }
                        }
                        Ok(None) => s.meldung = "Kein passendes Release gefunden.".into(),
                        Err(e) => s.meldung = format!("Fehler: {e}"),
                    }
                });
            }
            let laden_ok = s.neu.as_ref().map(|n| lokal.map(|b| b < n.build).unwrap_or(true)).unwrap_or(false);
            if ui.add_enabled(laden_ok && !s.pruefe && s.zip.is_none(), egui::Button::new("Herunterladen")).clicked()
                && let Some(n) = s.neu.clone()
            {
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
            if ui.add_enabled(s.zip.is_some() && !s.fertig && !s.pruefe, egui::Button::new("Installieren")).clicked()
                && let Some(zip) = s.zip.clone()
            {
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
