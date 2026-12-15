//! Reiter von ComfyUI: Uebersicht und Bildmodelle.

use super::Dienste;
use crate::kern::Geteilt;
use crate::ui::elemente::*;
use crate::{comfy, litellm};
use eframe::egui::{self, Color32, RichText};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

impl Dienste {
    pub(super) fn comfy_kopf(&mut self, ui: &mut egui::Ui, z: &Geteilt) {
        let b = comfy::bilder_laden();
        let eigen = comfy::pid();
        let laeuft = self.comfy_an();
        ui.horizontal(|ui| {
            ui.heading(RichText::new("ComfyUI").strong());
            punkt(ui, if laeuft { GRUEN } else { Color32::GRAY });
            ui.label(match (eigen, laeuft) {
                (Some(p), _) => format!("läuft · {} · von Llama Control gestartet, PID {p}", b.comfy_url),
                (None, true) => format!("läuft · {} · außerhalb gestartet", b.comfy_url),
                _ => "gestoppt (startet bei der ersten Bildanfrage von selbst)".into(),
            });
        });
        ui.horizontal(|ui| {
            let frei = self.frei();
            if ui.add_enabled(!laeuft && frei, egui::Button::new("Starten")).clicked() {
                self.hintergrund("ComfyUI startet (bis ~1 Minute) …", z, |z| {
                    comfy::sicherstellen(&comfy::bilder_laden(), z).map(|_| "ComfyUI bereit.".into())
                });
            }
            if ui
                .add_enabled(eigen.is_some(), egui::Button::new("Beenden"))
                .on_hover_text("Nur ein von Llama Control gestartetes ComfyUI")
                .clicked()
            {
                comfy::beenden();
            }
            if ui.add_enabled(laeuft && frei, egui::Button::new("Grafikspeicher freigeben")).clicked() {
                self.hintergrund("ComfyUI gibt Grafikspeicher frei …", z, |_| {
                    comfy::freigeben();
                    Ok("Modelle in ComfyUI entladen.".into())
                });
            }
        });
    }

    pub(super) fn comfy_uebersicht(&mut self, ui: &mut egui::Ui) {
        let b = comfy::bilder_laden();
        egui::Grid::new("comfy").num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
            ui.label("Ordner");
            ui.label(RichText::new(&b.comfy_ordner).monospace());
            ui.end_row();
            ui.label("Start");
            ui.label(RichText::new(format!("python_embeded\\python.exe {}", b.comfy_argumente.join(" "))).monospace().small());
            ui.end_row();
            ui.label("Bildmodelle");
            ui.label(b.bildmodelle.iter().map(|m| m.id.clone()).collect::<Vec<_>>().join(", "));
            ui.end_row();
        });
        ui.add_space(6.0);
        hinweis(
            ui,
            "Bei einer Bildanfrage entlädt die Weiche das Sprachmodell, startet ComfyUI bei Bedarf und rechnet das Bild. Vor dem nächsten Sprachmodell gibt ComfyUI seinen Grafikspeicher ab.",
        );
    }

    /// Reiter „Bildmodelle“ (ComfyUI): Formular mit Dateiauswahl
    pub(super) fn comfy_bildmodelle(&mut self, ui: &mut egui::Ui, z: &Geteilt) {
        let dateien = self.comfy_dateien.get_or_insert_with(|| comfy_dateien(&comfy::bilder_laden())).clone();
        let leer: Vec<String> = Vec::new();
        let mut weg = None;
        ui.horizontal(|ui| {
            hinweis(ui, "Dateien aus den ComfyUI-Modellordnern (auch extra_model_paths.yaml).");
            if ui.small_button("Ordner neu lesen").clicked() {
                self.comfy_dateien = None;
            }
        });
        {
            let (b, geaendert) = self.bilder.bearbeiten(comfy::bilder_laden);
            ui.add_space(6.0);
            kasten(ui, |ui| {
                titel(ui, "ComfyUI");
                egui::Grid::new("comfy_form").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
                    ui.label("Adresse");
                    *geaendert |= ui.add(egui::TextEdit::singleline(&mut b.comfy_url).desired_width(300.0)).changed();
                    ui.end_row();
                    ui.label("Ordner (portable)");
                    *geaendert |= ui
                        .add(egui::TextEdit::singleline(&mut b.comfy_ordner).desired_width(420.0))
                        .on_hover_text("leer = nicht selbst starten")
                        .changed();
                    ui.end_row();
                    ui.label("Startoptionen");
                    let mut text = b.comfy_argumente.join(" ");
                    if ui.add(egui::TextEdit::singleline(&mut text).desired_width(520.0)).changed() {
                        b.comfy_argumente = text.split_whitespace().map(str::to_string).collect();
                        *geaendert = true;
                    }
                    ui.end_row();
                });
            });
            for (i, m) in b.bildmodelle.iter_mut().enumerate() {
                ui.add_space(8.0);
                kasten(ui, |ui| {
                    ui.label(RichText::new(if m.name.is_empty() { m.id.clone() } else { m.name.clone() }).strong());
                    egui::Grid::new(format!("bild_form_{i}")).num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
                        ui.label("Kennung");
                        *geaendert |= ui.add(egui::TextEdit::singleline(&mut m.id).desired_width(220.0)).changed();
                        ui.end_row();
                        ui.label("Anzeigename");
                        *geaendert |= ui.add(egui::TextEdit::singleline(&mut m.name).desired_width(320.0)).changed();
                        ui.end_row();
                        ui.label("Name in OpenCode");
                        let mut n = litellm::name_bild(m);
                        if ui.add(egui::TextEdit::singleline(&mut n).desired_width(220.0)).changed() {
                            m.litellm_name = n;
                            *geaendert = true;
                        }
                        ui.end_row();
                        ui.label("Modell (UNET)");
                        *geaendert |= datei_wahl(ui, format!("unet_{i}"), &mut m.unet, dateien.get("unet").unwrap_or(&leer), false);
                        ui.end_row();
                        ui.label("Text-Encoder");
                        ui.horizontal(|ui| {
                            *geaendert |= datei_wahl(ui, format!("clip_{i}"), &mut m.clip, dateien.get("clip").unwrap_or(&leer), false);
                            ui.label("Typ");
                            *geaendert |= ui.add(egui::TextEdit::singleline(&mut m.clip_typ).desired_width(80.0)).changed();
                        });
                        ui.end_row();
                        ui.label("VAE");
                        *geaendert |= datei_wahl(ui, format!("vae_{i}"), &mut m.vae, dateien.get("vae").unwrap_or(&leer), false);
                        ui.end_row();
                        ui.label("LoRA");
                        ui.horizontal(|ui| {
                            *geaendert |= datei_wahl(ui, format!("lora_{i}"), &mut m.lora, dateien.get("loras").unwrap_or(&leer), true);
                            if !m.lora.is_empty() {
                                ui.label("Stärke");
                                *geaendert |= ui.add(egui::Slider::new(&mut m.lora_staerke, 0.0..=1.5).step_by(0.05)).changed();
                            }
                        });
                        ui.end_row();
                        ui.label("Vorspann");
                        *geaendert |= ui
                            .add(
                                egui::TextEdit::singleline(&mut m.vorspann)
                                    .desired_width(520.0)
                                    .hint_text("wird vor jeden Prompt gesetzt, z. B. das Auslösewort des LoRA"),
                            )
                            .changed();
                        ui.end_row();
                        ui.label("Bildgröße");
                        ui.horizontal(|ui| {
                            *geaendert |= ui.add(egui::DragValue::new(&mut m.breite).range(256..=2048).speed(16)).changed();
                            ui.label("×");
                            *geaendert |= ui.add(egui::DragValue::new(&mut m.hoehe).range(256..=2048).speed(16)).changed();
                            hinweis(ui, "Pixel (Vorgabe, Anfragen können eine andere Größe verlangen)");
                        });
                        ui.end_row();
                        ui.label("Rechnen");
                        ui.horizontal(|ui| {
                            ui.label("Schritte");
                            *geaendert |= ui.add(egui::DragValue::new(&mut m.schritte).range(1..=100)).changed();
                            ui.label("CFG");
                            *geaendert |= ui.add(egui::DragValue::new(&mut m.cfg).range(0.0..=20.0).speed(0.1)).changed();
                            ui.label("Sampler");
                            *geaendert |= ui.add(egui::TextEdit::singleline(&mut m.sampler).desired_width(90.0)).changed();
                            ui.label("Scheduler");
                            *geaendert |= ui.add(egui::TextEdit::singleline(&mut m.scheduler).desired_width(90.0)).changed();
                        });
                        ui.end_row();
                    });
                    ui.add_space(4.0);
                    if ui.small_button("Bildmodell entfernen").clicked() {
                        weg = Some(i);
                    }
                });
            }
            if let Some(i) = weg {
                b.bildmodelle.remove(i);
                *geaendert = true;
            }
            ui.add_space(8.0);
            if ui.button("Bildmodell hinzufügen").clicked() {
                let mut neu = b.bildmodelle.first().cloned().unwrap_or_default();
                neu.id = format!("{}-neu", if neu.id.is_empty() { "bild" } else { &neu.id });
                neu.name = String::new();
                neu.litellm_name = String::new();
                b.bildmodelle.push(neu);
                *geaendert = true;
            }
        }
        self.abschluss(ui, z);
    }
}

/// Dateien in einem ComfyUI-Modellordner (eigener Ordner und extra_model_paths.yaml)
fn comfy_dateien(b: &comfy::BildEinstellungen) -> BTreeMap<&'static str, Vec<String>> {
    let comfy = PathBuf::from(&b.comfy_ordner).join("ComfyUI");
    let mut basen = vec![comfy.join("models")];
    if let Ok(t) = std::fs::read_to_string(comfy.join("extra_model_paths.yaml")) {
        for z in t.lines() {
            let z = z.trim();
            if let Some(p) = z.strip_prefix("base_path:") {
                basen.push(PathBuf::from(p.trim().trim_matches('"')));
            }
        }
    }
    let gruppen: [(&'static str, &[&str]); 4] =
        [("unet", &["unet", "diffusion_models"]), ("clip", &["clip", "text_encoders"]), ("vae", &["vae"]), ("loras", &["loras"])];
    let mut aus = BTreeMap::new();
    for (name, ordner) in gruppen {
        let mut liste = Vec::new();
        for basis in &basen {
            for o in ordner {
                for e in modelldateien(&basis.join(o)) {
                    if !liste.contains(&e) {
                        liste.push(e);
                    }
                }
            }
        }
        liste.sort_by_key(|s: &String| s.to_lowercase());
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
fn datei_wahl(ui: &mut egui::Ui, id: String, wert: &mut String, liste: &[String], leer_erlaubt: bool) -> bool {
    let mut geaendert = false;
    egui::ComboBox::from_id_salt(id).selected_text(if wert.is_empty() { "– keins –" } else { wert.as_str() }).width(380.0).show_ui(
        ui,
        |ui| {
            if leer_erlaubt {
                geaendert |= ui.selectable_value(wert, String::new(), "– keins –").changed();
            }
            for f in liste {
                geaendert |= ui.selectable_value(wert, f.clone(), f).changed();
            }
        },
    );
    if !wert.is_empty() && !liste.contains(wert) {
        ui.label(RichText::new("Datei nicht gefunden").color(ROT).small());
    }
    geaendert
}
