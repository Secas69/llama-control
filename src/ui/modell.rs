//! Ansicht eines Modells: Kopf mit den Aktionen, Speicherplan, Lade- und Sampling-Werte, Befehl.

use super::App;
use super::dialoge::Dialog;
use super::elemente::*;
use super::hilfe;
use crate::analyse::{Analyse, engram_waehlen};
use crate::kern::{Befehl, Zustand};
use crate::konfig::{self, Modell, Profil};
use crate::plan::{Ampel, Modus, Plan, Teil};
use crate::speicher::gb;
use crate::{litellm, llamacpp, startbefehl};
use eframe::egui::{self, RichText};

impl App {
    pub(super) fn modellansicht(&mut self, ui: &mut egui::Ui, z: &Zustand) {
        let Some(modell) = self.modell().cloned() else {
            self.einrichtung_offen = true;
            return;
        };
        if self.modell_kopf(ui, &modell, z) {
            self.neu_einlesen();
            return;
        }
        self.profil_zeile(ui, &modell);
        ui.add_space(8.0);
        let plan = self.plan(z);
        let analyse = self.analysen.gelungene(&modell);
        let p = &mut self.profil;
        egui::ScrollArea::vertical().id_salt("modell").auto_shrink([false, false]).show(ui, |ui| {
            if let (Some(plan), Some(a)) = (&plan, analyse) {
                speicherplan(ui, plan, a);
            }
            laden(ui, p, analyse);
            sampling(ui, p, &modell);
            if let Some(a) = analyse.filter(|a| !a.engramme.is_empty()) {
                engram(ui, p, a);
            }
            erweitert(ui, p);
            if let (Some(plan), Some(a)) = (&plan, analyse) {
                befehl(ui, &modell, a, p, plan);
            }
            ui.add_space(12.0);
        });
    }

    /// Name, Zustand und Aktionen; true, wenn neu eingelesen werden soll
    fn modell_kopf(&mut self, ui: &mut egui::Ui, modell: &Modell, z: &Zustand) -> bool {
        let dieses = z.laeuft && z.modell_id.as_ref() == Some(&modell.id);
        let mut neu_einlesen = false;
        ui.horizontal(|ui| {
            ui.set_min_height(36.0);
            let platz = if dieses { 480.0 } else { 330.0 };
            let breite = (ui.available_width() - platz).max(200.0);
            ui.allocate_ui(egui::vec2(breite, 36.0), |ui| {
                ui.add(egui::Label::new(RichText::new(modell.anzeige()).heading()).truncate());
            });
            rechts(ui, |ui| {
                let mut stoppen = false;
                if dieses {
                    let hilfe = "Öffnet das Chatfenster, das llama.cpp mitbringt. Alles bleibt auf deinem PC.";
                    if z.bereit && hauptknopf(ui, true, symbol::CHAT, "Im Browser chatten").on_hover_text(hilfe).clicked() {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(format!("http://127.0.0.1:{}", z.port)));
                    }
                    stoppen = knopf(ui, true, Some(symbol::STOPP), "Stopp").clicked();
                    if knopf(ui, true, Some(symbol::NEU_LADEN), "Neu starten").on_hover_text("mit den Werten im Fenster").clicked() {
                        self.starten(z);
                    }
                } else if z.laeuft {
                    if hauptknopf(ui, true, symbol::START, "Zu diesem wechseln").clicked() {
                        self.starten_gefragt(z);
                    }
                    stoppen = knopf(ui, true, Some(symbol::STOPP), "Stopp").on_hover_text("hält das laufende Modell an").clicked();
                } else if hauptknopf(ui, true, symbol::START, "Starten").clicked() {
                    self.starten_gefragt(z);
                }
                if stoppen {
                    self.kern.senden(Befehl::Stopp);
                }
                let hilfe = "Modelle, Messwerte und Profile neu von der Platte lesen";
                neu_einlesen = symbolknopf(ui, true, symbol::NEU_LADEN, hilfe).clicked();
            });
        });
        if dieses {
            betriebszustand(ui, z);
        }
        self.merkmale(ui, modell);
        neu_einlesen
    }

    /// Startet sofort, wenn es passt; sonst erst nachfragen und erklaeren
    fn starten_gefragt(&mut self, z: &Zustand) {
        match self.plan(z) {
            Some(p) if p.ampel() == Ampel::Rot => self.dialog = Some(Dialog::PasstNicht { kontext: p.kontext_gpu }),
            _ => self.starten(z),
        }
    }

    /// Das gewaehlte Modell (neu) starten, mit den Werten im Fenster, auch den ungespeicherten.
    /// Was gerade laeuft, wird dafuer beendet.
    pub(super) fn starten(&self, z: &Zustand) {
        let Some(m) = self.modell() else { return };
        let (modell, profil) = (m.id.clone(), Some(self.profil.clone()));
        self.kern.senden(if z.laeuft { Befehl::Wechsel { modell, profil } } else { Befehl::Start { modell, profil } });
    }

    /// Was die GGUF ueber das Modell sagt
    fn merkmale(&self, ui: &mut egui::Ui, modell: &Modell) {
        let a = match self.analysen.von(modell) {
            Some(Ok(a)) => a,
            Some(Err(e)) => {
                meldung(ui, Ton::Fehler, format!("Modell nicht lesbar: {e}"));
                return;
            }
            None => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    hinweis(ui, "GGUF-Kopf wird gelesen …");
                });
                return;
            }
        };
        marken(ui, |ui| {
            marke(ui, &a.architektur).on_hover_text(format!("Bauart des Modells\n{}", modell.datei));
            if !a.haupt_typ.is_empty() {
                marke(ui, &a.haupt_typ).on_hover_text(
                    "Quantisierung: wie stark das Modell verkleinert wurde. Kleinere Zahlen (Q3, Q4) sparen Platz, größere (Q6, Q8) sind genauer. \
                     Q4 bis Q5 ist ein guter Mittelweg.",
                );
            }
            marke(ui, &format!("Gewichte {} GB", gb(a.gewichte_mib())))
                .on_hover_text("Größe des Modells. Am schnellsten ist es, wenn alles in den Grafikspeicher passt.");
            if a.ist_moe() {
                marke(ui, &format!("davon Experten {} GB", gb(a.experten_mib))).on_hover_text(
                    "Das Modell besteht aus vielen Spezialisten, von denen je Wort nur wenige rechnen (Mixture of Experts). \
                     Deshalb ist es schnell und kann zum Teil im Arbeitsspeicher liegen.",
                );
            }
            if a.ple_mib > 0.0 {
                marke(ui, &format!("Engram {} {} GB", a.ple_typ, gb(a.ple_mib)))
                    .on_hover_text("n-Gramm-Tabelle, braucht keinen Grafikspeicher");
            }
            if a.kontext_max > 0 {
                marke(ui, &format!("Kontext bis {}K", a.kontext_max / 1024))
                    .on_hover_text("So viel Text kann das Modell höchstens im Blick behalten. Mehr Kontext braucht mehr Speicher.");
            }
        });
    }

    fn profil_zeile(&mut self, ui: &mut egui::Ui, modell: &Modell) {
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Profil").weak());
            hilfe::info(ui, "Profil");
            let mut name = self.profil.name.clone();
            if klappliste(ui, "profil", 180.0, &mut name, &self.profil.name, self.profile.iter().map(|n| (n.clone(), n.clone()))) {
                self.profil_oeffnen(modell, &name);
                self.profil_merken(&modell.id, Some(name));
            }
            if symbolknopf(ui, true, symbol::PLUS, "Neues Profil mit den aktuellen Werten").clicked() {
                self.dialog = Some(Dialog::NeuesProfil(String::new()));
            }
            if symbolknopf(ui, self.profile.len() > 1, symbol::PAPIERKORB, "Profil löschen").clicked() {
                self.dialog = Some(Dialog::ProfilLoeschen);
            }
            // nur zeigen, wenn es etwas zu tun gibt
            if self.profil != self.profil_gespeichert {
                ui.add_space(8.0);
                punkt(ui, Ton::Warnung);
                hinweis(ui, "geändert");
                if knopf(ui, true, None, "Speichern").clicked() {
                    self.profil_sichern(modell);
                }
                if knopf(ui, true, None, "Verwerfen").clicked() {
                    self.profil = self.profil_gespeichert.clone();
                }
            }
        });
    }

    fn profil_sichern(&mut self, modell: &Modell) {
        if let Err(e) = konfig::profil_speichern(modell, &self.profil) {
            return self.melden(format!("Speichern fehlgeschlagen: {e}"));
        }
        if self.profil.kontext != self.profil_gespeichert.kontext {
            litellm::aktualisieren_im_hintergrund(&self.z);
        }
        self.profil_gespeichert = self.profil.clone();
        self.melden(format!("Profil „{}“ gespeichert.", self.profil.name));
    }
}

/// Fortschritt beim Laden, danach Port und Tempo
fn betriebszustand(ui: &mut egui::Ui, z: &Zustand) {
    if !z.bereit {
        ui.add(fortschrittsbalken(z.fortschritt as f32 / 100.0));
        hinweis(ui, format!("lädt … {} % · {} s", z.fortschritt, z.sekunden));
        return;
    }
    textzeile(ui, |ui| {
        punkt(ui, Ton::Gut);
        let mut t = format!("läuft auf Port {}", z.port);
        if z.tok_ausgabe > 0.0 || z.tok_prompt > 0.0 {
            t += &format!(" · Ausgabe {:.0} Token/s · Prompt {:.0} Token/s", z.tok_ausgabe, z.tok_prompt);
        }
        // erst erwaehnen, wenn es bald soweit ist
        if let Some(s) = z.entladen_in.filter(|s| *s <= 600) {
            t += &format!(" · entlädt in {} Min.", s.div_ceil(60));
        }
        hinweis(ui, t);
    });
}

// ---------------------------------------------------------------- Speicherplan

fn speicherplan(ui: &mut egui::Ui, plan: &Plan, a: &Analyse) {
    karte(ui, |ui| {
        let (ton, urteil) = match plan.ampel() {
            Ampel::Gruen => (Ton::Gut, "passt"),
            Ampel::Gelb => (Ton::Warnung, "knapp"),
            Ampel::Rot => (Ton::Fehler, "passt nicht"),
        };
        let verteilung = match plan.modus {
            Modus::Gpu => "alles auf der GPU".into(),
            Modus::Cpu => "nur CPU, die GPU bleibt frei".into(),
            Modus::Cache => {
                let anteil = 100.0 * plan.cache_mib / a.experten_mib.max(1.0);
                format!("Experten-Cache {} GB, etwa {anteil:.0} % der Experten auf der GPU", gb(plan.cache_mib))
            }
        };
        ui.horizontal(|ui| {
            titel(ui, "Speicherplan");
            ui.add_space(4.0);
            punkt(ui, ton);
            let farbe = ton.farbe(&farben(ui));
            ui.label(fett(urteil).color(farbe));
            rechts(ui, |ui| hinweis(ui, verteilung));
        });
        let s = &plan.speicher;
        if plan.modus != Modus::Cpu {
            let gpu = format!("braucht {} GB, frei sind {} von {:.0} GB", gb(plan.gpu_bedarf()), gb(s.gpu_frei), s.gpu_gesamt / 1024.0);
            speicherort(ui, "GPU", gpu, &plan.gpu, s.gpu_gesamt, s.gpu_frei);
            kontext_hinweis(ui, plan);
        }
        if !plan.ram.is_empty() {
            let ram = format!("braucht {} GB, frei sind {} GB", gb(plan.ram_bedarf()), gb(s.ram_frei));
            speicherort(ui, "RAM", ram, &plan.ram, s.ram_gesamt, s.ram_frei);
        }
        if !plan.ssd.is_empty() {
            speicherort(ui, "SSD", format!("{} GB werden bei Bedarf gelesen", gb(Plan::summe(&plan.ssd))), &[], 0.0, 0.0);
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

/// Name und Bedarf, darunter die Teile als Balken (bei der SSD ohne)
fn speicherort(ui: &mut egui::Ui, name: &str, text: String, teile: &[(Teil, f64)], gesamt: f64, frei: f64) {
    ui.add_space(6.0);
    textzeile(ui, |ui| {
        ui.label(fett(name));
        hinweis(ui, text);
    });
    if !teile.is_empty() {
        stapel(ui, teile, gesamt, frei);
    }
}

/// Wie viel Kontext zurzeit ganz auf die GPU passt, und was sonst fehlt
fn kontext_hinweis(ui: &mut egui::Ui, plan: &Plan) {
    let text = if plan.kontext_gpu >= 2048 {
        format!("Ganz auf die GPU passen zurzeit bis zu {}K Kontext.", plan.kontext_gpu / 1024)
    } else {
        format!("Ganz auf die GPU passt das Modell zurzeit mit keinem Kontext, dafür fehlen {} GB.", gb(plan.fehlt_gpu))
    };
    hinweis(ui, text);
    if plan.modus == Modus::Cache && plan.fehlt_gpu > 0.0 {
        hinweis(ui, "Deshalb füllt der Experten-Cache den freien Platz auf. Mehr Kontext macht ihn kleiner, der Bedarf bleibt gleich.");
    }
    // Windows selbst braucht ein bis zwei GB; darueber ist es meist ein Spiel
    let fremd = plan.speicher.gpu_gesamt - plan.speicher.gpu_frei;
    if fremd > 3.0 * 1024.0 {
        meldung(ui, Ton::Warnung, format!("Andere Programme belegen gerade {} GB Grafikspeicher.", gb(fremd)));
    }
}

// ---------------------------------------------------------------- Werte des Profils

fn laden(ui: &mut egui::Ui, p: &mut Profil, a: Option<&Analyse>) {
    // solange die Analyse fehlt, nur das zeigen, was fuer jedes Modell gilt
    let unbekannt = Analyse::default();
    let a = a.unwrap_or(&unbekannt);
    let kurz = format!("Kontext {}K · KV {}", p.kontext / 1024, p.kv);
    klappkarte(ui, "Laden", &kurz, true, |ui| {
        let max = if a.kontext_max > 0 { a.kontext_max.max(8192) } else { 262_144 };
        zeile(ui, "Kontext", |ui| {
            // im schmalen Fenster gibt der Regler nach, nicht die Auswahl daneben
            let regler = ui.available_width() - 250.0;
            ui.spacing_mut().slider_width = regler.clamp(80.0, 220.0);
            ui.add(egui::Slider::new(&mut p.kontext, 2048..=max).logarithmic(true).step_by(1024.0));
            let mut wahl = vec![(32_768, "32K"), (65_536, "64K"), (131_072, "128K")];
            wahl.retain(|(w, _)| *w <= max);
            segmente(ui, &mut p.kontext, &wahl);
        });
        zeile(ui, "Genauigkeit KV-Cache", |ui| {
            segmente(ui, &mut p.kv, &[("q4_0", "q4_0"), ("q8_0", "q8_0"), ("f16", "f16")])
                .on_hover_text("q8_0 ist der übliche Mittelweg. f16 braucht etwa doppelt so viel Grafikspeicher, q4_0 etwa halb so viel.");
        });
        zeile(ui, "Verteilung", |ui| {
            let wahl = [("auto", "Automatisch"), ("gpu", "Nur GPU"), ("cpu", "Nur CPU"), ("cache", "Experten-Cache")];
            segmente(ui, &mut p.modus, if a.ist_moe() { &wahl } else { &wahl[..3] });
        });
        if a.ist_moe() {
            experten_cache(ui, p, a.experten_mib as u32);
        }
        if a.hat_mtp {
            zeile(ui, "Schneller decodieren (MTP)", |ui| {
                segmente(ui, &mut p.mtp, &[("auto", "Auto"), ("an", "An"), ("aus", "Aus")]);
                if p.mtp != "aus" {
                    ui.add_space(8.0);
                    hinweis(ui, "Tiefe");
                    ui.add(egui::DragValue::new(&mut p.mtp_n).range(1..=4).speed(0.05));
                }
            });
        }
        if a.mmproj_mib > 0.0 {
            zeile(ui, "Bilder verstehen", |ui| {
                let mut an = !p.ohne_bild;
                if schalter(ui, &mut an, "").changed() {
                    p.ohne_bild = !an;
                }
                if an {
                    segmente(ui, &mut p.bild_ort, &[("auto", "Auto"), ("gpu", "GPU"), ("cpu", "CPU")]);
                }
            });
        }
    });
}

fn experten_cache(ui: &mut egui::Ui, p: &mut Profil, experten_mib: u32) {
    zeile(ui, "Cache-Größe", |ui| {
        let mut auto = p.cache_mib == 0;
        if schalter(ui, &mut auto, "automatisch").changed() {
            p.cache_mib = if auto { 0 } else { (experten_mib / 2).max(2000) };
        }
        if !auto {
            ui.add(egui::Slider::new(&mut p.cache_mib, 2000..=experten_mib.max(2001)).suffix(" MiB").step_by(256.0));
        }
    });
    zeile(ui, "CPU-Anteil bei Fehlgriff", |ui| {
        ui.add(egui::Slider::new(&mut p.cpu_share, 0.0..=1.0).step_by(0.05)).on_hover_text(
            "Anteil der Cache-Fehlgriffe, die die CPU rechnet, statt die Experten auf die GPU zu laden. In einer Reddit-Messung war 0,90 am besten.",
        );
    });
}

fn sampling(ui: &mut egui::Ui, p: &mut Profil, modell: &Modell) {
    let (art, temp) = if p.denken { ("mit Denken", p.parameter.temp) } else { ("ohne Denken", p.ohne_denken.temp) };
    klappkarte(ui, "Antwortverhalten", &format!("{art} · Temperatur {temp}"), true, |ui| {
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
        feldgruppe(ui, |ui| {
            let (mit, ohne) = (&mut p.parameter, &mut p.ohne_denken);
            let (temp, top_p, top_k, min_p, presence) = if p.denken {
                (&mut mit.temp, &mut mit.top_p, &mut mit.top_k, &mut mit.min_p, &mut mit.presence_penalty)
            } else {
                (&mut ohne.temp, &mut ohne.top_p, &mut ohne.top_k, &mut ohne.min_p, &mut ohne.presence_penalty)
            };
            zahl_feld(ui, "Temperatur", temp, 0.0, 2.0, 0.01);
            zahl_feld(ui, "Top-P", top_p, 0.0, 1.0, 0.01);
            zahl_feld(ui, "Top-K", top_k, 0, 200, 0.2);
            zahl_feld(ui, "Min-P", min_p, 0.0, 1.0, 0.01);
            zahl_feld(ui, "Presence", presence, 0.0, 2.0, 0.01);
            if p.denken {
                zahl_feld(ui, "Repeat", &mut mit.repeat_penalty, 0.5, 2.0, 0.01);
                zahl_feld(ui, "Frequency", &mut mit.frequency_penalty, 0.0, 2.0, 0.01);
            }
        });
    });
}

fn engram(ui: &mut egui::Ui, p: &mut Profil, a: &Analyse) {
    let titel_von = |wunsch: &str| engram_waehlen(&a.engramme, wunsch).map(|e| e.titel()).unwrap_or_default();
    klappkarte(ui, "Engram", &titel_von(&p.engram), false, |ui| {
        hinweis(
            ui,
            "Die n-Gramm-Tabelle braucht keinen Grafikspeicher. Genauere Fassungen bleiben näher am Original \
             (KLD, kleiner ist besser; Werte von Unsloth).",
        );
        ui.radio_value(&mut p.engram, "auto".into(), format!("Automatisch, die genaueste ({})", titel_von("auto")));
        for e in &a.engramme {
            let kld = e.kld().map(|k| format!(" · KLD {k:.4}")).unwrap_or_default();
            ui.radio_value(&mut p.engram, e.schluessel.clone(), format!("{} · {} GB{kld}", e.titel(), gb(e.mib)));
        }
        ui.add_space(4.0);
        zeile(ui, "Ablage", |ui| {
            segmente(ui, &mut p.engram_ablage, &[("ssd", "SSD, bei Bedarf lesen"), ("ram", "Ganz in den RAM")])
                .on_hover_text("SSD kostet keinen RAM. Im RAM ist es etwas schneller, belegt aber die volle Größe.");
        });
    });
}

fn erweitert(ui: &mut egui::Ui, p: &mut Profil) {
    let kurz = format!("Port {} · {} Threads · Batch {}", p.port, p.parameter.threads, p.parameter.batch);
    klappkarte(ui, "Erweitert", &kurz, false, |ui| {
        feldgruppe(ui, |ui| {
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
            segmente(ui, &mut p.parameter.flash, &[("auto", "Auto"), ("on", "An"), ("off", "Aus")]);
        });
        zeile(ui, "Weitere Argumente", |ui| {
            let breite = ui.available_width();
            textfeld(ui, &mut p.extra, breite, "z. B. --cache-reuse 256");
        });
    });
}

fn befehl(ui: &mut egui::Ui, modell: &Modell, a: &Analyse, p: &Profil, plan: &Plan) {
    let Some(server) = llamacpp::server_finden() else { return };
    klappkarte(ui, "Befehl", "so wird llama-server gestartet", false, |ui| {
        let text = startbefehl::als_text(&server, &startbefehl::bauen(modell, a, p, plan, konfig::einstellungen_laden().websuche));
        ui.add(egui::Label::new(fest(&text)).wrap());
        if knopf(ui, true, None, "Kopieren").clicked() {
            ui.ctx().copy_text(text);
        }
    });
}
