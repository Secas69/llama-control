# Llama Control (Rust)

Steuerung für die llama.cpp-Server in `D:\ai\llamacpp`, als native Rust-exe (egui, kein Web, keine Python-Laufzeit).
Bis 13.12.2026 hieß das Werkzeug **Qwen4-Server** (Ordner `..\qwen4_steuerung_rs`, exe `Qwen4-Server.exe`,
MCP-Name `qwen4-server`); umbenannt, weil es alle Modelle steuert.
Die frühere Python-Fassung (`..\qwen4_steuerung`) wurde am 13.12.2026 entfernt.
Angelegt am 07./08.12.2026.

## Starten

`LlamaControl.exe` in diesem Ordner. Fenster schließen = weiter im **Infobereich** neben der Uhr
(Sonne: grün = Modell läuft, orange = lädt, grau = gestoppt). Rechtsklick dort: Start, Stopp, Neustart,
Modell wechseln, Mit Windows starten, Dunkler Modus, Beenden. Linksklick öffnet das Fenster.
Eine zweite Instanz holt nur das Fenster der ersten nach vorn.

Ist Port 8099 schon belegt (etwa von einer zweiten, alten Steuerung), zeigt Llama Control das unten rechts an.

Autostart: `Llama Control.lnk` im Autostart-Ordner, startet `LlamaControl.exe --versteckt`.

## MCP-Schnittstelle (für KIs)

`LlamaControl.exe --mcp` spricht MCP über stdio (JSON-RPC 2.0, Protokoll 2025-06-18). In Claude Code eingetragen
am 08.12.2026, seit 13.12.2026 als `llama-control` (Scope user):

```
claude mcp add --scope user llama-control -- "D:\ai\claude\werkzeuge\llama_control_rs\LlamaControl.exe" --mcp
```

Werkzeuge: `status`, `modelle`, `modell_analyse`, `speicherplan` (auch mit `aenderungen`, ohne zu speichern),
`profile`, `profil_lesen`, `profil_speichern`, `starten`, `wechseln`, `stoppen`, `neustarten` (jeweils mit
`warten`), `protokoll`, `messwerte`, `testanfrage` (Prompt schicken, Antwort und Token/s zurück).

Analysen, Pläne und Profile rechnet der MCP-Prozess selbst. Start/Stopp/Wechsel gehen an die laufende Steuerung
(API 8099). Läuft keine, startet er sie **unsichtbar** (`--versteckt`): kein Fenster, kein Fokuswechsel, nur das
Symbol im Infobereich. eframe zeigt Fenster nach dem ersten Bild immer an; deshalb entsteht es außerhalb des
Bildschirms ohne Aktivierung und wird per `ShowWindow` ausgeblendet (getestet 08.12.: Vordergrund blieb beim
Programm der Nutzerin).

Die Steuer-API kann dafür jetzt auch `profil` bei `/start` und `/wechsel`, dazu `/neustart` und `GET /protokoll`.

## Was neu ist gegenüber der Python-Fassung

- **Sampling-Empfehlung je Modell** steht in `modelle.json` unter `"sampling"` (temp, top_p, top_k, min_p,
  presence_penalty, repeat_penalty). Neue Profile starten damit; der Knopf „Empfehlung des Modells“ erscheint
  nur, wenn das Feld da ist. Früher war das eine feste Regel für Modell-ids mit „qwen“.
- **Kein Sonderweg mehr für Qwen4.** `qwen4.ps1` wird nicht mehr aufgerufen; alle Werte sind im Fenster
  einstellbar und gelten für jedes Modell.
- **GGUF-Kopf wird gelesen:** Gewichte, Experten (MoE), Engram (`per_layer_token_embd`), MTP, Kontext,
  Attention-Schichten, Sliding Window (Muster je Schicht, Gemma 3 fest 5:1, Schleifen bei Inkling).
- **Speicherplan** vor dem Start: gestapelte Balken für GPU, RAM und SSD, Ampel (passt / knapp / passt nicht).
  Werte: Messung vom letzten Start > `kv_kib_je_token` in `modelle.json` > Schätzung aus dem GGUF.
- **Verteilung:** automatisch, alles auf GPU oder Experten-Cache (`-cmoe --moe-cache-mib`). Die Automatik
  legt lieber den Bildteil auf die CPU, als in den Cache-Modus zu gehen.
- **Engram-Wahl:** alle Fassungen im Modellordner und in `engram\` (eingebaut IQ4_NL, Q5_1, Q8_0, BF16) mit
  Größe und KLD (Unsloth); Ablage SSD (`--lazy-mode on`) oder RAM (`off`). Externe Fassung über `--ple`.
- **Messungen:** Nach jedem Start liest die Steuerung die Puffer aus `logs\start.log` (`-lv 4`) und den
  GPU-Zuwachs und speichert sie in `messwerte.json`. Der nächste Plan rechnet damit.
- **Live:** Token/s (Prompt, Ausgabe) aus `/metrics`, RAM und GPU je Modell.
- **Bibliothek durchsuchen:** findet neue GGUFs unter `D:\ai\ai_models` und trägt sie in `modelle.json` ein.
- Profile, `modelle.json`, Steuer-API und Updater wie bisher.

## Befunde beim ersten Test (08.12.2026, Qwen4 UD-IQ4_XS, Q8-Engram, 64K)

| Einstellung | GPU | RAM (llama-server) | Ausgabe |
|---|---|---|---|
| Experten-Cache, CPU-Anteil 0,90, mmap | 20,3 GB | 15,6 GB, RAM 96 % voll | 7 tok/s |
| alles auf GPU, `--load-mode mmap` | 22,1 GB | 20 GB, 0,1 GB frei | 95–104 tok/s |
| alles auf GPU, `--load-mode none`, `--cache-ram 2048` | 22,1 GB | **2 GB** | **110 tok/s** |

- `--lazy-mode` braucht kein mmap (llama.cpp `llama-model-loader.cpp`, Kommentar bei Zeile 1592). Mit mmap
  bleibt die 19-GB-Datei nach dem Hochladen im RAM eingeblendet. Deshalb im GPU-Modus `--load-mode none`.
- llama.cpp hält sonst bis zu **8 GB Prompt-Cache im RAM** (`--cache-ram`, Standard 8192). Profilwert jetzt 2048.
- `--moe-cache-cpu-share 0.90` aus dem Reddit-Post gilt für einen kleinen Cache. Fasst der Cache fast alle
  Experten, setzt die Steuerung 0.
- Qwen4-Gewichte sind 19,1 GiB (GGUF), nicht 16,5 wie in `qwen4.ps1` angenommen; deshalb Reserve 0,5 GB statt 1,6.
- „privat 26 GB“ im Task-Manager bei llama-server ist die Speicherzusage für die GPU-Belegung, kein RAM.

## Bauen

```
bauen.cmd          (release, kopiert die exe hierher)
bauen.cmd debug
```

Baut mit **6 Jobs und niedriger Priorität**. Mit 16 Jobs und voller Priorität ist der PC am 07.12. zweimal
hart abgestürzt (WHEA 18, Cache Hierarchy Error am Ryzen, APIC-ID 2 und 15); dabei wurden Dateien im
Cargo-Cache mit Null-Bytes überschrieben. Vor dem Bauen die laufende `LlamaControl.exe` beenden.
Prüfmodus ohne Fenster: `LlamaControl.exe --plan [modell-id]` gibt Analyse, Plan und Befehl aus.

## Dateien

- `src\main.rs` Start, Einzelinstanz, `--plan`
- `src\gguf.rs` GGUF-Kopf lesen
- `src\plan.rs` Analyse, Engram, Speicherplan, Startbefehl, Messwerte
- `src\kern.rs` Hintergrund-Thread: Start/Stopp/Wechsel, Beobachtung, Messung
- `src\ui.rs` Fenster (egui)
- `src\tray.rs` Infobereich mit eigener Nachrichtenschleife
- `src\api.rs` Steuer-API 8099 (`/status`, `/modelle`, `/protokoll`, `/wechsel`, `/start`, `/stopp`, `/neustart`, `/fenster`)
- `src\mcp.rs` MCP-Server (stdio)
- `src\updater.rs` llama.cpp-Updater
- `src\system.rs` RAM, GPU (NVML), Port→PID, Autostart
- `modelle.json`, `profile\`, `einstellungen.json`, `messwerte.json`, `logs\start.log` Daten neben der exe

## Fertige exe herunterladen

Neueste Version: **https://github.com/viktoschi/llama-control/releases/latest** – dort liegt
`LlamaControl-vX.Y.N-windows-x64.zip` (exe + README) mit SHA256-Datei.

`.github/workflows/build.yml` baut auf GitHub Actions (Windows, Rust stable):

- **Jeder Push auf `main`** wird automatisch eine neue Version `vX.Y.N` mit GitHub-Release. `X.Y` kommt aus
  `Cargo.toml`, `N` zählt von selbst hoch. Die Nummer wird auch in die exe geschrieben.
  Für einen größeren Sprung `version` in `Cargo.toml` hochsetzen (z. B. `0.2.0`), dann geht es bei `v0.2.0` weiter.
- **Pull Requests** und **von Hand** (Actions → build → Run workflow): nur Paket als Artefakt am Lauf (90 Tage).
- Ein von Hand gepushter Tag `vX.Y.Z` gibt ein Release mit genau dieser Nummer; sie muss zu `Cargo.toml` passen.

Vor dem Packen läuft `LlamaControl.exe --plan` als Selbsttest. Die Tags entstehen auf GitHub; lokal holt
`git fetch --tags` sie ab. `modelle.json` liegt nicht im Paket: neben die exe legen oder über
„Bibliothek durchsuchen“ anlegen.
