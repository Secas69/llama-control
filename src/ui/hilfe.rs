//! Hilfe fuer Leute, die noch nie mit llama.cpp oder ComfyUI gearbeitet haben: Erklaerungen zu Fachbegriffen
//! (Info-Symbol hinter der Beschriftung) und eine Einfuehrung je Reiter. Im Kopf abschaltbar.
//!
//! Die Beschriftung ist der Schluessel: `zeile`, `zahl_feld`, `titel` und `klappkarte` suchen ihren Namen hier
//! und zeigen das Symbol von selbst.

use super::elemente::*;
use eframe::egui::{self, RichText};

/// (Beschriftung, Erklaerung, Empfehlung fuer den, der es nicht weiss)
const BEGRIFFE: &[(&str, &str, &str)] = &[
    // ---- Modellansicht
    (
        "Profil",
        "Ein Profil merkt sich alle Einstellungen dieses Modells. Du kannst mehrere anlegen, zum Beispiel eines für lange Texte und eines für schnelle Antworten.",
        "Mit „Standard“ anfangen.",
    ),
    (
        "Speicherplan",
        "Zeigt vor dem Start, ob das Modell auf deinen PC passt. Am schnellsten ist es, wenn alles in den Speicher der Grafikkarte (GPU) passt. Die senkrechte Linie im Balken zeigt, wie viel gerade frei ist.",
        "Grün: einfach starten. Gelb: geht, kann aber langsam sein. Rot: weniger Kontext einstellen, andere Programme schließen oder ein kleineres Modell nehmen.",
    ),
    (
        "Hilfsmodelle",
        "Kleine Modelle für Programme, die in deinen eigenen Texten suchen, etwa in einer Wissensdatenbank. Zum Chatten brauchst du sie nicht. Sie laufen auf dem Prozessor neben dem Sprachmodell und starten von selbst, sobald ein Programm danach fragt. Nach einer Pause geben sie den Arbeitsspeicher wieder frei.",
        "Einfach lassen, wie es ist.",
    ),
    (
        "Laden",
        "Diese Werte gelten beim Start des Modells. Änderst du sie, während es läuft, musst du es neu starten.",
        "Für den Anfang alles so lassen.",
    ),
    (
        "Kontext",
        "Wie viel Text das Modell auf einmal im Blick behält: deine Fragen, seine Antworten und angehängte Dateien. Gemessen in Token, ein Token ist etwa ein Dreiviertel eines Wortes. 32K reichen für ungefähr 50 Buchseiten. Mehr Kontext braucht mehr Speicher.",
        "32K zum Chatten. 64K oder mehr, wenn du damit programmierst oder lange Dokumente hast.",
    ),
    (
        "Genauigkeit KV-Cache",
        "Der KV-Cache ist das Kurzzeitgedächtnis des Modells, er wächst mit dem Kontext. Weniger Genauigkeit spart Speicher, zu wenig kann Antworten verschlechtern.",
        "q8_0. Den Unterschied zu f16 merkst du kaum, es braucht aber nur etwa halb so viel Platz.",
    ),
    (
        "Verteilung",
        "Wo das Modell liegt. Ganz auf der Grafikkarte ist es am schnellsten. Große MoE-Modelle können ihre „Experten“ im Arbeitsspeicher lassen und nur die gerade wichtigen auf die Grafikkarte holen. Das ist langsamer, läuft dafür aber auch mit weniger Grafikspeicher. „Nur CPU“ lässt die Grafikkarte ganz frei für andere Programme; das lohnt sich nur bei kleinen Modellen.",
        "Automatisch.",
    ),
    (
        "Cache-Größe",
        "Wie viel Grafikspeicher die Experten bekommen, wenn nicht alle auf die Karte passen. Je mehr, desto schneller.",
        "Automatisch, dann wird der freie Platz genutzt.",
    ),
    (
        "CPU-Anteil bei Fehlgriff",
        "Fehlt ein Experte auf der Grafikkarte, kann ihn der Prozessor selbst rechnen oder er wird erst auf die Karte kopiert. Der Wert legt fest, wie oft der Prozessor rechnet.",
        "0,90.",
    ),
    (
        "Schneller decodieren (MTP)",
        "Das Modell rät mehrere Wörter im Voraus und prüft sie dann in einem Schritt. Das macht Antworten schneller, ohne sie zu verändern, und braucht etwas mehr Speicher.",
        "Auto.",
    ),
    (
        "Bilder verstehen",
        "Lädt den Teil des Modells, der Bilder lesen kann. Du kannst ihm dann zum Beispiel Fotos oder Screenshots zeigen. Bilder erzeugen kann es damit nicht, dafür gibt es ComfyUI.",
        "An lassen, solange der Speicher reicht.",
    ),
    // ---- Antwortverhalten
    (
        "Antwortverhalten",
        "Diese Werte bestimmen, wie frei oder wie streng das Modell formuliert.",
        "Wenn es den Knopf „Empfehlung übernehmen“ gibt, ist das der beste Anfang.",
    ),
    (
        "Temperatur",
        "Wie mutig das Modell Wörter wählt. Niedrig: sachlich und vorhersehbar. Hoch: kreativer, aber auch eher falsch.",
        "0,2 bis 0,6 für Fakten und Programmieren, 0,8 bis 1,0 zum Schreiben und Plaudern.",
    ),
    (
        "Top-P",
        "Das Modell wählt nur aus den wahrscheinlichsten Wörtern, die zusammen diesen Anteil ausmachen. Kleiner heißt vorsichtiger.",
        "0,95.",
    ),
    ("Top-K", "Das Modell wählt nur aus so vielen wahrscheinlichsten Wörtern. 0 schaltet die Grenze ab.", "20 bis 40."),
    ("Min-P", "Wirft Wörter weg, die im Vergleich zum besten Wort sehr unwahrscheinlich sind.", "0 bis 0,05."),
    (
        "Presence",
        "Belohnt neue Themen: Wörter, die schon vorkamen, werden unwahrscheinlicher.",
        "0. Erhöhen, wenn das Modell sich im Kreis dreht.",
    ),
    ("Repeat", "Bremst wörtliche Wiederholungen. 1 heißt aus.", "1,0. Höchstens 1,1, sonst werden Sätze unnatürlich."),
    ("Frequency", "Wie Presence, aber umso stärker, je öfter ein Wort schon vorkam.", "0."),
    // ---- Engram
    (
        "Engram",
        "Manche Modelle haben eine große Nachschlagetabelle für Wortfolgen. Sie braucht keinen Grafikspeicher und kann auf der SSD bleiben. Genauere Fassungen geben das Modell unverfälschter wieder.",
        "Automatisch.",
    ),
    ("Ablage", "Wo die Nachschlagetabelle liegt. Von der SSD werden nur die gerade nötigen Zeilen gelesen.", "SSD."),
    // ---- Erweitert
    ("Erweitert", "Einstellungen für besondere Fälle. Zum Benutzen musst du hier nichts ändern.", "So lassen."),
    (
        "Port",
        "Eine Art Hausnummer, unter der andere Programme auf diesem PC das Modell erreichen.",
        "8080. Nur ändern, wenn ein anderes Programm sie schon benutzt.",
    ),
    ("GPU-Layer", "Wie viele Schichten des Modells auf die Grafikkarte kommen.", "999, das heißt alle."),
    ("Threads", "Wie viele Prozessorkerne beim Schreiben der Antwort mitrechnen.", "Die Zahl deiner echten Kerne, oft 6 oder 8."),
    ("Threads Batch", "Wie viele Prozessorkerne beim Lesen deiner Eingabe mitrechnen.", "Die Zahl der logischen Kerne, oft 12 oder 16."),
    ("Batch", "Wie viel Text in einem Schwung gelesen wird.", "2048."),
    (
        "UBatch",
        "Wie viel davon auf einmal auf die Grafikkarte kommt. Größer liest schneller, braucht aber mehr Grafikspeicher.",
        "2048, bei knappem Speicher 512.",
    ),
    ("Max. Token", "Nach so vielen Token bricht eine Antwort ab. -1 heißt ohne Grenze.", "-1."),
    ("Seed", "Startwert für den Zufall. Mit demselben Wert kommt auf dieselbe Frage möglichst dieselbe Antwort.", "-1 für jedes Mal neu."),
    (
        "Prompt-Cache MiB",
        "Merkt sich frühere Unterhaltungen im Arbeitsspeicher, damit sie nicht neu gelesen werden müssen.",
        "2048. Bei wenig Arbeitsspeicher weniger.",
    ),
    ("Flash-Attention", "Ein schnelleres Rechenverfahren, das auch Speicher spart.", "An."),
    ("Weitere Argumente", "Zusätzliche Startbefehle für llama-server, falls du in einer Anleitung welche findest.", "Leer lassen."),
    ("Befehl", "So ruft Llama Control das Programm llama-server auf. Nützlich, wenn du jemanden um Hilfe bittest.", ""),
    // ---- Liste
    (
        "Bei Anfragen laden",
        "Fragt ein anderes Programm wie OpenCode nach einem Modell, das gerade nicht läuft, lädt Llama Control es von selbst. Ist der Schalter aus, antwortet nur das schon geladene Modell.",
        "An. Aus, wenn die Grafikkarte für andere Programme frei bleiben soll.",
    ),
    (
        "Websuche im Chat",
        "Der Chat im Browser darf im Internet suchen. Das Modell läuft weiter auf deinem PC, aber die Suchanfragen gehen an den Dienst Exa. Gilt ab dem nächsten Start des Modells.",
        "An, wenn du aktuelle Dinge fragst. Aus, wenn nichts nach außen gehen soll.",
    ),
    (
        "Bilder im Chat",
        "Schreib im Chat einfach „mal mir …“. Das Textmodell gibt den Auftrag an ComfyUI weiter, und das fertige Bild erscheint klein im Chat; ein Klick zeigt es groß. Passen beide nicht zusammen auf die Grafikkarte, macht das Textmodell nach 45 Sekunden Pause Platz und lädt bei der nächsten Nachricht neu. Gilt ab dem nächsten Start des Modells.",
        "An, wenn du Bilder im Chat möchtest. Belegt ein anderes Programm die Grafikkarte, fehlt der Platz und es malt nichts.",
    ),
    (
        "Agent-Modus",
        "Als Agent antwortet das Modell im Chat nicht nur, es kann auch Dateien lesen und schreiben. Das geht nur im Arbeitsordner, außer du setzt den zusätzlichen Haken zum Verlassen. Der Chat fragt vor jedem Zugriff, bis du ihn dauerhaft erlaubst. Gilt ab dem nächsten Start des Modells.",
        "Leg in den Arbeitsordner nur Kopien, denn das Modell kann Dateien dort überschreiben.",
    ),
    (
        "Textmodell entladen nach",
        "Ein geladenes Modell belegt viel Grafikspeicher, auch wenn es nichts tut. Nach dieser Zeit ohne Anfrage wird es beendet und der Speicher ist wieder frei.",
        "30 Minuten.",
    ),
    (
        "ComfyUI entladen nach",
        "So lange nach dem letzten Bild behält ComfyUI sein Modell auf der Grafikkarte, auch wenn du das Bild im Browser gerechnet hast. ComfyUI selbst läuft danach weiter, nur das nächste Bild dauert etwas länger. Startest du ein Textmodell, macht ComfyUI in jedem Fall vorher Platz.",
        "30 Minuten; kürzer, wenn auch andere Programme die Grafikkarte brauchen.",
    ),
    // ---- LiteLLM
    (
        "Zugang für andere Programme",
        "Mit diesen beiden Angaben verbindest du andere Programme. Trage die Adresse als „Base URL“ ein und den Schlüssel als „API Key“. Danach sieht das Programm alle deine Modelle in einer Liste.",
        "",
    ),
    (
        "Name für Programme",
        "Unter diesem Namen erscheint das Modell in anderen Programmen.",
        "Den Vorschlag behalten. Änderst du ihn, musst du das Modell im anderen Programm neu auswählen.",
    ),
    (
        "Chat-Modelle können",
        "Was du anderen Programmen über die Modelle dieses Anbieters sagst. „Werkzeuge“ heißt: Das Modell kann Dateien lesen oder Befehle ausführen lassen, das brauchen Programmierhelfer wie OpenCode.",
        "Werkzeuge an. Den Rest nur, wenn der Anbieter es so beschreibt.",
    ),
    // ---- ComfyUI
    (
        "Bildmodelle",
        "Ein Bildmodell besteht meist aus drei Dateien: dem Modell selbst, einem Text-Encoder und einer VAE. Sie müssen zusammenpassen. Auf der Download-Seite des Modells steht, welche du brauchst.",
        "",
    ),
    ("Kennung", "Kurzer interner Name ohne Leerzeichen.", "Den Vorschlag behalten."),
    (
        "Modell",
        "Die Hauptdatei des Bildmodells, oft mehrere GB groß. Sie gehört in den ComfyUI-Ordner models\\diffusion_models oder models\\unet.",
        "",
    ),
    (
        "Text-Encoder",
        "Übersetzt deinen Text in eine Form, die das Bildmodell versteht. Gehört in den Ordner models\\text_encoders oder models\\clip.",
        "Genau den nehmen, der beim Bildmodell angegeben ist.",
    ),
    (
        "VAE",
        "Macht aus dem Rechenergebnis ein sichtbares Bild. Gehört in den Ordner models\\vae. Mit der falschen VAE sehen Bilder verwaschen oder bunt verrauscht aus.",
        "Genau die nehmen, die beim Bildmodell angegeben ist.",
    ),
    (
        "LoRA",
        "Eine kleine Zusatzdatei, die dem Modell einen Stil, eine Person oder ein Thema beibringt. Gehört in den Ordner models\\loras.",
        "Erst einmal keins. Später mit Stärke 0,7 bis 1,0 probieren.",
    ),
    (
        "Vor jeden Prompt",
        "Dieser Text wird vor jede Bildbeschreibung gesetzt. Viele LoRAs brauchen ein bestimmtes Auslösewort.",
        "Leer, außer dein LoRA verlangt ein Wort.",
    ),
    ("Breite", "Breite des Bildes in Pixeln. Größere Bilder brauchen mehr Zeit und Speicher.", "1024."),
    ("Höhe", "Höhe des Bildes in Pixeln.", "1024. Für Hochformat zum Beispiel 832 × 1216."),
    (
        "Schritte",
        "Wie oft das Bild verfeinert wird. Mehr dauert länger und bringt irgendwann nichts mehr.",
        "Die Zahl von der Seite des Modells, oft 4 bis 30.",
    ),
    ("CFG", "Wie streng sich das Bild an deinen Text hält. Zu hoch wirkt übersättigt.", "1 bei FLUX, sonst 4 bis 7."),
    ("Sampler", "Das Rechenverfahren, mit dem das Bild entsteht.", "euler."),
    ("Scheduler", "Wie die Schritte verteilt werden.", "simple."),
    (
        "Modellordner",
        "Hier sucht ComfyUI alle Bildmodelle, auch die seiner Erweiterungen. Darin liegen Unterordner wie checkpoints, loras und vae. Mit einem eigenen Ordner kannst du ComfyUI löschen und neu installieren, ohne Modelle zu verlieren.",
        "Am Anfang so lassen. Ein eigener Ordner lohnt sich, wenn mehrere Programme dieselben Modelle benutzen.",
    ),
    (
        "Adresse von ComfyUI",
        "Unter dieser Adresse ist ComfyUI auf deinem PC erreichbar.",
        "So lassen, außer der Port 8188 ist schon belegt.",
    ),
    (
        "Grafikspeicher",
        "Wie ComfyUI mit dem Speicher der Grafikkarte umgeht. „Modelle behalten“ ist schneller bei vielen Bildern hintereinander, „Minimal“ hilft bei sehr knappem Speicher, „Nur Prozessor“ ist sehr langsam.",
        "Automatisch.",
    ),
    (
        "Für andere freihalten",
        "So viel Grafikspeicher benutzt ComfyUI nicht. Hilft, wenn auch andere Programme die Grafikkarte brauchen oder der PC beim Bilderrechnen ruckelt.",
        "0, bei Rucklern 1 bis 2 GB.",
    ),
    (
        "Arbeitsspeicher schonen",
        "ComfyUI hält Modelle sonst fest im Arbeitsspeicher, Windows kann diesen Platz dann nicht anders nutzen.",
        "An bei 32 GB Arbeitsspeicher oder weniger.",
    ),
    ("Vorschau", "Zeigt in ComfyUI ein grobes Bild, während noch gerechnet wird.", "Geschmackssache, kostet kaum Zeit."),
    (
        "Alle Optionen",
        "Hier stehen alle Startbefehle im Klartext, auch die von den Schaltern oben. Pfade mit Leerzeichen gehören in Anführungszeichen.",
        "Nur ändern, wenn eine Anleitung das verlangt.",
    ),
];

/// Einfuehrung eines Reiters
pub struct Einfuehrung {
    pub titel: &'static str,
    pub text: &'static str,
    pub schritte: &'static [&'static str],
}

/// Schluessel sind die Namen der Hauptreiter
pub const EINFUEHRUNGEN: &[(&str, Einfuehrung)] = &[
    (
        "Modelle",
        Einfuehrung {
            titel: "Hier startest du deine Sprachmodelle",
            text: "Ein Sprachmodell ist ein Programm wie ChatGPT, nur läuft es auf deinem eigenen PC. Nichts verlässt dabei deinen Rechner.",
            schritte: &[
                "Noch kein passendes Modell? Links unten auf „Modelle suchen“ klicken. Dort kannst du auch zwei kleine Modelle zum Ausprobieren herunterladen (0,7 und 1,6 GB).",
                "Links ein Modell auswählen.",
                "Im Speicherplan nachsehen, ob es passt.",
                "Auf „Starten“ klicken und warten, bis der Punkt grün wird. Beim ersten Mal kann das ein bis zwei Minuten dauern.",
                "Auf „Im Browser chatten“ klicken und losschreiben.",
            ],
        },
    ),
    (
        "LiteLLM",
        Einfuehrung {
            titel: "LiteLLM verbindet andere Programme mit deinen Modellen",
            text: "Zum Chatten im Browser brauchst du es nicht. Es lohnt sich, wenn du Programme wie OpenCode benutzt oder Modelle aus dem Internet (etwa OpenAI) dazunehmen willst. Dann stehen alle unter einer Adresse bereit.",
            schritte: &[
                "Unter „Übersicht“ steht die Adresse für andere Programme.",
                "Unter „Anbieter“ nimmst du Cloud-Dienste dazu. Dafür brauchst du dort ein Konto und einen Schlüssel, die Nutzung kann Geld kosten.",
                "Unter „Verbrauch“ siehst du, was wie viel benutzt wurde.",
            ],
        },
    ),
    (
        "ComfyUI",
        Einfuehrung {
            titel: "ComfyUI erzeugt Bilder aus Text",
            text: "Sprachmodell und Bildmodell passen selten zusammen in die Grafikkarte. Llama Control wechselt deshalb von selbst: Das Sprachmodell geht raus, das Bild wird gerechnet, danach ist wieder Platz.",
            schritte: &[
                "ComfyUI installieren, starten und „Im Browser öffnen“ anklicken.",
                "Ein Bildmodell herunterladen, zum Beispiel über die Vorlagen in ComfyUI. Es zeigt dort an, welche Dateien fehlen und wohin sie gehören.",
                "Im Browser wählst du das Modell in ComfyUI selbst. Für Bilder im Chat und in anderen Programmen trägst du es unter „Bildmodelle“ ein.",
            ],
        },
    ),
];

fn schalter_id() -> egui::Id {
    egui::Id::unique("hilfe_an")
}

/// Einmal je Bild: ist die Hilfe eingeschaltet?
pub fn hilfe_setzen(ctx: &egui::Context, an: bool) {
    ctx.data_mut(|d| d.insert_temp(schalter_id(), an));
}

/// (Erklaerung, Empfehlung) zu einer Beschriftung; None, wenn es keine gibt oder die Hilfe aus ist
fn erklaerung(ui: &egui::Ui, name: &str) -> Option<(&'static str, &'static str)> {
    let an = ui.data(|d| d.get_temp(schalter_id())).unwrap_or(true);
    BEGRIFFE.iter().find(|b| an && b.0 == name).map(|b| (b.1, b.2))
}

pub fn gibt_es(ui: &egui::Ui, name: &str) -> bool {
    erklaerung(ui, name).is_some()
}

/// Info-Symbol zu einer Beschriftung; Zeigen oder Klicken oeffnet die Erklaerung. Nichts, wenn es keine gibt.
pub fn info(ui: &mut egui::Ui, name: &str) -> Option<egui::Response> {
    let (text, rat) = erklaerung(ui, name)?;
    let knopf = egui::Button::new(icon(symbol::INFO).size(14.0).weak()).frame(false).min_size(egui::Vec2::splat(18.0));
    let r = ui.add(knopf).on_hover_cursor(egui::CursorIcon::Help);
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Hilfe: {name}")));
    let inhalt = |ui: &mut egui::Ui| {
        ui.set_max_width(380.0);
        titel_einfach(ui, name);
        ui.label(text);
        if !rat.is_empty() {
            ui.add_space(2.0);
            let farbe = farben(ui).akzent;
            ui.label(fett("Empfehlung").size(14.5).color(farbe));
            ui.label(rat);
        }
    };
    let offen = egui::Popup::from_toggle_button_response(&r).show(inhalt).is_some();
    Some(if offen { r } else { r.on_hover_ui(inhalt) })
}

/// Einfuehrung als Karte; true, wenn „Verstanden“ geklickt wurde
pub fn einfuehrung(ui: &mut egui::Ui, reiter: &str) -> bool {
    let Some((_, e)) = EINFUEHRUNGEN.iter().find(|e| e.0 == reiter) else { return false };
    karte(ui, |ui| {
        let mut gelesen = false;
        ui.horizontal(|ui| {
            info_symbol(ui, 18.0);
            titel_einfach(ui, e.titel);
            rechts(ui, |ui| gelesen = knopf(ui, true, None, "Verstanden").clicked());
        });
        ui.label(e.text);
        ui.add_space(2.0);
        for (i, s) in e.schritte.iter().enumerate() {
            ui.horizontal_top(|ui| {
                ui.label(RichText::new(format!("{}.", i + 1)).weak());
                ui.add(egui::Label::new(*s).wrap());
            });
        }
        gelesen
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jeder_begriff_kommt_in_der_oberflaeche_vor() {
        let ordner = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("ui");
        let dateien = crate::system::dateien_unter(&ordner).into_iter().filter(|p| !p.ends_with("hilfe.rs"));
        let quellen: String = dateien.map(|p| std::fs::read_to_string(p).unwrap()).collect();
        for (name, text, _) in BEGRIFFE {
            assert!(quellen.contains(&format!("\"{name}\"")), "„{name}“ wird nirgends angezeigt");
            assert!(text.len() > 25, "{name}");
            assert_eq!(BEGRIFFE.iter().filter(|b| b.0 == *name).count(), 1, "{name} doppelt");
        }
    }
}
