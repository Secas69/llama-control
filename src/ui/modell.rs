//! Ansicht eines Modells: Kopf mit den Aktionen, Speicherplan, Lade- und Sampling-Werte, Befehl.

use super::App;
use super::elemente::*;
use crate::kern::{Befehl, Zustand};
use crate::konfig::{self, Modell, Profil};
use crate::plan::{self, Ampel, Analyse, EngramFassung, Plan};
use crate::system;
use eframe::egui::{self, RichText};

impl App {
    pub(super) fn mitte(&mut self, ui: &mut egui::Ui, zustand: &Zustand) {
        let Some(modell) = self.modell().cloned() else {
            self.einrichtung_offen = true;
            return;
        };
        if self.modell_kopf(ui, &modell, zustand) {
            self.neu_einlesen();
            return;
        }
        self.profil_zeile(ui, &modell);
        ui.add_space(8.0);
        egui::ScrollArea::vertical().id_salt("modell").auto_shrink([false, false]).show(ui, |ui| {
            let plan = self.plan_fuer(zustand);
            if let Some((plan, a)) = &plan {
                speicherplan(ui, plan, a);
            }
            let engramme = match self.analysen.get(&modell.id) {
                Some(Ok((_, e))) => e.as_slice(),
                _ => &[],
            };
            let p = &mut self.profil;
            laden(ui, p, plan.as_ref().map(|(_, a)| a));
            sampling(ui, p, &modell);
            if !engramme.is_empty() {
                engram(ui, p, engramme);
            }
            erweitert(ui, p);
            if let (Some((plan, a)), Some(server)) = (&plan, system::llama_server_finden()) {
                klappkarte(ui, "Befehl", "so wird llama-server gestartet", false, |ui| {
                    let text = plan::befehl_text(&server, &plan::argumente(&modell, a, &self.profil, plan));
                    ui.add(egui::Label::new(RichText::new(&text).monospace()).wrap());
                    if knopf(ui, true, None, "Kopieren").clicked() {
                        ui.ctx().copy_text(text);
                    }
                });
            }
            ui.add_space(12.0);
        });
    }

    /// Name, Zustand und Aktionen; true, wenn neu eingelesen werden soll
    fn modell_kopf(&mut self, ui: &mut egui::Ui, modell: &Modell, zustand: &Zustand) -> bool {
        let dieses = zustand.laeuft && zustand.modell_id.as_deref() == Some(&modell.id);
        let anderes = zustand.laeuft && !dieses;
        let mut neu = false;
        ui.horizontal(|ui| {
            ui.set_min_height(36.0);
            let platz = if dieses { 480.0 } else { 330.0 };
            let breite = (ui.available_width() - platz).max(200.0);
            ui.allocate_ui(egui::vec2(breite, 36.0), |ui| {
                ui.add(egui::Label::new(RichText::new(modell.anzeige()).heading()).truncate());
            });
            rechts(ui, |ui| {
                let profil = || Some(self.profil.clone());
                let id = || modell.id.clone();
                if dieses {
                    let hilfe = "Öffnet das Chatfenster, das llama.cpp mitbringt. Alles bleibt auf deinem PC.";
                    if zustand.bereit && hauptknopf(ui, true, symbol::CHAT, "Im Browser chatten").on_hover_text(hilfe).clicked() {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(format!("http://127.0.0.1:{}", zustand.port)));
                    }
                    if knopf(ui, true, Some(symbol::STOPP), "Stopp").clicked() {
                        let _ = self.kern.send(Befehl::Stopp { antwort: None });
                    }
                    if knopf(ui, true, Some(symbol::NEU_LADEN), "Neu starten").on_hover_text("mit den Werten im Fenster").clicked() {
                        let _ = self.kern.send(Befehl::Wechsel { modell: id(), profil: profil(), antwort: None });
                    }
                } else if anderes {
                    if hauptknopf(ui, true, symbol::START, "Zu diesem wechseln").clicked() {
                        self.starten_gefragt(Befehl::Wechsel { modell: id(), profil: profil(), antwort: None }, zustand);
                    }
                    if knopf(ui, true, Some(symbol::STOPP), "Stopp").on_hover_text("hält das laufende Modell an").clicked() {
                        let _ = self.kern.send(Befehl::Stopp { antwort: None });
                    }
                } else if hauptknopf(ui, true, symbol::START, "Starten").clicked() {
                    self.starten_gefragt(Befehl::Start { modell: id(), profil: profil(), antwort: None }, zustand);
                }
                neu = symbolknopf(ui, true, symbol::NEU_LADEN, "Modelle, Messwerte und Profile neu von der Platte lesen").clicked();
            });
        });
        if dieses && !zustand.bereit {
            ui.add(egui::ProgressBar::new(zustand.fortschritt as f32 / 100.0).desired_height(6.0).corner_radius(3));
            hinweis(ui, format!("lädt … {} % · {} s", zustand.fortschritt, zustand.sekunden));
        } else if dieses {
            textzeile(ui, |ui| {
                punkt(ui, Ton::Gut);
                let mut t = format!("läuft auf Port {}", zustand.port);
                if zustand.tok_ausgabe > 0.0 || zustand.tok_prompt > 0.0 {
                    t += &format!(" · Ausgabe {:.0} Token/s · Prompt {:.0} Token/s", zustand.tok_ausgabe, zustand.tok_prompt);
                }
                // erst erwaehnen, wenn es bald soweit ist
                if let Some(s) = zustand.entladen_in.filter(|s| *s <= 600) {
                    t += &format!(" · entlädt in {} Min.", s.div_ceil(60));
                }
                hinweis(ui, t);
            });
        }
        self.merkmale(ui, modell);
        neu
    }

    /// Startet sofort, wenn es passt; sonst erst nachfragen und erklaeren
    fn starten_gefragt(&mut self, befehl: Befehl, zustand: &Zustand) {
        match self.plan_fuer(zustand).map(|(p, _)| (p.ampel(), p.kontext_gpu)) {
            Some((Ampel::Rot, kontext)) => self.startfrage = Some((befehl, kontext)),
            _ => {
                let _ = self.kern.send(befehl);
            }
        }
    }

    /// Was die GGUF ueber das Modell sagt
    fn merkmale(&self, ui: &mut egui::Ui, modell: &Modell) {
        match self.analysen.get(&modell.id) {
            None => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    hinweis(ui, "GGUF-Kopf wird gelesen …");
                });
            }
            Some(Err(e)) => {
                meldung(ui, Ton::Fehler, format!("Modell nicht lesbar: {e}"));
            }
            Some(Ok((a, _))) => marken(ui, |ui| {
                marke(ui, &a.architektur).on_hover_text(format!("Bauart des Modells\n{}", modell.datei));
                if !a.haupt_typ.is_empty() {
                    marke(ui, &a.haupt_typ).on_hover_text(
                        "Quantisierung: wie stark das Modell verkleinert wurde. Kleinere Zahlen (Q3, Q4) sparen Platz, größere (Q6, Q8) sind genauer. \
                         Q4 bis Q5 ist ein guter Mittelweg.",
                    );
                }
                marke(ui, &format!("Gewichte {} GB", system::gb(a.gewichte_mib())))
                    .on_hover_text("Größe des Modells. Am schnellsten ist es, wenn alles in den Grafikspeicher passt.");
                if a.ist_moe() {
                    marke(ui, &format!("davon Experten {} GB", system::gb(a.experten_mib))).on_hover_text(
                        "Das Modell besteht aus vielen Spezialisten, von denen je Wort nur wenige rechnen (Mixture of Experts). \
                             Deshalb ist es schnell und kann zum Teil im Arbeitsspeicher liegen.",
                    );
                }
                if a.ple_mib > 0.0 {
                    marke(ui, &format!("Engram {} {} GB", a.ple_typ, system::gb(a.ple_mib)))
                        .on_hover_text("n-Gramm-Tabelle, braucht keinen Grafikspeicher");
                }
                if a.kontext_max > 0 {
                    marke(ui, &format!("Kontext bis {}K", a.kontext_max / 1024))
                        .on_hover_text("So viel Text kann das Modell höchstens im Blick behalten. Mehr Kontext braucht mehr Speicher.");
                }
            }),
        }
    }

    fn profil_zeile(&mut self, ui: &mut egui::Ui, modell: &Modell) {
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Profil").weak());
            super::hilfe::info(ui, "Profil");
            let mut wahl = None;
            egui::ComboBox::from_id_salt("profil").selected_text(&self.profil.name).width(180.0).show_ui(ui, |ui| {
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
            if symbolknopf(ui, true, symbol::PLUS, "Neues Profil mit den aktuellen Werten").clicked() {
                self.neu_name = Some(String::new());
            }
            if symbolknopf(ui, self.profile.len() > 1, symbol::PAPIERKORB, "Profil löschen").clicked() {
                self.loeschen_frage = true;
            }
            // nur zeigen, wenn es etwas zu tun gibt
            if self.profil != self.profil_gespeichert {
                ui.add_space(8.0);
                punkt(ui, Ton::Warnung);
                hinweis(ui, "geändert");
                if knopf(ui, true, None, "Speichern").clicked() {
                    match konfig::profil_speichern(modell, &self.profil) {
                        Ok(()) => {
                            let kontext_neu = self.profil.kontext != self.profil_gespeichert.kontext;
                            self.profil_gespeichert = self.profil.clone();
                            self.melden(format!("Profil „{}“ gespeichert.", self.profil.name));
                            if kontext_neu {
                                self.kontext_weitergeben();
                            }
                        }
                        Err(e) => self.melden(format!("Speichern fehlgeschlagen: {e}")),
                    }
                }
                if knopf(ui, true, None, "Verwerfen").clicked() {
                    self.profil = self.profil_gespeichert.clone();
                }
            }
        });
    }
}

fn speicherplan(ui: &mut egui::Ui, plan: &Plan, a: &Analyse) {
    karte(ui, |ui| {
        let (ton, urteil) = match plan.ampel() {
            Ampel::Gruen => (Ton::Gut, "passt"),
            Ampel::Gelb => (Ton::Warnung, "knapp"),
            Ampel::Rot => (Ton::Fehler, "passt nicht"),
        };
        let verteilung = if plan.modus == "cache" {
            let anteil = 100.0 * plan.cache_mib / a.experten_mib.max(1.0);
            format!("Experten-Cache {} GB, etwa {anteil:.0} % der Experten auf der GPU", system::gb(plan.cache_mib))
        } else {
            "alles auf der GPU".into()
        };
        ui.horizontal(|ui| {
            titel(ui, "Speicherplan");
            ui.add_space(4.0);
            punkt(ui, ton);
            let farbe = ton.farbe(&farben(ui));
            ui.label(fett(urteil).color(farbe));
            rechts(ui, |ui| hinweis(ui, verteilung));
        });
        let teil = |ui: &mut egui::Ui, name: &str, text: String| {
            ui.add_space(6.0);
            textzeile(ui, |ui| {
                ui.label(fett(name));
                hinweis(ui, text);
            });
        };
        teil(
            ui,
            "GPU",
            format!(
                "braucht {} GB, frei sind {} von {:.0} GB",
                system::gb(plan.gpu_bedarf()),
                system::gb(plan.gpu_frei),
                plan.gpu_gesamt / 1024.0
            ),
        );
        stapel(ui, &plan.gpu, plan.gpu_gesamt, plan.gpu_frei);
        legende(ui, &plan.gpu);
        kontext_hinweis(ui, plan);
        if !plan.ram.is_empty() {
            teil(ui, "RAM", format!("braucht {} GB, frei sind {} GB", system::gb(plan.ram_bedarf()), system::gb(plan.ram_frei)));
            stapel(ui, &plan.ram, plan.ram_gesamt, plan.ram_frei);
            legende(ui, &plan.ram);
        }
        if !plan.ssd.is_empty() {
            teil(ui, "SSD", format!("{} GB werden bei Bedarf gelesen", system::gb(Plan::summe(&plan.ssd))));
        }
        for h in &plan.hinweise {
            ui.add_space(4.0);
            meldung(ui, Ton::Warnung, h);
        }
        ui.add_space(4.0);
        let bild = match (plan.bild_an, plan.bild_gpu) {
            (false, _) => "aus",
            (true, true) => "auf der GPU",
            (true, false) => "auf der CPU",
        };
        hinweis(
            ui,
            format!(
                "Kontext {:.1} KiB je Token ({}) · Rechenpuffer {} · MTP {} · Bildteil {bild}",
                plan.kv_kib,
                plan.kv_quelle,
                plan.rechen_quelle,
                if plan.mtp_an { "an" } else { "aus" },
            ),
        );
    });
}

/// Wie viel Kontext zurzeit ganz auf die GPU passt, und was sonst fehlt
fn kontext_hinweis(ui: &mut egui::Ui, plan: &Plan) {
    let fremd = plan.gpu_gesamt - plan.gpu_frei;
    let text = if plan.kontext_gpu >= 2048 {
        format!("Ganz auf die GPU passen zurzeit bis zu {}K Kontext.", plan.kontext_gpu / 1024)
    } else {
        format!("Ganz auf die GPU passt das Modell zurzeit mit keinem Kontext, dafür fehlen {} GB.", system::gb(plan.fehlt_gpu))
    };
    hinweis(ui, text);
    if plan.modus == "cache" && plan.fehlt_gpu > 0.0 {
        hinweis(ui, "Deshalb füllt der Experten-Cache den freien Platz auf. Mehr Kontext macht ihn kleiner, der Bedarf bleibt gleich.");
    }
    // Windows selbst braucht ein bis zwei GB; darueber ist es meist ein Spiel
    if fremd > 3.0 * 1024.0 {
        meldung(ui, Ton::Warnung, format!("Andere Programme belegen gerade {} GB Grafikspeicher.", system::gb(fremd)));
    }
}

fn s(x: &str) -> String {
    x.to_string()
}

fn laden(ui: &mut egui::Ui, p: &mut Profil, a: Option<&Analyse>) {
    let kurz = format!("Kontext {}K · KV {}", p.kontext / 1024, p.kv);
    klappkarte(ui, "Laden", &kurz, true, |ui| {
        let max = a.map(|a| a.kontext_max).filter(|k| *k > 0).unwrap_or(262_144).max(8192);
        zeile(ui, "Kontext", |ui| {
            ui.add(egui::Slider::new(&mut p.kontext, 2048..=max).logarithmic(true).step_by(1024.0));
            let wahl: Vec<(u32, &str)> =
                [(32_768, "32K"), (65_536, "64K"), (131_072, "128K")].into_iter().filter(|(w, _)| *w <= max).collect();
            segmente(ui, &mut p.kontext, &wahl);
        });
        zeile(ui, "Genauigkeit KV-Cache", |ui| {
            segmente(ui, &mut p.kv, &[(s("q4_0"), "q4_0"), (s("q8_0"), "q8_0"), (s("f16"), "f16")])
                .on_hover_text("q8_0 ist der übliche Mittelweg. f16 braucht etwa doppelt so viel Grafikspeicher, q4_0 etwa halb so viel.");
        });
        let moe = a.is_some_and(Analyse::ist_moe);
        zeile(ui, "Verteilung", |ui| {
            let mut wahl = vec![(s("auto"), "Automatisch"), (s("gpu"), "Alles auf GPU")];
            if moe {
                wahl.push((s("cache"), "Experten-Cache"));
            }
            segmente(ui, &mut p.modus, &wahl);
        });
        if moe {
            zeile(ui, "Cache-Größe", |ui| {
                let experten = a.map_or(0.0, |a| a.experten_mib) as u32;
                let mut auto = p.cache_mib == 0;
                if schalter(ui, &mut auto, "automatisch").changed() {
                    p.cache_mib = if auto { 0 } else { (experten / 2).max(2000) };
                }
                if !auto {
                    ui.add(egui::Slider::new(&mut p.cache_mib, 2000..=experten.max(2001)).suffix(" MiB").step_by(256.0));
                }
            });
            zeile(ui, "CPU-Anteil bei Fehlgriff", |ui| {
                ui.add(egui::Slider::new(&mut p.cpu_share, 0.0..=1.0).step_by(0.05)).on_hover_text(
                    "Anteil der Cache-Fehlgriffe, die die CPU rechnet, statt die Experten auf die GPU zu laden. In einer Reddit-Messung war 0,90 am besten.",
                );
            });
        }
        if a.is_some_and(|a| a.hat_mtp) {
            zeile(ui, "Schneller decodieren (MTP)", |ui| {
                segmente(ui, &mut p.mtp, &[(s("auto"), "Auto"), (s("an"), "An"), (s("aus"), "Aus")]);
                if p.mtp != "aus" {
                    ui.add_space(8.0);
                    hinweis(ui, "Tiefe");
                    ui.add(egui::DragValue::new(&mut p.mtp_n).range(1..=4).speed(0.05));
                }
            });
        }
        if a.is_some_and(|a| a.mmproj_mib > 0.0) {
            zeile(ui, "Bilder verstehen", |ui| {
                let mut an = !p.ohne_bild;
                if schalter(ui, &mut an, "").changed() {
                    p.ohne_bild = !an;
                }
                if an {
                    segmente(ui, &mut p.bild_ort, &[(s("auto"), "Auto"), (s("gpu"), "GPU"), (s("cpu"), "CPU")]);
                }
            });
        }
    });
}

fn engram(ui: &mut egui::Ui, p: &mut Profil, engramme: &[EngramFassung]) {
    let gewaehlt = plan::engram_waehlen(engramme, &p.engram).map(|e| e.titel()).unwrap_or_default();
    klappkarte(ui, "Engram", &gewaehlt, false, |ui| {
        hinweis(
            ui,
            "Die n-Gramm-Tabelle braucht keinen Grafikspeicher. Genauere Fassungen bleiben näher am Original \
             (KLD, kleiner ist besser; Werte von Unsloth).",
        );
        let beste = plan::engram_waehlen(engramme, "auto").map(|e| e.titel()).unwrap_or_default();
        ui.radio_value(&mut p.engram, s("auto"), format!("Automatisch, die genaueste ({beste})"));
        for e in engramme {
            let kld = plan::engram_kld(&e.typ).map(|k| format!(" · KLD {k:.4}")).unwrap_or_default();
            ui.radio_value(&mut p.engram, e.schluessel.clone(), format!("{} · {} GB{kld}", e.titel(), system::gb(e.mib)));
        }
        ui.add_space(4.0);
        zeile(ui, "Ablage", |ui| {
            segmente(ui, &mut p.engram_ablage, &[(s("ssd"), "SSD, bei Bedarf lesen"), (s("ram"), "Ganz in den RAM")])
                .on_hover_text("SSD kostet keinen RAM. Im RAM ist es etwas schneller, belegt aber die volle Größe.");
        });
    });
}

fn sampling(ui: &mut egui::Ui, p: &mut Profil, modell: &Modell) {
    let temp = if p.denken { p.parameter.temp } else { p.ohne_denken.temp };
    let kurz = format!("{} · Temperatur {temp}", if p.denken { "mit Denken" } else { "ohne Denken" });
    klappkarte(ui, "Antwortverhalten", &kurz, true, |ui| {
        ui.horizontal(|ui| {
            schalter(ui, &mut p.denken, "Denken");
            if let Some(e) = &modell.sampling {
                rechts(ui, |ui| {
                    if knopf(ui, true, None, "Empfehlung übernehmen").on_hover_text(e.kurz()).clicked() {
                        e.anwenden(&mut p.parameter);
                        p.ohne_denken = konfig::SamplingOhneDenken::default();
                    }
                });
            }
        });
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(16.0, 12.0);
            if p.denken {
                let q = &mut p.parameter;
                zahl_feld(ui, "Temperatur", &mut q.temp, 0.0, 2.0, 0.01);
                zahl_feld(ui, "Top-P", &mut q.top_p, 0.0, 1.0, 0.01);
                zahl_feld(ui, "Top-K", &mut q.top_k, 0, 200, 0.2);
                zahl_feld(ui, "Min-P", &mut q.min_p, 0.0, 1.0, 0.01);
                zahl_feld(ui, "Presence", &mut q.presence_penalty, 0.0, 2.0, 0.01);
                zahl_feld(ui, "Repeat", &mut q.repeat_penalty, 0.5, 2.0, 0.01);
                zahl_feld(ui, "Frequency", &mut q.frequency_penalty, 0.0, 2.0, 0.01);
            } else {
                let q = &mut p.ohne_denken;
                zahl_feld(ui, "Temperatur", &mut q.temp, 0.0, 2.0, 0.01);
                zahl_feld(ui, "Top-P", &mut q.top_p, 0.0, 1.0, 0.01);
                zahl_feld(ui, "Top-K", &mut q.top_k, 0, 200, 0.2);
                zahl_feld(ui, "Min-P", &mut q.min_p, 0.0, 1.0, 0.01);
                zahl_feld(ui, "Presence", &mut q.presence_penalty, 0.0, 2.0, 0.01);
            }
        });
    });
}

fn erweitert(ui: &mut egui::Ui, p: &mut Profil) {
    let kurz = format!("Port {} · {} Threads · Batch {}", p.port, p.parameter.threads, p.parameter.batch);
    klappkarte(ui, "Erweitert", &kurz, false, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(16.0, 12.0);
            let q = &mut p.parameter;
            zahl_feld(ui, "Port", &mut p.port, 1024, 65535, 1.0);
            zahl_feld(ui, "GPU-Layer", &mut q.ngl, 0, 999, 0.5);
            zahl_feld(ui, "Threads", &mut q.threads, 1, 64, 0.1);
            zahl_feld(ui, "Threads Batch", &mut q.threads_batch, 1, 64, 0.1);
            zahl_feld(ui, "Batch", &mut q.batch, 32, 8192, 8.0);
            zahl_feld(ui, "UBatch", &mut q.ubatch, 32, 8192, 8.0);
            zahl_feld(ui, "Max. Token", &mut q.n_predict, -1, 1_000_000, 10.0).on_hover_text("-1 = ohne Grenze");
            zahl_feld(ui, "Seed", &mut q.seed, -1, i64::MAX, 1.0).on_hover_text("-1 = zufällig");
            zahl_feld(ui, "Prompt-Cache MiB", &mut p.cache_ram_mib, 0, 32768, 64.0)
                .on_hover_text("llama.cpp hält frühere Prompts im RAM, Standard dort 8192. 0 = aus.");
        });
        ui.add_space(8.0);
        zeile(ui, "Flash-Attention", |ui| {
            segmente(ui, &mut p.parameter.flash, &[(s("auto"), "Auto"), (s("on"), "An"), (s("off"), "Aus")]);
        });
        zeile(ui, "Weitere Argumente", |ui| {
            let breite = ui.available_width();
            textfeld(ui, &mut p.extra, breite, "z. B. --cache-reuse 256");
        });
    });
}
