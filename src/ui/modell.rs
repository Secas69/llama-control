//! Ansicht eines Modells: Kopf, Profil, Speicherplan, Lade- und Sampling-Werte, Befehl.

use super::App;
use super::elemente::*;
use crate::kern::Zustand;
use crate::konfig::{self, Modell, Profil};
use crate::plan::{self, Ampel, Analyse, EngramFassung, Plan, Teil};
use crate::system;
use eframe::egui::{self, RichText};

impl App {
    pub(super) fn mitte(&mut self, ui: &mut egui::Ui, zustand: &Zustand) {
        let Some(modell) = self.modell().cloned() else {
            ui.label("Keine Modelle in modelle.json. „Bibliothek durchsuchen …“ links.");
            return;
        };
        let neu = ui.horizontal(|ui| {
            ui.heading(RichText::new(modell.anzeige()).strong());
            ui.button("Neu einlesen").on_hover_text("modelle.json, GGUF-Dateien, Messwerte und Profile neu von der Platte lesen").clicked()
        });
        if neu.inner {
            self.neu_einlesen();
            return;
        }
        self.merkmale(ui, &modell);
        ui.add_space(8.0);
        self.profil_zeile(ui, &modell);
        ui.add_space(8.0);

        let plan = self.plan_fuer(zustand);
        if let Some((plan, a)) = &plan {
            speicherplan(ui, plan, a);
            ui.add_space(8.0);
        }
        let engramme = match self.analysen.get(&modell.id) {
            Some(Ok((_, e))) => e.as_slice(),
            _ => &[],
        };
        let p = &mut self.profil;
        laden(ui, p, plan.as_ref().map(|(_, a)| a));
        if !engramme.is_empty() {
            engram(ui, p, engramme);
        }
        sampling(ui, p, &modell);
        erweitert(ui, p);

        if let (Some((plan, a)), Some(server)) = (&plan, system::llama_server_finden()) {
            abschnitt("Befehl", false).show(ui, |ui| {
                let text = plan::befehl_text(&server, &plan::argumente(&modell, a, &self.profil, plan));
                ui.add(egui::Label::new(RichText::new(&text).monospace()).wrap());
                if ui.small_button("Kopieren").clicked() {
                    ui.ctx().copy_text(text);
                }
            });
        }
    }

    /// Was die GGUF ueber das Modell sagt
    fn merkmale(&self, ui: &mut egui::Ui, modell: &Modell) {
        match self.analysen.get(&modell.id) {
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
                let mut t = vec![(a.architektur.clone(), None)];
                if !a.haupt_typ.is_empty() {
                    t.push((a.haupt_typ.clone(), None));
                }
                t.push((format!("Gewichte {} GB", system::gb(a.gewichte_mib())), None));
                if a.ist_moe() {
                    t.push((format!("davon Experten {} GB", system::gb(a.experten_mib)), Some(teil_farbe(Teil::Experten))));
                }
                if a.ple_mib > 0.0 {
                    t.push((format!("Engram {} {} GB", a.ple_typ, system::gb(a.ple_mib)), Some(teil_farbe(Teil::Engram))));
                }
                if a.kontext_max > 0 {
                    t.push((format!("Kontext bis {}K", a.kontext_max / 1024), None));
                }
                marken(ui, |ui| {
                    for (text, farbe) in &t {
                        marke(ui, text, *farbe);
                    }
                });
            }
        }
        hinweis(ui, &modell.datei);
    }

    fn profil_zeile(&mut self, ui: &mut egui::Ui, modell: &Modell) {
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
                self.profil = konfig::profil_laden(modell, &n);
                self.profil_gespeichert = self.profil.clone();
                self.profil_merken(&modell.id, Some(n));
            }
            let geaendert = self.profil != self.profil_gespeichert;
            if ui.add_enabled(geaendert, egui::Button::new("Speichern")).clicked() {
                match konfig::profil_speichern(modell, &self.profil) {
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
    }
}

/// Aufklappbarer Abschnitt
fn abschnitt(name: &'static str, offen: bool) -> egui::CollapsingHeader<'static> {
    egui::CollapsingHeader::new(RichText::new(name).strong()).id_salt(name).default_open(offen)
}

fn speicherplan(ui: &mut egui::Ui, plan: &Plan, a: &Analyse) {
    kasten(ui, |ui| {
        let (farbe, urteil) = match plan.ampel() {
            Ampel::Gruen => (GRUEN, "passt"),
            Ampel::Gelb => (GELB, "knapp"),
            Ampel::Rot => (ROT, "passt nicht"),
        };
        ui.horizontal(|ui| {
            ui.label(RichText::new("Speicherplan").strong());
            punkt(ui, farbe);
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
        ui.label(format!("GPU: {} GB von {} GB frei", system::gb(plan.gpu_bedarf()), system::gb(plan.gpu_frei)));
        stapel(ui, &plan.gpu, plan.gpu_gesamt, plan.gpu_frei);
        legende(ui, &plan.gpu);
        if !plan.ram.is_empty() {
            ui.add_space(4.0);
            ui.label(format!("RAM: {} GB von {} GB frei", system::gb(plan.ram_bedarf()), system::gb(plan.ram_frei)));
            stapel(ui, &plan.ram, plan.ram_gesamt, plan.ram_frei);
            legende(ui, &plan.ram);
        }
        if !plan.ssd.is_empty() {
            ui.add_space(4.0);
            ui.label(format!("SSD (wird bei Bedarf gelesen): {} GB", system::gb(Plan::summe(&plan.ssd))));
            legende(ui, &plan.ssd);
        }
        ui.add_space(2.0);
        hinweis(
            ui,
            format!(
                "KV {:.1} KiB je Token ({}), Rechenpuffer {}, Reserve {} GB. MTP {}, Bildteil {}.",
                plan.kv_kib,
                plan.kv_quelle,
                plan.rechen_quelle,
                system::gb(plan.gpu.iter().find(|t| t.0 == Teil::Reserve).map(|t| t.1).unwrap_or(0.0)),
                if plan.mtp_an { "an" } else { "aus" },
                if !plan.bild_an {
                    "aus"
                } else if plan.bild_gpu {
                    "GPU"
                } else {
                    "CPU"
                }
            ),
        );
        for h in &plan.hinweise {
            ui.label(RichText::new(h).color(GELB));
        }
    });
}

fn laden(ui: &mut egui::Ui, p: &mut Profil, a: Option<&Analyse>) {
    abschnitt("Laden", true).show(ui, |ui| {
            egui::Grid::new("laden_grid").num_columns(2).spacing([16.0, 8.0]).show(ui, |ui| {
                ui.label("Kontext");
                let max = a.map(|a| a.kontext_max).filter(|k| *k > 0).unwrap_or(262_144).max(8192);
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
                let moe = a.is_some_and(Analyse::ist_moe);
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
                    let experten = a.map_or(0.0, |a| a.experten_mib) as u32;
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
                let hat_mtp = a.is_some_and(|a| a.hat_mtp);
                ui.label("MTP (schnelleres Decodieren)");
                ui.add_enabled_ui(hat_mtp, |ui| {
                    ui.horizontal(|ui| {
                        for w in ["auto", "an", "aus"] {
                            ui.radio_value(&mut p.mtp, w.to_string(), w);
                        }
                        ui.label("Tiefe");
                        zahl_feld(ui, &mut p.mtp_n, 1, 4, 0.05);
                    });
                });
                ui.end_row();
                let hat_bild = a.is_some_and(|a| a.mmproj_mib > 0.0);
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
}

fn engram(ui: &mut egui::Ui, p: &mut Profil, engramme: &[EngramFassung]) {
    abschnitt("Engram", true).show(ui, |ui| {
                hinweis(ui, "Die n-Gramm-Tabelle (per_layer_token_embd) braucht keinen Grafikspeicher. Genauere Fassungen verringern die Abweichung vom Original; KLD-Werte laut Unsloth, gemessen an Qwen4 UD-Q4_K_XL.");
                ui.add_space(4.0);
                let beste = plan::engram_waehlen(engramme, "auto").map(|e| e.titel()).unwrap_or_default();
                ui.radio_value(&mut p.engram, "auto".to_string(), format!("automatisch (genaueste: {beste})"));
                for e in engramme {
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

fn sampling(ui: &mut egui::Ui, p: &mut Profil, modell: &Modell) {
    abschnitt("Sampling", true).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.checkbox(&mut p.denken, "Denken (Reasoning)");
            if let Some(e) = &modell.sampling
                && ui.small_button("Empfehlung des Modells").on_hover_text(e.kurz()).clicked()
            {
                e.anwenden(&mut p.parameter);
                p.ohne_denken = konfig::SamplingOhneDenken::default();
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
}

fn erweitert(ui: &mut egui::Ui, p: &mut Profil) {
    abschnitt("Erweitert", false).show(ui, |ui| {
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
            ui.label("Prompt-Cache RAM (MiB)")
                .on_hover_text("--cache-ram: llama.cpp hält frühere Prompts im RAM, Standard dort 8192. 0 = aus.");
            zahl_feld(ui, &mut p.cache_ram_mib, 0, 32768, 64.0);
            ui.end_row();
        });
        ui.horizontal(|ui| {
            ui.label("Weitere Argumente");
            ui.add(egui::TextEdit::singleline(&mut p.extra).desired_width(f32::INFINITY).hint_text("z. B. --cache-reuse 256"));
        });
    });
}
