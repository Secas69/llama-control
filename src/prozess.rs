//! Dienste, die Llama Control selbst startet (LiteLLM, ComfyUI), und ihre Protokolldateien.
//! Die Dienste laufen unsichtbar und sind an die Steuerung gebunden: Endet sie – auch hart, etwa ueber den
//! Task-Manager –, beendet Windows die Dienste samt Unterprozessen. So bleibt kein Port belegt.

use crate::{system, threads, zeit};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectExtendedLimitInformation, SetInformationJobObject,
};

/// Job-Objekt (als Zahl, weil Zeiger nicht zwischen Threads wandern duerfen); 0 = nicht verfuegbar.
/// Das Handle bleibt absichtlich bis zum Programmende offen: sein Schliessen beendet die Dienste.
static JOB: OnceLock<usize> = OnceLock::new();

fn job() -> HANDLE {
    *JOB.get_or_init(|| unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return 0;
        }
        let mut grenzen: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        grenzen.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let ok = SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &grenzen as *const _ as *const _,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        if ok == 0 { 0 } else { job as usize }
    }) as HANDLE
}

/// Bindet einen selbst gestarteten Prozess an das Job-Objekt der Steuerung: endet sie, endet auch er.
pub fn an_steuerung_binden(kind: &Child) -> Result<(), String> {
    let job = job();
    if job.is_null() {
        return Err("Job-Objekt nicht verfuegbar.".into());
    }
    if unsafe { AssignProcessToJobObject(job, kind.as_raw_handle() as HANDLE) } == 0 {
        return Err(format!("Prozess konnte nicht an die Steuerung gebunden werden: {}", std::io::Error::last_os_error()));
    }
    Ok(())
}

/// Ein Dienst, von dem es hoechstens einen eigenen Prozess gibt
pub struct Dienstprozess(Mutex<Option<Child>>);

/// Was aus einem Start geworden ist
pub enum Anlauf {
    Bereit,
    Beendet(ExitStatus),
    /// inzwischen angehalten oder neu gestartet
    Ueberholt,
    Zeitablauf,
}

impl Dienstprozess {
    pub const fn neu() -> Dienstprozess {
        Dienstprozess(Mutex::new(None))
    }

    fn kind(&self) -> MutexGuard<'_, Option<Child>> {
        threads::sperren(&self.0)
    }

    /// PID, solange der Prozess laeuft
    pub fn pid(&self) -> Option<u32> {
        let mut kind = self.kind();
        let k = kind.as_mut()?;
        matches!(k.try_wait(), Ok(None)).then(|| k.id())
    }

    /// Startet den Dienst und haengt seine Ausgabe an `log` an; gibt die PID zurueck
    pub fn starten(&self, befehl: &mut Command, log: &Path, titel: &str) -> Result<u32, String> {
        self.beenden();
        befehl.env("PYTHONIOENCODING", "utf-8");
        let kind = ausgabe_nach(befehl, abschnitt(log, titel)?)?.spawn().map_err(|e| e.to_string())?;
        let job = job();
        if !job.is_null() {
            unsafe { AssignProcessToJobObject(job, kind.as_raw_handle() as HANDLE) };
        }
        let pid = kind.id();
        *self.kind() = Some(kind);
        Ok(pid)
    }

    /// Wartet, bis der gestartete Dienst antwortet (`bereit`) oder klar ist, dass daraus nichts wird
    pub fn abwarten(&self, pid: u32, frist: Duration, bereit: impl Fn() -> bool) -> Anlauf {
        let start = Instant::now();
        while start.elapsed() < frist {
            std::thread::sleep(Duration::from_millis(500));
            match self.kind().as_mut().filter(|k| k.id() == pid).map(Child::try_wait) {
                None => return Anlauf::Ueberholt,
                Some(Ok(Some(ende))) => return Anlauf::Beendet(ende),
                _ => {}
            }
            if bereit() {
                return Anlauf::Bereit;
            }
        }
        Anlauf::Zeitablauf
    }

    /// Beendet den Prozess mit allen Unterprozessen
    pub fn beenden(&self) {
        let kind = self.kind().take();
        if let Some(mut k) = kind {
            system::beenden(k.id(), true);
            let _ = k.wait();
        }
    }
}

// ---------------------------------------------------------------- Protokolldateien

/// Protokolldatei zum Anhaengen oeffnen und mit einer Ueberschrift versehen
fn abschnitt(log: &Path, titel: &str) -> Result<File, String> {
    let _ = std::fs::create_dir_all(log.parent().unwrap_or(log));
    let mut datei = File::options().create(true).append(true).open(log).map_err(|e| format!("{}: {e}", log.display()))?;
    let _ = writeln!(datei, "\n===== {} {titel} =====", zeit::uhrzeit());
    Ok(datei)
}

/// Ausgaben und Fehler des Programms in diese Datei schreiben lassen
pub fn ausgabe_nach(befehl: &mut Command, datei: File) -> Result<&mut Command, String> {
    let fehler = datei.try_clone().map_err(|e| e.to_string())?;
    Ok(befehl.stdin(Stdio::null()).stdout(datei).stderr(fehler))
}

/// Programm ausfuehren, abwarten und seine Ausgabe an `log` haengen; der Fehler nennt deren letzte Zeilen
pub fn ausfuehren(befehl: &mut Command, log: &Path, titel: &str) -> Result<(), String> {
    let aus = befehl.output().map_err(|e| e.to_string())?;
    if let Ok(mut datei) = abschnitt(log, titel) {
        let _ = datei.write_all(&aus.stdout);
        let _ = datei.write_all(&aus.stderr);
    }
    if aus.status.success() {
        return Ok(());
    }
    Err(ende(&String::from_utf8_lossy(&aus.stderr), 3, |z| !z.trim().is_empty()).join(" / "))
}

/// Die letzten Zeilen einer Protokolldatei, soweit `behalten` sie will (liest hoechstens die letzten 512 KB)
pub fn letzte_zeilen(log: &Path, anzahl: usize, behalten: impl Fn(&str) -> bool) -> Vec<String> {
    let Ok(mut datei) = File::open(log) else { return Vec::new() };
    let laenge = datei.metadata().map_or(0, |m| m.len());
    let _ = datei.seek(SeekFrom::Start(laenge.saturating_sub(512 * 1024)));
    let mut puffer = Vec::new();
    let _ = datei.read_to_end(&mut puffer);
    ende(&String::from_utf8_lossy(&puffer), anzahl, behalten).into_iter().map(str::to_string).collect()
}

fn ende(text: &str, anzahl: usize, behalten: impl Fn(&str) -> bool) -> Vec<&str> {
    let mut zeilen: Vec<&str> = text.lines().filter(|z| behalten(z)).collect();
    zeilen.drain(..zeilen.len().saturating_sub(anzahl));
    zeilen
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programm_mit_protokoll() {
        let log = std::env::temp_dir().join(format!("llama_control_prozess_{}", std::process::id())).join("x.log");
        let cmd = |zeile: &str| {
            let mut c = system::befehl("cmd.exe");
            c.args(["/c", zeile]);
            c
        };
        assert_eq!(ausfuehren(&mut cmd("echo eins"), &log, "gut"), Ok(()));
        let fehler = ausfuehren(&mut cmd("(echo a& echo b& echo.& echo c& echo d) 1>&2 & exit 3"), &log, "schlecht").unwrap_err();
        assert_eq!(fehler.replace(' ', ""), "b/c/d");
        assert!(ausfuehren(&mut system::befehl("gibt_es_nicht.exe"), &log, "fehlt").is_err());
        let alles = letzte_zeilen(&log, 100, |_| true).join("\n");
        assert!(alles.contains("gut =====\neins") && alles.contains("schlecht ====="), "{alles}");
        assert_eq!(letzte_zeilen(&log, 2, |z| !z.contains('d')).len(), 2);
        std::fs::remove_dir_all(log.parent().unwrap()).unwrap();
    }

    #[test]
    fn eigener_prozess_haengt_am_job() {
        use windows_sys::Win32::System::JobObjects::IsProcessInJob;
        let dir = std::env::temp_dir().join(format!("llama_control_job_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut befehl = system::befehl("ping.exe");
        befehl.args(["-n", "30", "127.0.0.1"]);
        let datei = File::create(dir.join("a.log")).unwrap();
        let mut kind = ausgabe_nach(&mut befehl, datei).unwrap().spawn().unwrap();
        an_steuerung_binden(&kind).unwrap();
        let mut drin = 0;
        let ok = unsafe { IsProcessInJob(kind.as_raw_handle() as HANDLE, job(), &mut drin) };
        let _ = kind.kill();
        let _ = kind.wait();
        let _ = std::fs::remove_dir_all(dir);
        assert!(ok != 0 && drin != 0);
    }

    #[test]
    fn anlauf_erkennt_ende_und_ablauf() {
        let dir = std::env::temp_dir().join(format!("llama_control_anlauf_{}", std::process::id()));
        let d = Dienstprozess::neu();
        let mut kurz = system::befehl("cmd.exe");
        let pid = d.starten(kurz.args(["/c", "exit 7"]), &dir.join("a.log"), "kurz").unwrap();
        assert!(matches!(d.abwarten(pid, Duration::from_secs(20), || false), Anlauf::Beendet(s) if s.code() == Some(7)));
        assert!(matches!(d.abwarten(pid + 1, Duration::from_secs(20), || true), Anlauf::Ueberholt));
        let mut lang = system::befehl("ping.exe");
        let pid = d.starten(lang.args(["-n", "30", "127.0.0.1"]), &dir.join("a.log"), "lang").unwrap();
        assert!(matches!(d.abwarten(pid, Duration::from_secs(20), || true), Anlauf::Bereit));
        assert!(matches!(d.abwarten(pid, Duration::ZERO, || true), Anlauf::Zeitablauf));
        assert_eq!(d.pid(), Some(pid));
        d.beenden();
        assert_eq!(d.pid(), None);
        let _ = std::fs::remove_dir_all(dir);
    }
}
