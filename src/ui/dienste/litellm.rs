//! Reiter von LiteLLM: Uebersicht mit Update, Modelle, Anbieter, Schluessel.

use super::Dienste;
use crate::kern::Geteilt;
use crate::konfig::{self, Einstellungen};
use crate::litellm::{self, Anbieter, MINDESTALTER_TAGE};
use crate::ui::elemente::*;
use crate::ui::ordner::{OrdnerWahl, Zweck};
use crate::{comfy, system, weiche};
use eframe::egui::{self, RichText};
use serde_json::{Value, json};

/// Breite des Felds „Name in OpenCode“
const NAME_BREITE: f32 = 320.0;
/// Breite der Modellnamen in den Tabellen; laengere enden mit …
const MODELL_BREITE: f32 = 270.0;

impl Dienste {
    pub(super) fn litellm_kopf(&mut self, ui: &mut egui::Ui, z: &Geteilt, einst: &Einstellungen) {
        let pid = litellm::pid();
        let stand = match pid {
            Some(p) => format!("läuft unter http://127.0.0.1:{} · Prozess {p}", einst.litellm_port),
            None => "gestoppt".into(),
        };
        let frei = self.litellm_vorgang.frei();
        self.dienst_kopf(ui, "LiteLLM", if pid.is_some() { Ton::Gut } else { Ton::Aus }, &stand, |d, ui| {
            let mut starten = false;
            if pid.is_some() {
                if knopf(ui, frei, Some(symbol::STOPP), "Stopp").clicked() {
                    litellm::anhalten(z);
                }
                starten |= knopf(ui, frei, Some(symbol::NEU_LADEN), "Neu starten").clicked();
            } else {
                starten |= hauptknopf(ui, frei, symbol::START, "Starten").clicked();
            }
            if starten {
                d.hintergrund("LiteLLM startet …", z, |z| {
                    litellm::neu_starten(z);
                    std::thread::sleep(std::time::Duration::from_secs(1));
                    if litellm::pid().is_some() {
                        Ok("LiteLLM ist gestartet.".into())
                    } else {
                        Err("LiteLLM läuft nicht, siehe Protokoll.".into())
                    }
                });
            }
            if symbolknopf(ui, true, symbol::ORDNER, "LiteLLM-Ordner öffnen").clicked() {
                let _ = std::process::Command::new("explorer").arg(litellm::ordner()).spawn();
            }
        });
    }

    /// Erstinstallation oder Ordner angeben; auch im Schritt der Einrichtung
    pub fn litellm_einrichten(&mut self, ui: &mut egui::Ui, z: &Geteilt, ordner: &mut OrdnerWahl, haupt: bool) {
        if litellm::eingerichtet() {
            let v = self.installiert.lock().unwrap().clone().unwrap_or_default();
            hinweis(ui, format!("LiteLLM {v} in {}", litellm::ordner().display()));
        } else {
            let frei = self.litellm_vorgang.frei() && ordner.frei();
            let w = installzeile(ui, frei, haupt, &litellm::ordner(), "etwa 1 GB, bringt sein eigenes Python mit");
            if w.installieren {
                let (z, installiert) = (z.clone(), self.installiert.clone());
                self.litellm_vorgang.starten("LiteLLM wird vorbereitet …", move |v| {
                    let r = litellm::einrichten(v, &z);
                    let jetzt = litellm::version_installiert();
                    *installiert.lock().unwrap() = jetzt;
                    r
                });
            }
            if w.anderer_ordner {
                ordner.oeffnen(Zweck::LiteLLM);
            }
        }
        vorgang_zeile(ui, &self.litellm_vorgang);
    }

    /// Nach der Wahl eines anderen Ordners: Entwuerfe gehoeren zum alten, vorhandenes LiteLLM starten
    pub fn litellm_ordner_gewaehlt(&mut self, z: &Geteilt) {
        self.anbieter.verwerfen();
        self.schluessel_verwerfen();
        if !litellm::eingerichtet() {
            self.litellm_vorgang.melden(Ok("Dort liegt noch kein LiteLLM, „Installieren“ legt es dort an.".into()));
            return;
        }
        let (z, installiert) = (z.clone(), self.installiert.clone());
        self.litellm_vorgang.starten("LiteLLM startet …", move |_| {
            let jetzt = litellm::version_installiert();
            *installiert.lock().unwrap() = jetzt;
            litellm::neu_starten(&z);
            Ok("Vorhandenes LiteLLM wird benutzt.".into())
        });
    }

    pub(super) fn litellm_uebersicht(&mut self, ui: &mut egui::Ui, z: &Geteilt, einst: &mut Einstellungen) {
        let fremd = litellm::verdaechtige_pth();
        if !fremd.is_empty() {
            karte(ui, |ui| {
                meldung(ui, Ton::Fehler, format!("Achtung, unbekannte .pth-Dateien im venv: {}", fremd.join(", ")));
            });
        }
        karte(ui, |ui| {
            titel(ui, "Zugang für OpenCode und andere Programme");
            zeile(ui, "Adresse", |ui| {
                ui.label(RichText::new(format!("http://127.0.0.1:{}", einst.litellm_port)).monospace());
            });
            zeile(ui, "Schlüssel", |ui| {
                if litellm::umgebung().contains_key(litellm::MASTER_KEY) {
                    ui.label("LITELLM_MASTER_KEY, zu finden im Reiter „Schlüssel“");
                } else {
                    meldung(ui, Ton::Fehler, "fehlt, ohne ihn startet LiteLLM nicht");
                }
            });
            zeile(ui, "Modelle", |ui| {
                let konf: Option<Value> = std::fs::read_to_string(litellm::config_pfad()).ok().and_then(|t| serde_json::from_str(&t).ok());
                let liste = konf.as_ref().and_then(|k| k.get("model_list")).and_then(|l| l.as_array()).map_or(&[][..], Vec::as_slice);
                let art = |m: &Value, art: &str| m.pointer("/model_info/mode").and_then(|v| v.as_str()) == Some(art);
                let zahl = |a: &str| liste.iter().filter(|m| art(m, a)).count();
                let (chat, embedding, bild) = (zahl("chat"), zahl("embedding"), zahl("image_generation"));
                ui.label(format!("{} insgesamt: {chat} Chat, {embedding} Embedding, {bild} Bild", liste.len()));
            });
            ui.add_space(4.0);
            let mut mit = einst.litellm;
            if schalter(ui, &mut mit, "LiteLLM mit Llama Control starten").changed() {
                *einst = konfig::einstellungen_aendern(|e| e.litellm = mit);
            }
        });
        self.litellm_version(ui, z);
    }

    fn litellm_version(&mut self, ui: &mut egui::Ui, z: &Geteilt) {
        let installiert = self.installiert.lock().unwrap().clone();
        let update = self.litellm_update();
        let versionen = self.versionen.lock().unwrap().clone();
        karte(ui, |ui| {
            ui.horizontal(|ui| {
                titel(ui, "Version");
                rechts(ui, |ui| {
                    if symbolknopf(ui, true, symbol::NEU_LADEN, "Versionen neu abrufen").clicked() {
                        let v = self.versionen.clone();
                        std::thread::spawn(move || {
                            let liste = litellm::versionen();
                            *v.lock().unwrap() = Some(liste);
                        });
                    }
                });
            });
            let empfohlen = match &versionen {
                Some(Ok(l)) => litellm::empfohlen(l).map(|v| v.nummer.clone()),
                _ => None,
            };
            zeile(ui, "Installiert", |ui| {
                ui.label(fett(installiert.clone().unwrap_or_else(|| "nicht gefunden".into())));
                if let Some(n) = &update {
                    meldung(ui, Ton::Akzent, format!("{n} ist verfügbar"));
                } else if empfohlen.is_some() && empfohlen == installiert {
                    hinweis(ui, "das ist die empfohlene Version");
                }
            });
            let liste = match &versionen {
                Some(Ok(l)) if !l.is_empty() => l,
                Some(Err(e)) => {
                    meldung(ui, Ton::Fehler, format!("PyPI nicht erreichbar: {e}"));
                    return;
                }
                _ => return,
            };
            if self.wahl_version.is_empty() {
                self.wahl_version = empfohlen.clone().unwrap_or_else(|| liste[0].nummer.clone());
            }
            zeile(ui, "Version wählen", |ui| {
                egui::ComboBox::from_id_salt("litellm_version").selected_text(&self.wahl_version).width(220.0).show_ui(ui, |ui| {
                    for litellm::Version { nummer: v, datum, alter_tage } in liste {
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
                let neu = Some(&self.wahl_version) != installiert.as_ref();
                let an = self.litellm_vorgang.frei() && neu;
                let geklickt = if update.is_some() && neu {
                    hauptknopf(ui, an, symbol::HERUNTERLADEN, "Installieren").clicked()
                } else {
                    knopf(ui, an, None, "Installieren").clicked()
                };
                if geklickt {
                    let v = self.wahl_version.clone();
                    let inst = self.installiert.clone();
                    self.hintergrund(&format!("LiteLLM {v} wird installiert …"), z, move |z| {
                        let r = litellm::installieren(&v, z);
                        let jetzt = litellm::version_installiert();
                        *inst.lock().unwrap() = jetzt;
                        r
                    });
                }
            });
            let alter = liste.iter().find(|v| v.nummer == self.wahl_version).map_or(0, |v| v.alter_tage);
            if alter < MINDESTALTER_TAGE {
                let text = format!("Diese Version ist erst {alter} Tage alt. Empfohlen sind Versionen ab {MINDESTALTER_TAGE} Tagen.");
                meldung(ui, Ton::Warnung, text);
            }
            hinweis(
                ui,
                "Im März 2026 gab es verseuchte Versionen, die nach Stunden entdeckt wurden. Nach jedem Update prüft Llama Control deshalb \
                 auf fremde .pth-Dateien und lässt LiteLLM aus, wenn es welche findet.",
            );
        });
    }

    /// Reiter „Modelle“: lokale Modelle, je Anbieter eine Tabelle, Bildmodelle
    pub(super) fn litellm_modelle(&mut self, ui: &mut egui::Ui) {
        hinweis(
            ui,
            "Der Name gilt in OpenCode und allen anderen Programmen. Blasse Haken sind automatisch erkannt, ein Klick legt sie fest.",
        );
        ui.add_space(4.0);
        karte(ui, |ui| {
            titel(ui, "Auf diesem PC");
            let (d, geaendert) = self.modelle.bearbeiten(konfig::modelle_laden);
            tabelle(ui, "lokal", &["", "Modell", "Name in OpenCode", "Kontext", "Werkzeuge", "Denken", "Bilder"], |ui| {
                for m in d.modelle.iter_mut() {
                    *geaendert |= lokales_modell(ui, m);
                    ui.end_row();
                }
            });
        });
        let (datei, geaendert) = self.anbieter.bearbeiten(litellm::anbieter_laden);
        for a in datei.anbieter.iter_mut() {
            karte(ui, |ui| {
                ui.horizontal(|ui| {
                    titel(ui, &a.name);
                    hinweis(ui, &a.base_url);
                });
                *geaendert |= anbieter_modelle(ui, a);
            });
        }
        let (b, geaendert) = self.bilder.bearbeiten(comfy::bilder_laden);
        if !b.bildmodelle.is_empty() {
            karte(ui, |ui| {
                titel(ui, "Bildmodelle über ComfyUI");
                tabelle(ui, "bilder", &["Modell", "Name"], |ui| {
                    for m in b.bildmodelle.iter_mut() {
                        ui.label(&m.name);
                        let mut name = litellm::name_bild(m);
                        if textfeld(ui, &mut name, NAME_BREITE, "").changed() {
                            m.litellm_name = name;
                            *geaendert = true;
                        }
                        ui.end_row();
                    }
                });
                hinweis(ui, "OpenCode zeigt keine Bildmodelle an. Andere Programme erreichen sie über /v1/images/generations.");
            });
        }
    }

    /// Reiter „Anbieter“: je Anbieter eine Karte
    pub(super) fn litellm_anbieter(&mut self, ui: &mut egui::Ui) {
        hinweis(
            ui,
            "Cloud-Anbieter mit OpenAI-kompatibler Schnittstelle. Ihre Modelllisten holt Llama Control beim Start und alle 6 Stunden.",
        );
        ui.add_space(4.0);
        let mut env_namen: Vec<String> =
            litellm::env_datei().into_keys().chain(system::schluessel_variablen()).filter(|k| k != litellm::MASTER_KEY).collect();
        env_namen.sort();
        env_namen.dedup();
        let umgebung = litellm::umgebung();
        let mut weg = None;
        let (datei, geaendert) = self.anbieter.bearbeiten(litellm::anbieter_laden);
        for (i, a) in datei.anbieter.iter_mut().enumerate() {
            karte(ui, |ui| {
                ui.horizontal(|ui| {
                    titel(ui, if a.name.is_empty() { "Neuer Anbieter" } else { &a.name });
                    rechts(ui, |ui| {
                        if symbolknopf(ui, true, symbol::PAPIERKORB, "Anbieter entfernen").clicked() {
                            weg = Some(i);
                        }
                    });
                });
                zeile(ui, "Name", |ui| {
                    let r = textfeld(ui, &mut a.name, 420.0, "").on_hover_text("wird Teil der Modellnamen, z. B. anbieter/modell");
                    *geaendert |= r.changed();
                });
                zeile(ui, "Adresse", |ui| *geaendert |= textfeld(ui, &mut a.base_url, 420.0, "https://…/v1").changed());
                zeile(ui, "Schlüssel", |ui| {
                    const KEINER: &str = "keiner";
                    egui::ComboBox::from_id_salt(("anbieter_env", i))
                        .selected_text(if a.schluessel_env.is_empty() { KEINER } else { a.schluessel_env.as_str() })
                        .width(260.0)
                        .show_ui(ui, |ui| {
                            *geaendert |= ui.selectable_value(&mut a.schluessel_env, String::new(), KEINER).changed();
                            for n in &env_namen {
                                *geaendert |= ui.selectable_value(&mut a.schluessel_env, n.clone(), n).changed();
                            }
                        });
                    if !a.schluessel_env.is_empty() {
                        let da = umgebung.contains_key(&a.schluessel_env);
                        punkt(ui, if da { Ton::Gut } else { Ton::Fehler });
                        hinweis(ui, if da { "vorhanden" } else { "fehlt, im Reiter „Schlüssel“ eintragen" });
                    }
                });
                zeile(ui, "Modelle", |ui| {
                    *geaendert |= schalter(ui, &mut a.modelle_holen, "automatisch holen").changed();
                    let anzahl = litellm::gemeldete(&a.name).len();
                    if anzahl > 0 {
                        hinweis(ui, format!("zuletzt {anzahl} gemeldet"));
                    }
                });
                zeile(ui, "Chat-Modelle können", |ui| {
                    let faehigkeiten =
                        [("supports_function_calling", "Werkzeuge"), ("supports_reasoning", "Denken"), ("supports_vision", "Bilder")];
                    for (k, text) in faehigkeiten {
                        let mut w = a.standard.get(k).and_then(|v| v.as_bool()).unwrap_or(false);
                        let r = ui.checkbox(&mut w, text).on_hover_text("Vorgabe, solange im Reiter „Modelle“ nichts anderes steht");
                        if r.changed() {
                            a.standard.insert(k.into(), json!(w));
                            if k == "supports_function_calling" {
                                a.standard.insert("supports_tool_choice".into(), json!(w));
                            }
                            *geaendert = true;
                        }
                        ui.add_space(8.0);
                    }
                });
            });
        }
        if let Some(i) = weg {
            datei.anbieter.remove(i);
            *geaendert = true;
        }
        if knopf(ui, true, Some(symbol::PLUS), "Anbieter hinzufügen").clicked() {
            let standard = ["supports_function_calling", "supports_tool_choice"].map(|k| (k.to_string(), json!(true)));
            datei.anbieter.push(Anbieter {
                name: "neu".into(),
                modelle_holen: true,
                standard: standard.into_iter().collect(),
                ..Default::default()
            });
            *geaendert = true;
        }
    }

    /// Reiter „Schlüssel“: je Schlüssel eine Karte
    pub(super) fn litellm_schluessel(&mut self, ui: &mut egui::Ui) {
        hinweis(
            ui,
            "Schlüssel liegen nur auf diesem PC, in der .env im LiteLLM-Ordner. Gibt es eine gleichnamige Windows-Variable, gilt diese.",
        );
        ui.add_space(4.0);
        let anbieter = litellm::anbieter_laden().anbieter;
        let mut weg = None;
        let (zeilen, geaendert) = self.env.bearbeiten(env_zeilen);
        for (i, (k, v)) in zeilen.iter_mut().enumerate() {
            let windows = system::benutzer_variable(k).is_some();
            let neu = k.is_empty() || self.neu_index == Some(i);
            karte(ui, |ui| {
                ui.horizontal(|ui| {
                    if neu {
                        *geaendert |= textfeld(ui, k, 300.0, "NAME_DES_SCHLUESSELS").changed();
                    } else {
                        titel(ui, schluessel_titel(k, &anbieter));
                    }
                    let (ton, quelle) = match (windows, v.is_empty()) {
                        (true, _) => (Ton::Gut, "aus Windows-Variable"),
                        (false, false) => (Ton::Gut, "aus .env"),
                        (false, true) => (Ton::Fehler, "fehlt"),
                    };
                    punkt(ui, ton);
                    hinweis(ui, quelle);
                    rechts(ui, |ui| {
                        if k != litellm::MASTER_KEY
                            && !windows
                            && symbolknopf(ui, true, symbol::PAPIERKORB, "Schlüssel entfernen").clicked()
                        {
                            weg = Some(i);
                        }
                    });
                });
                if k == litellm::MASTER_KEY {
                    hinweis(ui, format!("{k} · OpenCode schickt ihn als LITELLM_API_KEY mit"));
                } else if !neu {
                    hinweis(ui, k.as_str());
                }
                if windows {
                    hinweis(ui, "Ändern in den Windows-Einstellungen unter „Umgebungsvariablen“.");
                    return;
                }
                ui.horizontal(|ui| {
                    let zeigen = self.env_zeigen.contains(&i);
                    let breite = (ui.available_width() - 120.0).min(760.0);
                    let feld = egui::TextEdit::singleline(v)
                        .password(!zeigen)
                        .font(egui::TextStyle::Monospace)
                        .hint_text("Schlüssel einfügen")
                        .align(egui::Align2::LEFT_CENTER);
                    *geaendert |= ui.add_sized([breite, 32.0], feld).changed();
                    if knopf(ui, true, None, if zeigen { "Verbergen" } else { "Anzeigen" }).clicked() {
                        if zeigen {
                            self.env_zeigen.retain(|x| *x != i);
                        } else {
                            self.env_zeigen.push(i);
                        }
                    }
                });
            });
        }
        if let Some(i) = weg {
            zeilen.remove(i);
            // die Nummern dahinter verschieben sich: sonst stuende ein anderer Schluessel offen da
            self.env_zeigen.clear();
            self.neu_index = None;
            *geaendert = true;
        }
        if knopf(ui, true, Some(symbol::PLUS), "Schlüssel hinzufügen").clicked() {
            zeilen.push((String::new(), String::new()));
            self.neu_index = Some(zeilen.len() - 1);
            *geaendert = true;
        }
    }

    pub(super) fn schluessel_speichern(&mut self, z: &Geteilt) {
        let mut text = String::from("# Schluessel fuer LiteLLM (von Llama Control beim Start uebergeben)\n");
        let (zeilen, _) = self.env.bearbeiten(env_zeilen);
        for (k, v) in zeilen.iter().filter(|(k, v)| !k.trim().is_empty() && !v.trim().is_empty()) {
            text += &format!("{}={}\n", k.trim(), v.trim());
        }
        match konfig::text_speichern(&litellm::env_pfad(), &text) {
            Ok(()) => {
                self.schluessel_verwerfen();
                self.uebernehmen(z, "Schlüssel gespeichert");
            }
            Err(e) => self.melden(Err(format!("Nicht gespeichert: {e}"))),
        }
    }

    pub(super) fn schluessel_verwerfen(&mut self) {
        self.env.verwerfen();
        self.env_zeigen.clear();
        self.neu_index = None;
    }
}

/// Tabelle mit leisen Spaltenkoepfen; scrollt waagrecht, wenn das Fenster zu schmal ist
fn tabelle(ui: &mut egui::Ui, id: &str, koepfe: &[&str], zeilen: impl FnOnce(&mut egui::Ui)) {
    egui::ScrollArea::horizontal().id_salt((id, "scroll")).show(ui, |ui| {
        egui::Grid::new(id).num_columns(koepfe.len()).spacing([16.0, 6.0]).min_row_height(34.0).show(ui, |ui| {
            for k in koepfe {
                hinweis(ui, *k);
            }
            ui.end_row();
            zeilen(ui);
        });
    });
}

/// Haken; blass, solange der Wert nur automatisch erkannt ist. Gibt den neuen Wert nach einem Klick.
fn haken(ui: &mut egui::Ui, mut wert: bool, gesetzt: bool) -> Option<bool> {
    let r = ui.scope(|ui| {
        if !gesetzt {
            ui.set_opacity(0.6);
        }
        ui.checkbox(&mut wert, "")
    });
    let r = r.inner.on_hover_text(if gesetzt { "von Hand festgelegt" } else { "automatisch erkannt" });
    r.changed().then_some(wert)
}

/// Zellen eines lokalen Modells; true nach einer Aenderung
fn lokales_modell(ui: &mut egui::Ui, m: &mut konfig::Modell) -> bool {
    let mut geaendert = false;
    let vorhanden = std::path::Path::new(&m.datei).exists();
    let mut an = m.litellm != Some(false);
    if ui.checkbox(&mut an, "").on_hover_text("in OpenCode anbieten").changed() {
        m.litellm = if an { None } else { Some(false) };
        geaendert = true;
    }
    let text = RichText::new(m.anzeige());
    let r = gekuerzt(ui, if vorhanden { text } else { text.weak().italics() }, MODELL_BREITE);
    r.on_hover_text(if vorhanden { format!("{}\n{}", m.anzeige(), m.datei) } else { format!("Datei fehlt: {}", m.datei) });
    let mut name = litellm::name_lokal(m);
    if textfeld(ui, &mut name, NAME_BREITE, "").changed() {
        m.litellm_name = Some(name);
        geaendert = true;
    }
    ui.label(format!("{}K", konfig::kontext_beim_start(m) / 1024))
        .on_hover_text("aus dem zuletzt benutzten Profil, zu ändern im Reiter „Modelle“ ganz oben");
    let gguf = weiche::faehigkeiten_gguf(&m.id).unwrap_or_default();
    for (feld, erkannt) in [(&mut m.werkzeuge, gguf.werkzeuge), (&mut m.denken, gguf.denken)] {
        if let Some(w) = haken(ui, feld.unwrap_or(erkannt), feld.is_some()) {
            *feld = (w != erkannt).then_some(w);
            geaendert = true;
        }
    }
    ui.label(if m.mmproj.is_some() { "ja" } else { "–" });
    geaendert
}

/// Tabelle der Modelle eines Anbieters; true nach einer Aenderung
fn anbieter_modelle(ui: &mut egui::Ui, a: &mut Anbieter) -> bool {
    let gemeldet = litellm::gemeldete(&a.name);
    let mut ids = gemeldet.clone();
    ids.extend(a.modelle.keys().filter(|k| !gemeldet.contains(k)).cloned());
    ids.sort_by_key(|s| s.to_lowercase());
    if ids.is_empty() {
        hinweis(ui, "Noch keine Modelle. Starte LiteLLM einmal, dann holt Llama Control die Liste.");
        return false;
    }
    let mut geaendert = false;
    let koepfe = ["", "Modell", "Name in OpenCode", "Art", "Kontext", "Werkzeuge", "Denken", "Bilder"];
    tabelle(ui, &format!("anbieter_{}", a.name), &koepfe, |ui| {
        for id in &ids {
            let info = litellm::modell_info(a, id);
            let angaben = litellm::angaben(&a.name, id);
            let eigen = a.modelle.get(id).cloned().unwrap_or_default();
            let mut neu = eigen.clone();
            let bool_wert = |k: &str| info.get(k).and_then(|v| v.as_bool()).unwrap_or(false);

            let mut an = !bool_wert("aus");
            if ui.checkbox(&mut an, "").on_hover_text("in OpenCode anbieten").changed() {
                if an {
                    neu.remove("aus");
                } else {
                    neu.insert("aus".into(), json!(true));
                }
            }
            let da = gemeldet.contains(id);
            let text = RichText::new(id);
            let r = gekuerzt(ui, if da { text } else { text.weak().italics() }, MODELL_BREITE);
            r.on_hover_text(format!("{id}\n{}", if da { "vom Anbieter gemeldet" } else { "zur Zeit nicht gemeldet" }));
            let mut name = litellm::name_anbieter(a, id);
            if textfeld(ui, &mut name, NAME_BREITE, "").changed() {
                neu.insert("litellm_name".into(), json!(name));
            }
            let art = info.get("mode").and_then(|v| v.as_str()).unwrap_or("chat").to_string();
            let mut wahl = art.clone();
            let anzeige = litellm::ARTEN.iter().find(|x| x.0 == wahl).map_or("?", |x| x.1);
            egui::ComboBox::from_id_salt(("art", &a.name, id)).selected_text(anzeige).width(110.0).show_ui(ui, |ui| {
                for (k, n) in litellm::ARTEN {
                    ui.selectable_value(&mut wahl, k.to_string(), *n);
                }
            });
            if wahl != art {
                let von_selbst = angaben.get("mode").and_then(|v| v.as_str()).unwrap_or_else(|| litellm::art_raten(id));
                if wahl == von_selbst {
                    neu.remove("mode");
                } else {
                    neu.insert("mode".into(), json!(wahl));
                }
            }
            if let Some(k) = kontext_feld(ui, &info, &angaben, eigen.contains_key("max_input_tokens")) {
                // 0 oder der gemeldete Wert: wieder dem Anbieter folgen
                if k == 0 || angaben.get("max_input_tokens") == Some(&json!(k)) {
                    neu.remove("max_input_tokens");
                } else {
                    neu.insert("max_input_tokens".into(), json!(k));
                }
            }
            let faehigkeiten =
                [("supports_function_calling", Some("supports_tool_choice")), ("supports_reasoning", None), ("supports_vision", None)];
            for (k, extra) in faehigkeiten {
                if art != "chat" && k != "supports_vision" {
                    ui.label("–");
                } else if let Some(w) = haken(ui, bool_wert(k), eigen.contains_key(k)) {
                    neu.insert(k.into(), json!(w));
                    if let Some(e) = extra {
                        neu.insert(e.into(), json!(w));
                    }
                }
            }
            ui.end_row();
            if neu != eigen {
                if neu.is_empty() {
                    a.modelle.remove(id);
                } else {
                    a.modelle.insert(id.clone(), neu);
                }
                geaendert = true;
            }
        }
    });
    geaendert
}

/// Kontext in Token, angezeigt als „256K“; blass, solange er vom Anbieter kommt. Gibt den neuen Wert nach einer Aenderung.
fn kontext_feld(ui: &mut egui::Ui, info: &serde_json::Map<String, Value>, angaben: &litellm::Angaben, eigen: bool) -> Option<u64> {
    let mut kontext = info.get("max_input_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
    let feld = egui::DragValue::new(&mut kontext)
        .range(0..=4_194_304)
        .speed(1024)
        .custom_formatter(|n, _| kontext_text(n))
        .custom_parser(kontext_lesen);
    let r = ui.scope(|ui| {
        zahl_stil(ui);
        if !eigen {
            ui.set_opacity(0.75);
        }
        ui.add_sized([76.0, 32.0], feld)
    });
    let herkunft = match (eigen, angaben.contains_key("max_input_tokens")) {
        (true, true) => "von Hand festgelegt; 0 eingeben, damit wieder die Angabe des Anbieters gilt",
        (true, false) => "von Hand festgelegt",
        (false, true) => "vom Anbieter gemeldet",
        (false, false) => "Der Anbieter nennt keinen Kontext. Du kannst ihn eintragen, z. B. 128K.",
    };
    r.inner.on_hover_text(herkunft).changed().then_some(kontext)
}

fn kontext_text(n: f64) -> String {
    match n {
        0.0 => "–".into(),
        n if n < 1024.0 => format!("{n:.0} T"), // so kleine Werte haben nur Embedding-Modelle
        n => format!("{:.0}K", n / 1024.0),
    }
}

/// „128K“ und „128“ sind 128 * 1024 Token, „128 T“ und grosse Zahlen Token
fn kontext_lesen(t: &str) -> Option<f64> {
    let t = t.trim().to_uppercase();
    if t == "–" || t.is_empty() {
        return Some(0.0);
    }
    if let Some(k) = t.strip_suffix('K') {
        return k.trim().replace(',', ".").parse::<f64>().ok().map(|k| (k * 1024.0).round());
    }
    if let Some(token) = t.strip_suffix('T') {
        return token.trim().parse().ok();
    }
    let n: f64 = t.parse().ok()?;
    Some(if n < 8192.0 { n * 1024.0 } else { n })
}

fn schluessel_titel(k: &str, anbieter: &[Anbieter]) -> String {
    if k == litellm::MASTER_KEY {
        return "Zugang zu LiteLLM".into();
    }
    let nutzer: Vec<&str> = anbieter.iter().filter(|a| a.schluessel_env == k).map(|a| a.name.as_str()).collect();
    if nutzer.is_empty() { "Nicht benutzt".into() } else { nutzer.join(", ") }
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
    // der Zugang zu LiteLLM zuerst
    zeilen.sort_by_key(|(k, _)| k != litellm::MASTER_KEY);
    zeilen
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kontext_bleibt_beim_bearbeiten_gleich() {
        // ohne Aenderung wieder verlassen: der angezeigte Text muss denselben Wert ergeben
        for n in [0.0, 128.0, 512.0, 8192.0, 40960.0, 262_144.0] {
            assert_eq!(kontext_lesen(&kontext_text(n)), Some(n));
        }
        assert_eq!(kontext_lesen("128"), Some(131_072.0));
        assert_eq!(kontext_lesen("200000"), Some(200_000.0));
        assert_eq!(kontext_lesen("viel"), None);
    }
}
