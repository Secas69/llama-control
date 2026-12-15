//! Arbeitsspeicher und Grafikspeicher. Alle Groessen in MiB, fuer die Anzeige in GB.

use crate::system;
use std::path::Path;
use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ};

/// Bytes je MiB
pub const MIB: f64 = 1_048_576.0;

/// Speicher des PCs; ohne NVIDIA-Karte sind die GPU-Werte 0
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Speicher {
    pub gpu_gesamt: f64,
    pub gpu_belegt: f64,
    pub gpu_frei: f64,
    pub ram_gesamt: f64,
    pub ram_frei: f64,
}

impl Speicher {
    /// Lage in diesem Augenblick
    pub fn jetzt() -> Speicher {
        #[cfg(debug_assertions)]
        if let Some(s) = zum_testen() {
            return s;
        }
        let (gpu_gesamt, gpu_belegt, gpu_frei) = gpu().unwrap_or_default();
        let (ram_gesamt, ram_frei) = ram().unwrap_or_default();
        Speicher { gpu_gesamt, gpu_belegt, gpu_frei, ram_gesamt, ram_frei }
    }

    /// Lage, wenn ein Modell, das so viel belegt, beendet ist
    pub fn ohne_modell(self, gpu: f64, ram: f64) -> Speicher {
        Speicher { gpu_frei: self.gpu_frei + gpu, ram_frei: self.ram_frei + ram, ..self }
    }
}

/// Feste Werte statt der echten: LLAMA_TEST_SPEICHER=gpu_frei,gpu_gesamt,ram_frei,ram_gesamt (MiB)
#[cfg(debug_assertions)]
fn zum_testen() -> Option<Speicher> {
    let text = std::env::var("LLAMA_TEST_SPEICHER").ok()?;
    let w: Vec<f64> = text.split(',').filter_map(|x| x.trim().parse().ok()).collect();
    let [gpu_frei, gpu_gesamt, ram_frei, ram_gesamt] = w[..] else { return None };
    Some(Speicher { gpu_gesamt, gpu_belegt: gpu_gesamt - gpu_frei, gpu_frei, ram_gesamt, ram_frei })
}

/// (gesamt, frei)
fn ram() -> Option<(f64, f64)> {
    unsafe {
        let mut s: MEMORYSTATUSEX = std::mem::zeroed();
        s.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        (GlobalMemoryStatusEx(&mut s) != 0).then(|| (s.ullTotalPhys as f64 / MIB, s.ullAvailPhys as f64 / MIB))
    }
}

/// (gesamt, belegt, frei) der ersten Karte: ueber NVML, sonst nvidia-smi
fn gpu() -> Option<(f64, f64, f64)> {
    if let Some(m) = system::nvml().and_then(|n| n.device_by_index(0).ok()?.memory_info().ok()) {
        return Some((m.total as f64 / MIB, m.used as f64 / MIB, m.free as f64 / MIB));
    }
    let abfrage = ["--query-gpu=memory.total,memory.used,memory.free", "--format=csv,noheader,nounits"];
    let aus = system::befehl("nvidia-smi").args(abfrage).output().ok()?;
    let text = String::from_utf8_lossy(&aus.stdout);
    let mut werte = text.lines().next()?.split(',').map(|w| w.trim().parse().ok());
    Some((werte.next()??, werte.next()??, werte.next()??))
}

/// Arbeitsspeicher eines Prozesses (Working Set)
pub fn ram_von_prozess(pid: u32) -> f64 {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ, 0, pid);
        if h.is_null() {
            return 0.0;
        }
        let mut z: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
        z.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        let ok = GetProcessMemoryInfo(h, &mut z, z.cb);
        CloseHandle(h);
        if ok == 0 { 0.0 } else { z.WorkingSetSize as f64 / MIB }
    }
}

/// Groesse einer Datei; 0, wenn es sie nicht gibt
pub fn von_datei(pfad: &Path) -> f64 {
    std::fs::metadata(pfad).map_or(0.0, |m| m.len() as f64 / MIB)
}

/// MiB als GB-Text mit Komma
pub fn gb(mib: f64) -> String {
    let mib = mib + 0.0; // macht aus -0.0 eine 0.0, sonst steht „-0,0“ da
    format!("{:.1}", mib / 1024.0).replace('.', ",")
}

#[cfg(test)]
mod tests {
    #[test]
    fn gb_ohne_negative_null() {
        assert_eq!(super::gb(-0.0), "0,0");
        assert_eq!(super::gb(1536.0), "1,5");
    }
}
