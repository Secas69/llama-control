//! Reiter von LiteLLM: Uebersicht mit Update, Modelle, Anbieter, Schluessel.

use super::{Dienste, knopfleiste};
use crate::kern::Geteilt;
use crate::konfig::{self, Einstellungen};
use crate::litellm::MINDESTALTER_TAGE;
use crate::ui::elemente::*;
use crate::{comfy, litellm, system, weiche};
use eframe::egui::{self, Color32, RichText};
use serde_json::{Value, json};

impl Dienste {
    pub(super) fn litellm_kopf(&mut self, ui: &mut egui::Ui, z: &Geteilt, einst: &mut Einstellungen) {
        let pid = litellm::pid();
        ui.horizontal(|ui| {
            ui.heading(RichText::new("LiteLLM").strong());
            punkt(ui, if pid.is_some() { GRUEN } else { Color32::GRAY });
            ui.label(match pid {
                Some(p) => format!("läuft · http://127.0.0.1:{} · PID {p}", einst.litellm_port),
                None => "gestoppt".into(),
            });
        });
        ui.horizontal(|ui| {
            let frei = self.frei();
            if ui.add_enabled(frei, egui::Button::new(if pid.is_some() { "Neu starten" } else { "Starten" })).clicked() {
                self.hintergrund("LiteLLM startet …", z, |z| {
                    litellm::neu_starten(z);
                    std::thread::sleep(std::time::Duration::from_secs(1));
                    if litellm::pid().is_some() {
                        Ok("LiteLLM gestartet.".into())
                    } else {
                        Err("LiteLLM läuft nicht – siehe Protokoll.".into())
                    }
                });
            }
            if ui.add_enabled(pid.is_some() && frei, egui::Button::new("Anhalten")).clicked() {
                litellm::anhalten(z);
            }
            let mut mit = einst.litellm;
            if ui.checkbox(&mut mit, "Mit Llama Control starten").changed() {
                *einst = konfig::einstellungen_aendern(|e| e.litellm = mit);
            }
            if ui.button("Ordner öffnen").clicked() {
                let _ = std::process::Command::new("explorer").arg(litellm::ordner()).spawn();
            }
        });
    }

    pub(super) fn litellm_uebersicht(&mut self, ui: &mut egui::Ui, z: &Geteilt, einst: &Einstellungen) {
        // ---- Version und Update
        titel(ui, "Version");
        let installiert = self.installiert.lock().unwrap().clone();
        ui.horizontal(|ui| {
            ui.label(format!("Installiert: {}", installiert.clone().unwrap_or_else(|| "?".into())));
            if let Some(n) = self.litellm_update() {
                ui.label(RichText::new(format!("{n} ist verfügbar")).color(AKZENT).strong());
            }
            if ui.button("Versionen neu abrufen").clicked() {
                let v = self.versionen.clone();
                *v.lock().unwrap() = None;
                std::thread::spawn(move || *v.lock().unwrap() = Some(litellm::versionen()));
            }
        });
        let versionen = self.versionen.lock().unwrap().clone();
        match versionen {
            Some(Err(e)) => {
                ui.label(RichText::new(format!("PyPI nicht erreichbar: {e}")).color(ROT));
            }
            Some(Ok(liste)) if !liste.is_empty() => {
                let empfohlen = litellm::empfohlen(&liste).map(|v| v.nummer.clone());
                if self.wahl_version.is_empty() {
                    self.wahl_version = empfohlen.clone().unwrap_or_else(|| liste[0].nummer.clone());
                }
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt("litellm_version").selected_text(&self.wahl_version).width(220.0).show_ui(ui, |ui| {
                        for litellm::Version { nummer: v, datum, alter_tage } in &liste {
                            let mut text = format!("{v}   {datum} ({alter_tage} Tage)");
                            if Some(v) == empfohlen.as_ref() {
                                text += "  empfohlen";
                            }
                            if Some(v) == installiert.as_ref() {
                                text += "  installiert";
                            }
                            ui.selectable_value(&mut self.wahl_version, v.clone(), text);
                        }
                    });
                    let frei = self.frei();
                    let gleich = Some(&self.wahl_version) == installiert.as_ref();
                    if ui.add_enabled(frei && !gleich, egui::Button::new("Installieren")).clicked() {
                        let v = self.wahl_version.clone();
                        let inst = self.installiert.clone();
                        self.hintergrund(&format!("LiteLLM {v} wird installiert (pip) …"), z, move |z| {
                            let r = litellm::installieren(&v, z);
                            *inst.lock().unwrap() = litellm::version_installiert();
                            r
                        });
                    }
                });
                let alter = liste.iter().find(|v| v.nummer == self.wahl_version).map_or(0, |v| v.alter_tage);
                if alter < MINDESTALTER_TAGE {
                    ui.label(
                        RichText::new(format!(
                            "Diese Version ist erst {alter} Tage alt. Verseuchte Versionen (März 2026) wurden binnen Stunden entdeckt – empfohlen sind Versionen ab {MINDESTALTER_TAGE} Tagen."
                        ))
                        .color(GELB)
                        .small(),
                    );
                }
                hinweis(ui, "Nach jedem Update wird das venv auf fremde .pth-Dateien geprüft; dann bleibt LiteLLM aus.");
            }
            Some(Ok(_)) => {
                ui.label("Keine Versionen gefunden.");
            }
            None => {}
        }
        let fremd = litellm::verdaechtige_pth();
        if !fremd.is_empty() {
            ui.label(RichText::new(format!("Achtung: unbekannte .pth-Dateien im venv: {}", fremd.join(", "))).color(ROT).strong());
        }

        // ---- Zugang fuer OpenCode
        ui.add_space(10.0);
        titel(ui, "Zugang");
        egui::Grid::new("zugang").num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
            ui.label("Adresse");
            ui.label(RichText::new(format!("http://127.0.0.1:{}", einst.litellm_port)).monospace());
            ui.end_row();
            ui.label("Schlüssel");
            let gesetzt = litellm::umgebung().contains_key(litellm::MASTER_KEY);
            ui.label(if gesetzt { "LITELLM_MASTER_KEY (Reiter „Schlüssel“)" } else { "fehlt – LiteLLM startet ohne nicht" });
            ui.end_row();
            ui.label("Weiche");
            ui.label(RichText::new(format!("http://127.0.0.1:{}/v1", einst.weiche_port)).monospace());
            ui.end_row();
        });

        // ---- Kurzueberblick
        ui.add_space(10.0);
        let konf: Value =
            std::fs::read_to_string(litellm::config_pfad()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null);
        let liste = konf.get("model_list").and_then(|l| l.as_array()).cloned().unwrap_or_default();
        let zaehle = |art: &str| liste.iter().filter(|m| m.pointer("/model_info/mode").and_then(|v| v.as_str()) == Some(art)).count();
        ui.label(format!(
            "{} Modelle in LiteLLM: {} Chat, {} Embedding, {} Bild – Einzelheiten im Reiter „Modelle“.",
            liste.len(),
            zaehle("chat"),
            zaehle("embedding"),
            zaehle("image_generation")
        ));
    }

    /// Reiter „Modelle“: lokale Modelle und je Anbieter eine Tabelle
    pub(super) fn litellm_modelle(&mut self, ui: &mut egui::Ui, z: &Geteilt) {
        hinweis(
            ui,
            "„Name in OpenCode“ ist der Name, den LiteLLM weitergibt (OpenCode zeigt ihn als litellm/<Name>). \
                 Blasse Haken sind automatisch erkannt; ein Klick legt den Wert fest.",
        );
        ui.add_space(6.0);

        // ---- lokale Modelle
        titel(ui, "Lokale Modelle (llama.cpp über die Weiche)");
        {
            let (d, geaendert) = self.modelle.bearbeiten(konfig::modelle_laden);
            egui::Grid::new("lokal_tabelle").striped(true).num_columns(7).spacing([12.0, 4.0]).show(ui, |ui| {
                for k in ["An", "Modell", "Name in OpenCode", "Kontext", "Werkzeuge", "Denken", "Bilder"] {
                    ui.label(RichText::new(k).small().strong());
                }
                ui.end_row();
                for m in d.modelle.iter_mut() {
                    let vorhanden = std::path::Path::new(&m.datei).exists();
                    let mut an = m.litellm != Some(false);
                    if ui.checkbox(&mut an, "").changed() {
                        m.litellm = if an { None } else { Some(false) };
                        *geaendert = true;
                    }
                    let mut titel = RichText::new(m.anzeige());
                    if !vorhanden {
                        titel = titel.weak().italics();
                    }
                    ui.label(titel).on_hover_text(if vorhanden { m.datei.clone() } else { format!("Datei fehlt: {}", m.datei) });
                    let mut name = litellm::name_lokal(m);
                    if ui.add(egui::TextEdit::singleline(&mut name).desired_width(240.0)).changed() {
                        m.litellm_name = Some(name);
                        *geaendert = true;
                    }
                    ui.label(format!("{}K", m.kontext / 1024)).on_hover_text("Kontext aus modelle.json (wie beim Start)");
                    let gguf = weiche::faehigkeiten_gguf(&m.id).unwrap_or_default();
                    if let Some(w) = schalter(ui, m.werkzeuge.unwrap_or(gguf.werkzeuge), m.werkzeuge.is_some()) {
                        m.werkzeuge = if w == gguf.werkzeuge { None } else { Some(w) };
                        *geaendert = true;
                    }
                    if let Some(w) = schalter(ui, m.denken.unwrap_or(gguf.denken), m.denken.is_some()) {
                        m.denken = if w == gguf.denken { None } else { Some(w) };
                        *geaendert = true;
                    }
                    ui.label(if m.mmproj.is_some() { "ja" } else { "" }).on_hover_text("ergibt sich aus dem Bildteil (mmproj)");
                    ui.end_row();
                }
            });
        }

        // ---- Anbieter-Modelle
        {
            let (datei, geaendert) = self.anbieter.bearbeiten(litellm::anbieter_laden);
            for a in datei.anbieter.iter_mut() {
                ui.add_space(12.0);
                ui.label(RichText::new(format!("{} ({})", a.name, a.base_url)).strong());
                let gemeldet = litellm::geholt(&a.name);
                let mut ids = gemeldet.clone();
                for k in a.modelle.keys() {
                    if !ids.contains(k) {
                        ids.push(k.clone());
                    }
                }
                ids.sort_by_key(|s| s.to_lowercase());
                if ids.is_empty() {
                    ui.label(RichText::new("Noch keine Modelle – LiteLLM einmal starten, dann holt Llama Control die Liste.").weak());
                    continue;
                }
                egui::Grid::new(format!("anbieter_tabelle_{}", a.name)).striped(true).num_columns(8).spacing([12.0, 4.0]).show(ui, |ui| {
                    for k in ["An", "Modell bei Anbieter", "Name in OpenCode", "Art", "Kontext", "Werkzeuge", "Denken", "Bilder"] {
                        ui.label(RichText::new(k).small().strong());
                    }
                    ui.end_row();
                    for id in &ids {
                        let info = litellm::modell_info(a, id);
                        let eigen = a.modelle.get(id).cloned().unwrap_or_default();
                        let mut neu = eigen.clone();
                        let mut an = info.get("aus").and_then(|v| v.as_bool()) != Some(true);
                        if ui.checkbox(&mut an, "").changed() {
                            if an {
                                neu.remove("aus");
                            } else {
                                neu.insert("aus".into(), json!(true));
                            }
                        }
                        let mut titel = RichText::new(id);
                        if !gemeldet.contains(id) {
                            titel = titel.weak().italics();
                        }
                        ui.label(titel).on_hover_text(if gemeldet.contains(id) {
                            "vom Anbieter gemeldet"
                        } else {
                            "zur Zeit nicht gemeldet"
                        });
                        let mut name = litellm::name_anbieter(a, id);
                        if ui.add(egui::TextEdit::singleline(&mut name).desired_width(220.0)).changed() {
                            neu.insert("litellm_name".into(), json!(name));
                        }
                        let art = info.get("mode").and_then(|v| v.as_str()).unwrap_or("chat").to_string();
                        let mut wahl = art.clone();
                        egui::ComboBox::from_id_salt(format!("art_{}_{id}", a.name))
                            .selected_text(litellm::ARTEN.iter().find(|x| x.0 == wahl).map(|x| x.1).unwrap_or("?"))
                            .width(100.0)
                            .show_ui(ui, |ui| {
                                for (k, n) in litellm::ARTEN {
                                    ui.selectable_value(&mut wahl, k.to_string(), *n);
                                }
                            });
                        if wahl != art {
                            if wahl == litellm::art_raten(id) {
                                neu.remove("mode");
                            } else {
                                neu.insert("mode".into(), json!(wahl));
                            }
                        }
                        let mut kontext = info.get("max_input_tokens").and_then(|v| v.as_u64()).unwrap_or(0) as u32 / 1024;
                        if ui.add(egui::DragValue::new(&mut kontext).range(0..=4096).suffix("K")).on_hover_text("0 = unbekannt").changed() {
                            if kontext == 0 {
                                neu.remove("max_input_tokens");
                            } else {
                                neu.insert("max_input_tokens".into(), json!(kontext * 1024));
                            }
                        }
                        let chat = art == "chat";
                        for (k, extra) in [("supports_function_calling", Some("supports_tool_choice")), ("supports_reasoning", None)] {
                            if chat {
                                let w = info.get(k).and_then(|v| v.as_bool()).unwrap_or(false);
                                if let Some(w) = schalter(ui, w, eigen.contains_key(k)) {
                                    neu.insert(k.into(), json!(w));
                                    if let Some(e) = extra {
                                        neu.insert(e.into(), json!(w));
                                    }
                                }
                            } else {
                                ui.label("");
                            }
                        }
                        let w = info.get("supports_vision").and_then(|v| v.as_bool()).unwrap_or(false);
                        if let Some(w) = schalter(ui, w, eigen.contains_key("supports_vision")) {
                            neu.insert("supports_vision".into(), json!(w));
                        }
                        ui.end_row();
                        if neu != eigen {
                            if neu.is_empty() {
                                a.modelle.remove(id);
                            } else {
                                a.modelle.insert(id.clone(), neu);
                            }
                            *geaendert = true;
                        }
                    }
                });
            }
        }

        // ---- Bildmodelle (Namen und An/Aus; Einzelheiten unter ComfyUI)
        ui.add_space(12.0);
        titel(ui, "Bildmodelle (ComfyUI über die Weiche)");
        {
            let (b, geaendert) = self.bilder.bearbeiten(comfy::bilder_laden);
            egui::Grid::new("bild_tabelle").striped(true).num_columns(3).spacing([12.0, 4.0]).show(ui, |ui| {
                for k in ["Bildmodell", "Name in OpenCode", ""] {
                    ui.label(RichText::new(k).small().strong());
                }
                ui.end_row();
                for m in b.bildmodelle.iter_mut() {
                    ui.label(&m.name);
                    let mut name = litellm::name_bild(m);
                    if ui.add(egui::TextEdit::singleline(&mut name).desired_width(220.0)).changed() {
                        m.litellm_name = name;
                        *geaendert = true;
                    }
                    hinweis(ui, "OpenCode zeigt keine Bildmodelle; andere Programme rufen sie über /v1/images/generations");
                    ui.end_row();
                }
            });
        }

        self.abschluss(ui, z);
    }

    /// Reiter „Anbieter“: je Anbieter ein Formular
    pub(super) fn litellm_anbieter(&mut self, ui: &mut egui::Ui, z: &Geteilt) {
        hinweis(
            ui,
            "Cloud-Anbieter mit OpenAI-kompatibler Schnittstelle. Bei „Modelle automatisch holen“ fragt Llama Control beim Start, \
                 bei „Neu einlesen“ und alle 6 Stunden die Liste ab; einzelne Modelle stellst du im Reiter „Modelle“ ein.",
        );
        let mut env_namen: Vec<String> =
            litellm::env_datei().into_keys().chain(system::schluessel_variablen()).filter(|k| k != litellm::MASTER_KEY).collect();
        env_namen.sort();
        env_namen.dedup();
        let mut weg = None;
        {
            let (datei, geaendert) = self.anbieter.bearbeiten(litellm::anbieter_laden);
            for (i, a) in datei.anbieter.iter_mut().enumerate() {
                ui.add_space(8.0);
                kasten(ui, |ui| {
                    egui::Grid::new(format!("anbieter_form_{i}")).num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
                        ui.label("Name");
                        *geaendert |= ui
                            .add(egui::TextEdit::singleline(&mut a.name).desired_width(260.0))
                            .on_hover_text("wird Teil der Modellnamen, z. B. anbieter/modell")
                            .changed();
                        ui.end_row();
                        ui.label("Adresse");
                        *geaendert |=
                            ui.add(egui::TextEdit::singleline(&mut a.base_url).desired_width(420.0).hint_text("https://…/v1")).changed();
                        ui.end_row();
                        ui.label("Schlüssel");
                        ui.horizontal(|ui| {
                            egui::ComboBox::from_id_salt(format!("anbieter_env_{i}"))
                                .selected_text(if a.schluessel_env.is_empty() { "– keiner –" } else { a.schluessel_env.as_str() })
                                .width(240.0)
                                .show_ui(ui, |ui| {
                                    *geaendert |= ui.selectable_value(&mut a.schluessel_env, String::new(), "– keiner –").changed();
                                    for n in &env_namen {
                                        *geaendert |= ui.selectable_value(&mut a.schluessel_env, n.clone(), n).changed();
                                    }
                                });
                            let da = !a.schluessel_env.is_empty() && litellm::umgebung().contains_key(&a.schluessel_env);
                            if !a.schluessel_env.is_empty() {
                                ui.label(
                                    RichText::new(if da { "vorhanden" } else { "fehlt – im Reiter „Schlüssel“ eintragen" })
                                        .color(if da { GRUEN } else { ROT })
                                        .small(),
                                );
                            }
                        });
                        ui.end_row();
                        ui.label("Modelle");
                        ui.horizontal(|ui| {
                            *geaendert |= ui.checkbox(&mut a.modelle_holen, "automatisch holen").changed();
                            let anzahl = litellm::geholt(&a.name).len();
                            if anzahl > 0 {
                                ui.label(RichText::new(format!("zuletzt {anzahl} gemeldet")).weak().small());
                            }
                        });
                        ui.end_row();
                        ui.label("Vorgabe");
                        ui.horizontal(|ui| {
                            for (k, text) in [
                                ("supports_function_calling", "Werkzeuge"),
                                ("supports_reasoning", "Denken"),
                                ("supports_vision", "Bilder"),
                            ] {
                                let mut w = a.standard.get(k).and_then(|v| v.as_bool()).unwrap_or(false);
                                if ui
                                    .checkbox(&mut w, text)
                                    .on_hover_text(
                                        "gilt für alle Chat-Modelle dieses Anbieters, solange im Reiter „Modelle“ nichts anderes steht",
                                    )
                                    .changed()
                                {
                                    a.standard.insert(k.into(), json!(w));
                                    if k == "supports_function_calling" {
                                        a.standard.insert("supports_tool_choice".into(), json!(w));
                                    }
                                    *geaendert = true;
                                }
                            }
                        });
                        ui.end_row();
                    });
                    ui.add_space(4.0);
                    if ui.small_button("Anbieter entfernen").clicked() {
                        weg = Some(i);
                    }
                });
            }
            if let Some(i) = weg {
                datei.anbieter.remove(i);
                *geaendert = true;
            }
            ui.add_space(8.0);
            if ui.button("Anbieter hinzufügen").clicked() {
                datei.anbieter.push(litellm::Anbieter {
                    name: "neu".into(),
                    modelle_holen: true,
                    standard: [("supports_function_calling".to_string(), json!(true)), ("supports_tool_choice".to_string(), json!(true))]
                        .into_iter()
                        .collect(),
                    ..Default::default()
                });
                *geaendert = true;
            }
        }
        self.abschluss(ui, z);
    }

    /// Reiter „Schlüssel“: je Schlüssel eine Karte
    pub(super) fn litellm_schluessel(&mut self, ui: &mut egui::Ui, z: &Geteilt) {
        hinweis(
            ui,
            "Schlüssel liegen in der .env im LiteLLM-Ordner. Gibt es eine gleichnamige Windows-Benutzervariable, gilt diese; \
                 LiteLLM liest sie bei jedem Start frisch.",
        );
        let anbieter = litellm::anbieter_laden().anbieter;
        let mut weg = None;
        {
            let (zeilen, geaendert) = self.env.bearbeiten(env_zeilen);
            for (i, (k, v)) in zeilen.iter_mut().enumerate() {
                ui.add_space(8.0);
                kasten(ui, |ui| {
                    let zweck = if k == litellm::MASTER_KEY {
                        "Zugang zu LiteLLM selbst – OpenCode schickt ihn als LITELLM_API_KEY mit".to_string()
                    } else {
                        let nutzer: Vec<String> = anbieter.iter().filter(|a| a.schluessel_env == *k).map(|a| a.name.clone()).collect();
                        if nutzer.is_empty() {
                            "von keinem Anbieter benutzt".into()
                        } else {
                            format!("Schlüssel für {}", nutzer.join(", "))
                        }
                    };
                    let windows = system::benutzer_variable(k);
                    ui.horizontal(|ui| {
                        if k.is_empty() || self.neu_index == Some(i) {
                            *geaendert |= ui
                                .add(
                                    egui::TextEdit::singleline(k)
                                        .desired_width(260.0)
                                        .hint_text("NAME_DES_SCHLUESSELS")
                                        .font(egui::TextStyle::Monospace),
                                )
                                .changed();
                        } else {
                            ui.label(RichText::new(k.as_str()).monospace().strong());
                        }
                        let (farbe, quelle) = match (&windows, v.is_empty()) {
                            (Some(_), _) => (GRUEN, "aus Windows-Variable"),
                            (None, false) => (GRUEN, "aus .env"),
                            (None, true) => (ROT, "fehlt"),
                        };
                        punkt(ui, farbe);
                        ui.label(RichText::new(quelle).small());
                    });
                    ui.label(RichText::new(zweck).small().weak());
                    ui.add_space(4.0);
                    if windows.is_some() {
                        ui.label(
                            RichText::new(
                                "Die Windows-Benutzervariable hat Vorrang; ändern in den Windows-Einstellungen („Umgebungsvariablen“).",
                            )
                            .small(),
                        );
                    }
                    ui.horizontal(|ui| {
                        let zeigen = self.env_zeigen.contains(&i);
                        *geaendert |= ui
                            .add_sized(
                                [ui.available_width() - 110.0, 24.0],
                                egui::TextEdit::singleline(v)
                                    .password(!zeigen)
                                    .font(egui::TextStyle::Monospace)
                                    .hint_text("Wert in der .env"),
                            )
                            .changed();
                        if ui.button(if zeigen { "Verbergen" } else { "Anzeigen" }).clicked() {
                            if zeigen {
                                self.env_zeigen.retain(|x| *x != i);
                            } else {
                                self.env_zeigen.push(i);
                            }
                        }
                    });
                    if k != litellm::MASTER_KEY && ui.small_button("Schlüssel entfernen").clicked() {
                        weg = Some(i);
                    }
                });
            }
            if let Some(i) = weg {
                zeilen.remove(i);
                // die Nummern dahinter verschieben sich: sonst stuende ein anderer Schluessel offen da
                self.env_zeigen.clear();
                self.neu_index = None;
                *geaendert = true;
            }
            ui.add_space(8.0);
            if ui.button("Schlüssel hinzufügen").clicked() {
                zeilen.push((String::new(), String::new()));
                self.neu_index = Some(zeilen.len() - 1);
                *geaendert = true;
            }
        }
        let (speichern, verwerfen) = knopfleiste(ui, self.env.geaendert);
        if verwerfen {
            self.schluessel_zuruecksetzen();
        }
        if speichern {
            let mut text = String::from("# Schluessel fuer LiteLLM (von Llama Control beim Start uebergeben)\n");
            let (zeilen, _) = self.env.bearbeiten(env_zeilen);
            for (k, v) in zeilen.iter().filter(|(k, v)| !k.trim().is_empty() && !v.trim().is_empty()) {
                text += &format!("{}={}\n", k.trim(), v.trim());
            }
            match konfig::text_speichern(&litellm::env_pfad(), &text) {
                Ok(()) => {
                    self.schluessel_zuruecksetzen();
                    self.uebernehmen(z, "Schlüssel gespeichert");
                }
                Err(e) => self.melden(Err(format!("Nicht gespeichert: {e}"))),
            }
        }
    }

    fn schluessel_zuruecksetzen(&mut self) {
        self.env.verwerfen();
        self.env_zeigen.clear();
        self.neu_index = None;
    }
}

/// Haken; blass, solange der Wert nur automatisch erkannt ist. Gibt den neuen Wert nach einem Klick.
fn schalter(ui: &mut egui::Ui, mut wert: bool, gesetzt: bool) -> Option<bool> {
    let r = ui.scope(|ui| {
        if !gesetzt {
            ui.set_opacity(0.55);
        }
        ui.checkbox(&mut wert, "")
    });
    let r = r.inner.on_hover_text(if gesetzt { "von Hand festgelegt" } else { "automatisch erkannt" });
    r.changed().then_some(wert)
}

/// Zeilen der .env; Schluessel, die gebraucht werden, stehen immer dabei
fn env_zeilen() -> Vec<(String, String)> {
    let mut zeilen: Vec<(String, String)> = litellm::env_datei().into_iter().collect();
    let anbieter = litellm::anbieter_laden().anbieter;
    let noetig = anbieter.iter().map(|a| a.schluessel_env.as_str()).filter(|s| !s.is_empty());
    for n in std::iter::once(litellm::MASTER_KEY).chain(noetig) {
        if !zeilen.iter().any(|(k, _)| k == n) {
            zeilen.push((n.to_string(), String::new()));
        }
    }
    zeilen
}
