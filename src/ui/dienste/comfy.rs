//! Reiter von ComfyUI: Uebersicht und Bildmodelle.

use super::Dienste;
use crate::kern::Geteilt;
use crate::ui::elemente::*;
use crate::ui::ordner::{OrdnerWahl, Zweck};
use crate::{argumente, comfy, litellm};
use eframe::egui::{self, RichText};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

impl Dienste {
    pub(super) fn comfy_kopf(&mut self, ui: &mut egui::Ui, z: &Geteilt) {
        let b = comfy::bilder_laden();
        let eigen = comfy::pid();
        let laeuft = self.comfy_an();
        let stand = match (eigen, laeuft) {
            (Some(p), _) => format!("läuft unter {} · Prozess {p}", b.comfy_url),
            (None, true) => format!("läuft unter {} · außerhalb gestartet", b.comfy_url),
            _ => "gestoppt · startet bei der ersten Bildanfrage von selbst".into(),
        };
        let frei = self.comfy_vorgang.frei();
        self.dienst_kopf(ui, "ComfyUI", if laeuft { Ton::Gut } else { Ton::Aus }, &stand, |d, ui| {
            if !laeuft {
                if hauptknopf(ui, frei, symbol::START, "Starten").clicked() {
                    let z = z.clone();
                    d.comfy_vorgang.starten("ComfyUI startet (bis etwa 1 Minute) …", move |_| {
                        comfy::sicherstellen(&comfy::bilder_laden(), &z).map(|_| "ComfyUI ist bereit.".into())
                    });
                }
                return;
            }
            let hilfe = "Öffnet die Oberfläche von ComfyUI. Dort erzeugst du Bilder und findest Vorlagen samt Download der Modelle.";
            if hauptknopf(ui, true, symbol::CHAT, "Im Browser öffnen").on_hover_text(hilfe).clicked() {
                ui.ctx().open_url(egui::OpenUrl::new_tab(&b.comfy_url));
            }
            if knopf(ui, eigen.is_some(), Some(symbol::STOPP), "Stopp")
                .on_disabled_hover_text("Außerhalb gestartet, bitte dort beenden")
                .clicked()
            {
                comfy::beenden();
            }
            if knopf(ui, frei, None, "Grafikspeicher freigeben").clicked() {
                d.comfy_vorgang.starten("ComfyUI gibt Grafikspeicher frei …", |_| {
                    comfy::freigeben();
                    Ok("Die Modelle in ComfyUI sind entladen.".into())
                });
            }
        });
    }

    pub(super) fn comfy_uebersicht(&mut self, ui: &mut egui::Ui, z: &Geteilt, ordner: &mut OrdnerWahl) {
        let b = comfy::bilder_laden();
        self.comfy_version(ui, z);
        karte(ui, |ui| {
            titel(ui, "So arbeitet ComfyUI mit");
            hinweis(
                ui,
                "Bei einer Bildanfrage entlädt Llama Control das Sprachmodell, startet ComfyUI bei Bedarf und rechnet das Bild. \
                 Vor dem nächsten Sprachmodell gibt ComfyUI seinen Grafikspeicher wieder ab.",
            );
        });
        karte(ui, |ui| {
            titel(ui, "Einrichtung");
            zeile(ui, "Bildmodelle", |ui| {
                ui.label(b.bildmodelle.iter().map(|m| m.name.as_str()).collect::<Vec<_>>().join(", "));
            });
            zeile(ui, "Ordner", |ui| {
                ui.label(RichText::new(&b.comfy_ordner).monospace());
                if knopf(ui, ordner.frei() && self.comfy_vorgang.frei(), Some(symbol::ORDNER), "Ändern").clicked() {
                    ordner.oeffnen(Zweck::ComfyUI);
                }
            });
            zeile(ui, "Modellordner", |ui| {
                ui.label(RichText::new(b.modelle_pfad().display().to_string()).monospace());
            });
        });
    }

    fn comfy_version(&mut self, ui: &mut egui::Ui, z: &Geteilt) {
        let installiert = comfy::version_installiert();
        let neueste = self.comfy_neueste.lock().unwrap().clone();
        let update = self.comfy_update();
        karte(ui, |ui| {
            ui.horizontal(|ui| {
                titel(ui, "Version");
                rechts(ui, |ui| {
                    if symbolknopf(ui, true, symbol::NEU_LADEN, "Neu auf GitHub nachsehen").clicked() {
                        let n = self.comfy_neueste.clone();
                        std::thread::spawn(move || {
                            if let Ok(f) = comfy::neueste_fassung() {
                                *n.lock().unwrap() = Some(f);
                            }
                        });
                    }
                });
            });
            zeile(ui, "Installiert", |ui| {
                ui.label(fett(installiert.clone().unwrap_or_else(|| "unbekannt".into())));
                if update.is_none() && installiert.is_some() && neueste.is_some() {
                    hinweis(ui, "aktuell");
                }
            });
            if let Some(f) = &neueste {
                zeile(ui, "Neueste", |ui| {
                    ui.label(fett(&f.version));
                    hinweis(ui, format!("vom {}", f.datum));
                    ui.hyperlink_to("Neuerungen", &f.seite);
                });
            }
            if let Some(n) = &update {
                ui.add_space(4.0);
                if hauptknopf(ui, self.comfy_vorgang.frei(), symbol::HERUNTERLADEN, &format!("Auf {n} aktualisieren")).clicked() {
                    let z = z.clone();
                    self.comfy_vorgang.starten("ComfyUI wird aktualisiert …", move |v| comfy::aktualisieren(v, &z));
                }
                hinweis(
                    ui,
                    "Benutzt den Updater von ComfyUI. Deine Modelle, Bilder und Erweiterungen bleiben. Einzelne Erweiterungen können \
                     nach einem großen Versionssprung Probleme machen; der alte Stand bleibt als Sicherungszweig erhalten.",
                );
            }
        });
    }

    /// Installieren oder einen Ordner angeben; auch im Schritt der Einrichtung
    pub fn comfy_einrichten(&mut self, ui: &mut egui::Ui, z: &Geteilt, ordner: &mut OrdnerWahl, haupt: bool) {
        if comfy::eingerichtet() {
            let v = comfy::version_installiert().unwrap_or_default();
            hinweis(ui, format!("ComfyUI {v} in {}", comfy::bilder_laden().comfy_ordner));
        } else {
            let frei = self.comfy_vorgang.frei() && ordner.frei();
            let angebot = self.comfy_neueste.lock().unwrap().clone().map_or(String::new(), |f| {
                let groesse = f.paket.map_or("nur für NVIDIA-Karten".into(), |p| format!("{} MB", p.groesse / 1_048_576));
                format!("{}, {groesse}", f.version)
            });
            let w = installzeile(ui, frei, haupt, &self.comfy_ziel.join("ComfyUI_windows_portable"), &angebot);
            if w.installieren {
                let (z, ziel) = (z.clone(), self.comfy_ziel.clone());
                self.bilder.verwerfen();
                self.comfy_dateien = None;
                self.comfy_vorgang.starten("ComfyUI wird vorbereitet …", move |v| {
                    let r = comfy::installieren(&ziel, v)?;
                    litellm::aktualisieren(&z);
                    Ok(r)
                });
            }
            if w.anderer_ordner {
                ordner.oeffnen(Zweck::ComfyUI);
            }
        }
        vorgang_zeile(ui, &self.comfy_vorgang);
    }

    /// Gewaehlter Ordner: vorhandenes ComfyUI benutzen, sonst (wenn noch keins da ist) als Ziel merken
    pub fn comfy_ordner_gewaehlt(&mut self, z: &Geteilt, pfad: PathBuf) {
        match comfy::uebernehmen(&pfad) {
            Ok(m) => {
                self.comfy_vorgang.melden(Ok(m));
                self.bilder.verwerfen();
                self.comfy_dateien = None;
                let z = z.clone();
                std::thread::spawn(move || litellm::aktualisieren(&z));
            }
            Err(e) if comfy::eingerichtet() => self.comfy_vorgang.melden(Err(e)),
            Err(_) => {
                self.comfy_ziel = pfad;
                self.comfy_vorgang.melden(Ok("Dort liegt noch kein ComfyUI, „Installieren“ legt es dort an.".into()));
            }
        }
    }

    /// Reiter „Bildmodelle“ (ComfyUI): Formular mit Dateiauswahl
    pub(super) fn comfy_bildmodelle(&mut self, ui: &mut egui::Ui) {
        let dateien = self.comfy_dateien.get_or_insert_with(|| comfy_dateien(&comfy::bilder_laden())).clone();
        let leer: Vec<String> = Vec::new();
        let liste = |art: &str| dateien.get(art).unwrap_or(&leer);
        let mut weg = None;
        let mut neu_lesen = false;
        let (b, geaendert) = self.bilder.bearbeiten(comfy::bilder_laden);
        let anzahl = b.bildmodelle.len();
        for (i, m) in b.bildmodelle.iter_mut().enumerate() {
            karte(ui, |ui| {
                ui.horizontal(|ui| {
                    titel(ui, if m.name.is_empty() { &m.id } else { &m.name });
                    rechts(ui, |ui| {
                        if symbolknopf(ui, anzahl > 1, symbol::PAPIERKORB, "Bildmodell entfernen").clicked() {
                            weg = Some(i);
                        }
                        neu_lesen |= symbolknopf(ui, true, symbol::NEU_LADEN, "ComfyUI-Ordner neu nach Dateien durchsuchen").clicked();
                    });
                });
                zeile(ui, "Anzeigename", |ui| *geaendert |= textfeld(ui, &mut m.name, 320.0, "").changed());
                zeile(ui, "Name in OpenCode", |ui| {
                    let mut n = litellm::name_bild(m);
                    if textfeld(ui, &mut n, 320.0, "").changed() {
                        m.litellm_name = n;
                        *geaendert = true;
                    }
                });
                zeile(ui, "Kennung", |ui| *geaendert |= textfeld(ui, &mut m.id, 320.0, "").changed());
                ui.add_space(8.0);
                zeile(ui, "Modell", |ui| *geaendert |= datei_wahl(ui, ("unet", i), &mut m.unet, liste("unet"), false));
                zeile(ui, "Text-Encoder", |ui| {
                    *geaendert |= datei_wahl(ui, ("clip", i), &mut m.clip, liste("clip"), false);
                    hinweis(ui, "Typ");
                    *geaendert |= textfeld(ui, &mut m.clip_typ, 90.0, "").changed();
                });
                zeile(ui, "VAE", |ui| *geaendert |= datei_wahl(ui, ("vae", i), &mut m.vae, liste("vae"), false));
                zeile(ui, "LoRA", |ui| {
                    *geaendert |= datei_wahl(ui, ("lora", i), &mut m.lora, liste("loras"), true);
                    if !m.lora.is_empty() {
                        hinweis(ui, "Stärke");
                        ui.spacing_mut().slider_width = 110.0;
                        *geaendert |= ui.add(egui::Slider::new(&mut m.lora_staerke, 0.0..=1.5).step_by(0.05)).changed();
                    }
                });
                zeile(ui, "Vor jeden Prompt", |ui| {
                    let breite = ui.available_width().min(560.0);
                    *geaendert |= textfeld(ui, &mut m.vorspann, breite, "z. B. das Auslösewort des LoRA").changed();
                });
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(16.0, 12.0);
                    *geaendert |= zahl_feld(ui, "Breite", &mut m.breite, 256, 2048, 16.0).changed();
                    *geaendert |= zahl_feld(ui, "Höhe", &mut m.hoehe, 256, 2048, 16.0).changed();
                    *geaendert |= zahl_feld(ui, "Schritte", &mut m.schritte, 1, 100, 0.2).changed();
                    *geaendert |= zahl_feld(ui, "CFG", &mut m.cfg, 0.0, 20.0, 0.1).changed();
                    for (name, wert) in [("Sampler", &mut m.sampler), ("Scheduler", &mut m.scheduler)] {
                        *geaendert |= feldblock(ui, name, |ui, breite| textfeld(ui, wert, breite, "").changed());
                    }
                });
            });
        }
        if let Some(i) = weg {
            b.bildmodelle.remove(i);
            *geaendert = true;
        }
        if knopf(ui, true, Some(symbol::PLUS), "Bildmodell hinzufügen").clicked() {
            let mut neu = b.bildmodelle.first().cloned().unwrap_or_default();
            neu.id = format!("{}-neu", if neu.id.is_empty() { "bild" } else { &neu.id });
            neu.name = String::new();
            neu.litellm_name = String::new();
            b.bildmodelle.push(neu);
            *geaendert = true;
        }
        if neu_lesen {
            self.comfy_dateien = None;
        }
    }
}

impl Dienste {
    /// Reiter „Startoptionen“: die haeufigen als Schalter, alle uebrigen als Text
    pub(super) fn comfy_startoptionen(&mut self, ui: &mut egui::Ui, ordner: &mut OrdnerWahl) {
        let laeuft = self.comfy_an();
        let (b, geaendert) = self.bilder.bearbeiten(comfy::bilder_laden);
        if laeuft {
            hinweis(ui, "ComfyUI läuft gerade. Änderungen gelten ab dem nächsten Start.");
        }
        karte(ui, |ui| {
            titel_einfach(ui, "Ordner und Adresse");
            zeile(ui, "Modellordner", |ui| {
                ui.label(RichText::new(b.modelle_pfad().display().to_string()).monospace());
                if knopf(ui, ordner.frei(), Some(symbol::ORDNER), "Ändern").clicked() {
                    ordner.oeffnen(Zweck::ComfyModelle);
                }
                if !b.modell_ordner.is_empty() && knopf(ui, true, None, "Standard").clicked() {
                    b.modell_ordner.clear();
                    self.comfy_dateien = None;
                    *geaendert = true;
                }
            });
            if !b.modelle_pfad().is_dir() {
                meldung(ui, Ton::Fehler, "Diesen Ordner gibt es nicht.");
            }
            zeile(ui, "Adresse", |ui| *geaendert |= textfeld(ui, &mut b.comfy_url, 420.0, "http://127.0.0.1:8188").changed());
        });
        karte(ui, |ui| {
            titel_einfach(ui, "Speicher und Anzeige");
            let a = &mut b.comfy_argumente;
            zeile(ui, "Grafikspeicher", |ui| {
                const ARTEN: [(&str, &str); 4] =
                    [("", "Automatisch"), ("--highvram", "Modelle behalten"), ("--novram", "Minimal"), ("--cpu", "Nur Prozessor")];
                let alt =
                    ["--highvram", "--novram", "--cpu", "--lowvram", "--gpu-only"].into_iter().find(|n| argumente::hat(a, n)).unwrap_or("");
                let mut neu = alt;
                segmente(ui, &mut neu, &ARTEN);
                if neu != alt {
                    argumente::schalten(a, alt, false);
                    if !neu.is_empty() {
                        argumente::schalten(a, neu, true);
                    }
                    *geaendert = true;
                }
            });
            zeile(ui, "Für andere freihalten", |ui| {
                let mut gb: f32 = argumente::wert(a, "--reserve-vram").and_then(|w| w.parse().ok()).unwrap_or(0.0);
                zahl_stil(ui);
                let feld = egui::DragValue::new(&mut gb).range(0.0..=64.0).speed(0.1).max_decimals(1).suffix(" GB");
                if ui.add_sized([122.0, 32.0], feld).changed() {
                    let text = format!("{}", (gb * 10.0).round() / 10.0);
                    argumente::wert_setzen(a, "--reserve-vram", (gb > 0.0).then_some(text.as_str()));
                    *geaendert = true;
                }
                hinweis(ui, if gb > 0.0 { "bleiben für Spiele und Windows frei" } else { "0 = ComfyUI entscheidet" });
            });
            zeile(ui, "Arbeitsspeicher schonen", |ui| {
                let mut an = argumente::hat(a, "--disable-pinned-memory");
                if schalter(ui, &mut an, "Modelle nicht fest im RAM verankern").changed() {
                    argumente::schalten(a, "--disable-pinned-memory", an);
                    *geaendert = true;
                }
            });
            zeile(ui, "Vorschau", |ui| {
                let mut an = argumente::wert(a, "--preview-method").is_some_and(|w| w != "none");
                if schalter(ui, &mut an, "Bild schon beim Rechnen zeigen").changed() {
                    argumente::wert_setzen(a, "--preview-method", an.then_some("auto"));
                    *geaendert = true;
                }
            });
        });
        karte(ui, |ui| {
            ui.horizontal(|ui| {
                titel(ui, "Alle Optionen");
                rechts(ui, |ui| {
                    if b.comfy_argumente != comfy::argumente_vorgabe() && knopf(ui, true, None, "Zurücksetzen").clicked() {
                        b.comfy_argumente = comfy::argumente_vorgabe();
                        *geaendert = true;
                    }
                });
            });
            *geaendert |= argumentfeld(ui, "comfy_argumente", &mut b.comfy_argumente);
            ui.add_space(4.0);
            hinweis(ui, "So wird ComfyUI gestartet:");
            let befehl = format!("python_embeded\\python.exe {}", argumente::text(&b.startargumente()));
            ui.add(egui::Label::new(RichText::new(befehl).monospace()).wrap());
            ui.hyperlink_to("Liste aller Optionen", "https://docs.comfy.org/development/comfyui-server/startup-flags");
        });
    }

    /// Gewaehlter Modellordner; gilt nach „Speichern“
    pub fn comfy_modelle_gewaehlt(&mut self, pfad: &Path) {
        let (b, geaendert) = self.bilder.bearbeiten(comfy::bilder_laden);
        b.modell_ordner = pfad.to_string_lossy().into_owned();
        *geaendert = true;
        self.comfy_dateien = None;
    }
}

/// Dateien in den ComfyUI-Modellordnern (eigener Ordner und extra_model_paths.yaml)
fn comfy_dateien(b: &comfy::BildEinstellungen) -> BTreeMap<&'static str, Vec<String>> {
    let comfy = PathBuf::from(&b.comfy_ordner).join("ComfyUI");
    let mut basen = vec![b.modelle_pfad()];
    if let Ok(t) = std::fs::read_to_string(comfy.join("extra_model_paths.yaml")) {
        basen.extend(t.lines().filter_map(|z| z.trim().strip_prefix("base_path:")).map(|p| PathBuf::from(p.trim().trim_matches('"'))));
    }
    let gruppen: [(&'static str, &[&str]); 4] =
        [("unet", &["unet", "diffusion_models"]), ("clip", &["clip", "text_encoders"]), ("vae", &["vae"]), ("loras", &["loras"])];
    let mut aus = BTreeMap::new();
    for (name, ordner) in gruppen {
        let mut liste: Vec<String> = basen.iter().flat_map(|b| ordner.iter().flat_map(|o| modelldateien(&b.join(o)))).collect();
        liste.sort_by_key(|s| s.to_lowercase());
        liste.dedup();
        aus.insert(name, liste);
    }
    aus
}

/// Modelldateien unter einem Ordner, relativ mit „\“ wie ComfyUI sie nennt
fn modelldateien(o: &Path) -> Vec<String> {
    let mut aus = Vec::new();
    let mut stapel = vec![o.to_path_buf()];
    while let Some(d) = stapel.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                stapel.push(p);
            } else if let Some(x) = p.extension().and_then(|x| x.to_str())
                && ["safetensors", "gguf", "ckpt", "pt", "pth", "sft"].contains(&x.to_lowercase().as_str())
                && let Ok(r) = p.strip_prefix(o)
            {
                aus.push(r.to_string_lossy().into_owned());
            }
        }
    }
    aus
}

fn datei_wahl(ui: &mut egui::Ui, id: (&str, usize), wert: &mut String, liste: &[String], leer_erlaubt: bool) -> bool {
    const KEINS: &str = "keins";
    let mut geaendert = false;
    egui::ComboBox::from_id_salt(id).selected_text(if wert.is_empty() { KEINS } else { wert.as_str() }).width(420.0).truncate().show_ui(
        ui,
        |ui| {
            if leer_erlaubt {
                geaendert |= ui.selectable_value(wert, String::new(), KEINS).changed();
            }
            for f in liste {
                geaendert |= ui.selectable_value(wert, f.clone(), f).changed();
            }
        },
    );
    if !wert.is_empty() && !liste.contains(wert) {
        meldung(ui, Ton::Fehler, "Datei nicht gefunden");
    }
    geaendert
}
