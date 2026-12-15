//! Dienste, die Llama Control selbst startet (LiteLLM, ComfyUI): unsichtbar, mit Protokolldatei und
//! an die Steuerung gebunden. Endet die Steuerung – auch hart, etwa ueber den Task-Manager –,
//! beendet Windows die Dienste samt Unterprozessen. So bleibt kein Port belegt.

use crate::system;
use std::io::Write;
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Mutex, MutexGuard, OnceLock};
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

/// Ein Dienst, von dem es hoechstens einen eigenen Prozess gibt
pub struct Dienstprozess(Mutex<Option<Child>>);

impl Dienstprozess {
    pub const fn neu() -> Dienstprozess {
        Dienstprozess(Mutex::new(None))
    }

    fn kind(&self) -> MutexGuard<'_, Option<Child>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// PID, solange der Prozess laeuft
    pub fn pid(&self) -> Option<u32> {
        let mut kind = self.kind();
        let k = kind.as_mut()?;
        matches!(k.try_wait(), Ok(None)).then(|| k.id())
    }

    /// Ergebnis, wenn der gestartete Prozess sich beendet hat
    pub fn ende(&self) -> Option<ExitStatus> {
        self.kind().as_mut()?.try_wait().ok().flatten()
    }

    /// Startet den Dienst und haengt seine Ausgabe an `log` an; gibt die PID zurueck
    pub fn starten(&self, befehl: &mut Command, log: &Path, titel: &str) -> Result<u32, String> {
        self.beenden();
        let mut aus = log_oeffnen(log)?;
        let _ = writeln!(aus, "\n===== {} {titel} =====", system::uhrzeit());
        let fehler = aus.try_clone().map_err(|e| e.to_string())?;
        system::ohne_fenster(befehl);
        let kind =
            befehl.env("PYTHONIOENCODING", "utf-8").stdin(Stdio::null()).stdout(aus).stderr(fehler).spawn().map_err(|e| e.to_string())?;
        let job = job();
        if !job.is_null() {
            unsafe { AssignProcessToJobObject(job, kind.as_raw_handle() as HANDLE) };
        }
        let pid = kind.id();
        *self.kind() = Some(kind);
        Ok(pid)
    }

    /// Beendet den Prozess mit allen Unterprozessen (litellm.exe ist nur ein Starter fuer Python)
    pub fn beenden(&self) {
        let kind = self.kind().take();
        if let Some(mut k) = kind {
            system::beenden(k.id(), true);
            let _ = k.wait();
        }
    }
}

/// Protokolldatei zum Anhaengen oeffnen, Ordner bei Bedarf anlegen
pub fn log_oeffnen(pfad: &Path) -> Result<std::fs::File, String> {
    if let Some(o) = pfad.parent() {
        let _ = std::fs::create_dir_all(o);
    }
    std::fs::OpenOptions::new().create(true).append(true).open(pfad).map_err(|e| format!("{}: {e}", pfad.display()))
}
