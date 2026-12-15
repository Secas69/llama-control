//! Reiter von ComfyUI: Uebersicht und Bildmodelle.

use super::Dienste;
use crate::kern::Geteilt;
use crate::ui::elemente::*;
use crate::{comfy, litellm};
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
        let frei = self.frei();
        self.dienst_kopf(ui, "ComfyUI", if laeuft { Ton::Gut } else { Ton::Aus }, &stand, |d, ui| {
            if !laeuft {
                if hauptknopf(ui, frei, symbol::START, "Starten").clicked() {
                    d.hintergrund("ComfyUI startet (bis etwa 1 Minute) …", z, |z| {
                        comfy::sicherstellen(&comfy::bilder_laden(), z).map(|_| "ComfyUI ist bereit.".into())
                    });
                }
                return;
            }
            if knopf(ui, eigen.is_some(), Some(symbol::STOPP), "Stopp")
                .on_disabled_hover_text("Außerhalb gestartet, bitte dort beenden")
                .clicked()
            {
                comfy::beenden();
            }
            if knopf(ui, frei, None, "Grafikspeicher freigeben").clicked() {
                d.hintergrund("ComfyUI gibt Grafikspeicher frei …", z, |_| {
                    comfy::freigeben();
                    Ok("Die Modelle in ComfyUI sind entladen.".into())
                });
            }
        });
    }

    pub(super) fn comfy_uebersicht(&mut self, ui: &mut egui::Ui) {
        let b = comfy::bilder_laden();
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
            });
            zeile(ui, "Startoptionen", |ui| {
                ui.add(egui::Label::new(RichText::new(b.comfy_argumente.join(" ")).monospace()).wrap());
            });
        });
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
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 4.0;
                            hinweis(ui, name);
                            *geaendert |= textfeld(ui, wert, 118.0, "").changed();
                        });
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
        ui.add_space(8.0);
        let ordner = b.comfy_ordner.clone();
        klappkarte(ui, "ComfyUI-Einrichtung", &ordner, false, |ui| {
            zeile(ui, "Adresse", |ui| *geaendert |= textfeld(ui, &mut b.comfy_url, 420.0, "http://127.0.0.1:8188").changed());
            zeile(ui, "Ordner (portable)", |ui| {
                *geaendert |= textfeld(ui, &mut b.comfy_ordner, 420.0, "leer = nicht selbst starten").changed();
            });
            zeile(ui, "Startoptionen", |ui| {
                let mut text = b.comfy_argumente.join(" ");
                let breite = ui.available_width();
                if textfeld(ui, &mut text, breite, "").changed() {
                    b.comfy_argumente = text.split_whitespace().map(str::to_string).collect();
                    *geaendert = true;
                }
            });
        });
        if neu_lesen {
            self.comfy_dateien = None;
        }
    }
}

/// Dateien in den ComfyUI-Modellordnern (eigener Ordner und extra_model_paths.yaml)
fn comfy_dateien(b: &comfy::BildEinstellungen) -> BTreeMap<&'static str, Vec<String>> {
    let comfy = PathBuf::from(&b.comfy_ordner).join("ComfyUI");
    let mut basen = vec![comfy.join("models")];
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
