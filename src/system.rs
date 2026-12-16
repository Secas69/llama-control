//! Windows-Hilfen: Programme starten und beenden, Ports, Dateien, Grafiktreiber, Autostart, Benutzervariablen.

use crate::konfig;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};

/// Text als nullterminierte UTF-16-Zeichenkette fuer Win32-Aufrufe
pub fn breit(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

// ---------------------------------------------------------------- Programme und Ports

/// Programm, das kein Konsolenfenster oeffnet
pub fn befehl(programm: impl AsRef<std::ffi::OsStr>) -> Command {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut c = Command::new(programm);
    c.creation_flags(CREATE_NO_WINDOW);
    c
}

/// Datei im Editor zeigen
pub fn im_editor(pfad: &Path) {
    let _ = Command::new("notepad.exe").arg(pfad).spawn();
}

/// Ordner im Explorer zeigen; fehlt er noch, wird er angelegt
pub fn im_explorer(ordner: &Path) {
    let _ = std::fs::create_dir_all(ordner);
    let _ = Command::new("explorer").arg(ordner).spawn();
}

/// Dateiname des Programms, das unter dieser PID laeuft
pub fn prozess_name(pid: u32) -> Option<String> {
    programm_pfad(pid)?.file_name().map(|n| n.to_string_lossy().into_owned())
}

/// Voller Pfad des Programms, das unter dieser PID laeuft
pub fn programm_pfad(pid: u32) -> Option<PathBuf> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let mut puffer = [0u16; 1024];
        let mut laenge = puffer.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, puffer.as_mut_ptr(), &mut laenge);
        CloseHandle(h);
        if ok == 0 {
            return None;
        }
        Some(PathBuf::from(String::from_utf16_lossy(&puffer[..laenge as usize])))
    }
}

/// PID, die auf dem TCP-Port lauscht
pub fn port_pid(port: u16) -> Option<u32> {
    let aus = befehl("netstat").args(["-ano", "-p", "TCP"]).output().ok()?;
    let text = String::from_utf8_lossy(&aus.stdout);
    text.lines().find_map(|zeile| {
        let t: Vec<&str> = zeile.split_whitespace().collect();
        let [art, lokal, fern, _, pid, ..] = t[..] else { return None };
        let passt = art.eq_ignore_ascii_case("TCP") && fern.ends_with(":0") && lokal.rsplit(':').next()? == port.to_string();
        if passt { pid.parse().ok() } else { None }
    })
}

/// Prozess sofort beenden, auf Wunsch samt allen Unterprozessen
pub fn beenden(pid: u32, baum: bool) {
    let mut c = befehl("taskkill");
    c.args(["/PID", &pid.to_string(), "/F"]);
    if baum {
        c.arg("/T");
    }
    let _ = c.output();
}

// ---------------------------------------------------------------- Dateien

/// Alle Dateien unter einem Ordner, auch in Unterordnern
pub fn dateien_unter(ordner: &Path) -> Vec<PathBuf> {
    let mut dateien = Vec::new();
    let mut stapel = vec![ordner.to_path_buf()];
    while let Some(o) = stapel.pop() {
        for pfad in dateien_in(&o) {
            if pfad.is_dir() { stapel.push(pfad) } else { dateien.push(pfad) }
        }
    }
    dateien
}

/// Was direkt in einem Ordner liegt; leer, wenn es ihn nicht gibt
pub fn dateien_in(ordner: &Path) -> impl Iterator<Item = PathBuf> + use<> {
    std::fs::read_dir(ordner).into_iter().flatten().flatten().map(|e| e.path())
}

/// Dateiname in Kleinbuchstaben, zum Vergleichen
pub fn name_klein(pfad: &Path) -> String {
    pfad.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// Freier Platz auf dem Laufwerk dieses Ordners in GB
pub fn platz_gb(ordner: &Path) -> Option<u64> {
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    // der Ordner selbst muss noch nicht da sein
    let da = ordner.ancestors().find(|p| p.is_dir())?;
    let mut frei = 0u64;
    let ok = unsafe { GetDiskFreeSpaceExW(breit(&da.to_string_lossy()).as_ptr(), &mut frei, std::ptr::null_mut(), std::ptr::null_mut()) };
    (ok != 0).then_some(frei / (1 << 30))
}

// ---------------------------------------------------------------- Grafiktreiber und Zufall

/// Schnittstelle des NVIDIA-Treibers; None ohne NVIDIA-Karte
pub fn nvml() -> Option<&'static nvml_wrapper::Nvml> {
    static NVML: OnceLock<Option<nvml_wrapper::Nvml>> = OnceLock::new();
    NVML.get_or_init(|| nvml_wrapper::Nvml::init().ok()).as_ref()
}

/// Hauptversion von CUDA, die der Treiber kann; None ohne NVIDIA-Karte
pub fn cuda_version() -> Option<u32> {
    let nvml = nvml()?;
    nvml.device_by_index(0).ok()?;
    nvml.sys_cuda_driver_version().ok().map(|v| v as u32 / 1000)
}

/// Zufaelliger Schluessel aus dem Zufallsgenerator von Windows
pub fn zufall_hex(bytes: usize) -> String {
    use windows_sys::Win32::Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom};
    let mut puffer = vec![0u8; bytes];
    let r = unsafe { BCryptGenRandom(std::ptr::null_mut(), puffer.as_mut_ptr(), bytes as u32, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    assert_eq!(r, 0, "Zufallsgenerator von Windows antwortet nicht");
    crate::kodierung::hex(&puffer)
}

// ---------------------------------------------------------------- Autostart

fn autostart_lnk() -> PathBuf {
    let appdata = std::env::var("APPDATA").unwrap_or_default();
    PathBuf::from(appdata).join(r"Microsoft\Windows\Start Menu\Programs\Startup").join(format!("{}.lnk", konfig::NAME))
}

pub fn autostart_an() -> bool {
    autostart_lnk().exists()
}

pub fn autostart_umschalten() -> Result<(), String> {
    let lnk = autostart_lnk();
    if lnk.exists() {
        return std::fs::remove_file(&lnk).map_err(|e| e.to_string());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let ps = format!(
        "$ws = New-Object -ComObject WScript.Shell; $l = $ws.CreateShortcut('{}'); $l.TargetPath = '{}'; $l.Arguments = '--versteckt'; $l.WorkingDirectory = '{}'; $l.Save()",
        lnk.display(),
        exe.display(),
        exe.parent().unwrap_or(Path::new(".")).display()
    );
    let _ = befehl("powershell.exe").args(["-NoProfile", "-Command", &ps]).output();
    if lnk.exists() { Ok(()) } else { Err("Verknüpfung konnte nicht angelegt werden.".into()) }
}

// ---------------------------------------------------------------- Windows-Benutzervariablen

/// Namen aller Windows-Benutzervariablen, die nach einem API-Schluessel aussehen
pub fn schluessel_variablen() -> Vec<String> {
    use std::ptr::null_mut;
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, KEY_READ, RegCloseKey, RegEnumValueW, RegOpenKeyExW};
    let mut namen = Vec::new();
    let mut h = null_mut();
    unsafe {
        if RegOpenKeyExW(HKEY_CURRENT_USER, breit("Environment").as_ptr(), 0, KEY_READ, &mut h) != 0 {
            return namen;
        }
        for i in 0.. {
            let mut puffer = [0u16; 512];
            let mut laenge = puffer.len() as u32;
            if RegEnumValueW(h, i, puffer.as_mut_ptr(), &mut laenge, null_mut(), null_mut(), null_mut(), null_mut()) != 0 {
                break;
            }
            let name = String::from_utf16_lossy(&puffer[..laenge as usize]);
            if name.to_uppercase().ends_with("_KEY") {
                namen.push(name);
            }
        }
        RegCloseKey(h);
    }
    namen.sort();
    namen
}

/// Aktueller Wert einer Windows-Benutzervariable (HKCU\Environment), unabhaengig vom Startzeitpunkt
/// (leere Werte zaehlen als nicht gesetzt)
pub fn benutzer_variable(name: &str) -> Option<String> {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_NOEXPAND, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ, RegGetValueW};
    let mut puffer = vec![0u16; 4096];
    let mut groesse = (puffer.len() * 2) as u32;
    let ok = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            breit("Environment").as_ptr(),
            breit(name).as_ptr(),
            RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND,
            std::ptr::null_mut(),
            puffer.as_mut_ptr() as *mut _,
            &mut groesse,
        )
    };
    if ok != 0 {
        return None;
    }
    let n = (groesse as usize / 2).saturating_sub(1).min(puffer.len());
    let wert = String::from_utf16_lossy(&puffer[..n]).trim().to_string();
    (!wert.is_empty()).then_some(wert)
}
