//! Reiter „Modelle“ von LiteLLM: welche Modelle andere Programme sehen, unter welchem Namen und mit welchen Angaben.

use super::Dienste;
use crate::analyse::faehigkeiten_gguf;
use crate::konfig::{self, Modell};
use crate::litellm::{self, Anbieter, Angaben};
use crate::ui::elemente::*;
use eframe::egui::{self, RichText};
use serde_json::{Value, json};

/// Breite des Felds „Name für Programme“
const NAME_BREITE: f32 = 320.0;
/// Breite der Modellnamen; laengere enden mit …
const MODELL_BREITE: f32 = 270.0;

impl Dienste {
    /// Lokale Modelle, je Anbieter eine Tabelle, Bildmodelle
    pub(super) fn modelle(&mut self, ui: &mut egui::Ui) {
        hinweis(
            ui,
            "Der Name gilt in allen Programmen, die über LiteLLM zugreifen. Blasse Haken sind automatisch erkannt, ein Klick legt sie fest.",
        );
        ui.add_space(4.0);
        karte(ui, |ui| {
            titel(ui, "Auf diesem PC");
            let (d, geaendert) = self.entwuerfe.modelle.bearbeiten();
            tabelle(ui, "lokal", &["", "Modell", "Name für Programme", "Kontext", "Werkzeuge", "Denken", "Bilder"], |ui| {
                for m in &mut d.modelle {
                    *geaendert |= lokales_modell(ui, m);
                    ui.end_row();
                }
            });
        });
        let (datei, geaendert) = self.entwuerfe.anbieter.bearbeiten();
        for a in &mut datei.anbieter {
            karte(ui, |ui| {
                ui.horizontal(|ui| {
                    titel(ui, &a.name);
                    hinweis(ui, &a.base_url);
                });
                *geaendert |= anbieter_modelle(ui, a);
            });
        }
        let (b, geaendert) = self.entwuerfe.comfy.bearbeiten();
        if b.bildmodelle.is_empty() {
            return;
        }
        karte(ui, |ui| {
            titel(ui, "Bildmodelle über ComfyUI");
            tabelle(ui, "bilder", &["Modell", "Name"], |ui| {
                for m in &mut b.bildmodelle {
                    ui.label(&m.name);
                    if let Some(name) = name_feld(ui, litellm::name_bild(m)) {
                        m.litellm_name = name;
                        *geaendert = true;
                    }
                    ui.end_row();
                }
            });
            hinweis(ui, "Programme erreichen die Bildmodelle über /v1/images/generations. Nicht jedes zeigt sie in seiner Liste an.");
        });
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

// ---------------------------------------------------------------- Zellen; jede gibt den neuen Wert nach einer Aenderung

fn angeboten(ui: &mut egui::Ui, mut an: bool) -> Option<bool> {
    ui.checkbox(&mut an, "").on_hover_text("anderen Programmen anbieten").changed().then_some(an)
}

/// Modellname, blass und kursiv, wenn es das Modell gerade nicht gibt
fn modell_name(ui: &mut egui::Ui, name: &str, da: bool, hilfe: String) {
    let text = RichText::new(name);
    gekuerzt(ui, if da { text } else { text.weak().italics() }, MODELL_BREITE).on_hover_text(hilfe);
}

fn name_feld(ui: &mut egui::Ui, mut name: String) -> Option<String> {
    textfeld(ui, &mut name, NAME_BREITE, "").changed().then_some(name)
}

/// Haken; blass, solange der Wert nur automatisch erkannt ist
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

/// Kontext in Token, angezeigt als „256K“; blass, solange er vom Anbieter kommt
fn kontext_feld(ui: &mut egui::Ui, mut kontext: u64, gemeldet: bool, eigen: bool) -> Option<u64> {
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
    let herkunft = match (eigen, gemeldet) {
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

// ---------------------------------------------------------------- Zeilen

/// Zellen eines lokalen Modells; true nach einer Aenderung
fn lokales_modell(ui: &mut egui::Ui, m: &mut Modell) -> bool {
    let mut geaendert = false;
    if let Some(an) = angeboten(ui, m.litellm != Some(false)) {
        m.litellm = if an { None } else { Some(false) };
        geaendert = true;
    }
    let da = m.vorhanden();
    let hilfe = if da { format!("{}\n{}", m.anzeige(), m.datei) } else { format!("Datei fehlt: {}", m.datei) };
    modell_name(ui, m.anzeige(), da, hilfe);
    if let Some(name) = name_feld(ui, litellm::name_lokal(m)) {
        m.litellm_name = Some(name);
        geaendert = true;
    }
    ui.label(format!("{}K", konfig::kontext_beim_start(m) / 1024))
        .on_hover_text("aus dem zuletzt benutzten Profil, zu ändern im Reiter „Modelle“ ganz oben");
    let gguf = faehigkeiten_gguf(&m.id).unwrap_or_default();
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
    let koepfe = ["", "Modell", "Name für Programme", "Art", "Kontext", "Werkzeuge", "Denken", "Bilder"];
    tabelle(ui, &format!("anbieter_{}", a.name), &koepfe, |ui| {
        for id in &ids {
            let eigen = a.modelle.get(id).cloned().unwrap_or_default();
            let neu = anbieter_modell(ui, a, id, &eigen, gemeldet.contains(id));
            ui.end_row();
            if neu == eigen {
                continue;
            }
            geaendert = true;
            if neu.is_empty() {
                a.modelle.remove(id);
            } else {
                a.modelle.insert(id.clone(), neu);
            }
        }
    });
    geaendert
}

/// Zellen eines Anbieter-Modells. `eigen` sind die von Hand festgelegten Angaben; zurueck kommen die neuen.
fn anbieter_modell(ui: &mut egui::Ui, a: &Anbieter, id: &str, eigen: &Angaben, gemeldet: bool) -> Angaben {
    let info = litellm::modell_info(a, id);
    let vom_anbieter = litellm::angaben(&a.name, id);
    let ja = |k: &str| info.get(k).and_then(Value::as_bool).unwrap_or(false);
    let mut neu = eigen.clone();
    /// None = wieder dem Anbieter folgen
    fn setzen(neu: &mut Angaben, name: &str, wert: Option<Value>) {
        match wert {
            Some(w) => neu.insert(name.into(), w),
            None => neu.remove(name),
        };
    }

    if let Some(an) = angeboten(ui, !ja("aus")) {
        setzen(&mut neu, "aus", if an { None } else { Some(json!(true)) });
    }
    modell_name(ui, id, gemeldet, format!("{id}\n{}", if gemeldet { "vom Anbieter gemeldet" } else { "zur Zeit nicht gemeldet" }));
    if let Some(name) = name_feld(ui, litellm::name_anbieter(a, id)) {
        setzen(&mut neu, "litellm_name", Some(json!(name)));
    }

    let art = info["mode"].as_str().unwrap_or("chat");
    let mut wahl = art.to_string();
    let anzeige = litellm::ARTEN.iter().find(|x| x.0 == art).map_or("?", |x| x.1);
    let arten = litellm::ARTEN.iter().map(|(k, text)| (k.to_string(), text.to_string()));
    if klappliste(ui, ("art", &a.name, id), 136.0, &mut wahl, anzeige, arten) {
        let von_selbst = vom_anbieter.get("mode").and_then(Value::as_str).unwrap_or(litellm::art_raten(id));
        setzen(&mut neu, "mode", (wahl != von_selbst).then(|| json!(wahl)));
    }

    const KONTEXT: &str = "max_input_tokens";
    let kontext = info.get(KONTEXT).and_then(Value::as_u64).unwrap_or(0);
    if let Some(k) = kontext_feld(ui, kontext, vom_anbieter.contains_key(KONTEXT), eigen.contains_key(KONTEXT)) {
        let wie_gemeldet = k == 0 || vom_anbieter.get(KONTEXT) == Some(&json!(k));
        setzen(&mut neu, KONTEXT, (!wie_gemeldet).then(|| json!(k)));
    }
    for (k, nur_chat) in [("supports_function_calling", true), ("supports_reasoning", true), ("supports_vision", false)] {
        if nur_chat && art != "chat" {
            ui.label("–");
        } else if let Some(w) = haken(ui, ja(k), eigen.contains_key(k)) {
            setzen(&mut neu, k, Some(json!(w)));
            if k == "supports_function_calling" {
                setzen(&mut neu, "supports_tool_choice", Some(json!(w)));
            }
        }
    }
    neu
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
