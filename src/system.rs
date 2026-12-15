//! Windows-Hilfen: Speicher (RAM/GPU), Port -> PID, Prozessname, Beenden, Autostart.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use windows_sys::Win32::Foundation::{CloseHandle, SYSTEMTIME};
use windows_sys::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows_sys::Win32::System::SystemInformation::{GetLocalTime, GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};

/// Kein Konsolenfenster fuer diesen Unterprozess
pub fn ohne_fenster(c: &mut Command) -> &mut Command {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    c.creation_flags(CREATE_NO_WINDOW)
}

pub fn befehl(programm: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut c = Command::new(programm);
    ohne_fenster(&mut c);
    c
}

/// Datei im Editor zeigen
pub fn im_editor(pfad: &Path) {
    let _ = Command::new("notepad.exe").arg(pfad).spawn();
}

fn ortszeit() -> SYSTEMTIME {
    unsafe {
        let mut t: SYSTEMTIME = std::mem::zeroed();
        GetLocalTime(&mut t);
        t
    }
}

/// HH:MM:SS
pub fn uhrzeit() -> String {
    let t = ortszeit();
    format!("{:02}:{:02}:{:02}", t.wHour, t.wMinute, t.wSecond)
}

/// TT.MM.JJJJ HH:MM
pub fn datum_uhrzeit() -> String {
    let t = ortszeit();
    format!("{:02}.{:02}.{} {:02}:{:02}", t.wDay, t.wMonth, t.wYear, t.wHour, t.wMinute)
}

/// JJJJ-MM-TT
pub fn heute() -> String {
    let t = ortszeit();
    format!("{:04}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay)
}

/// (gesamt, frei) Arbeitsspeicher in MiB
pub fn ram_mib() -> (f64, f64) {
    unsafe {
        let mut s: MEMORYSTATUSEX = std::mem::zeroed();
        s.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        if GlobalMemoryStatusEx(&mut s) == 0 {
            return (0.0, 0.0);
        }
        (s.ullTotalPhys as f64 / 1048576.0, s.ullAvailPhys as f64 / 1048576.0)
    }
}

/// Working Set eines Prozesses in MiB
pub fn prozess_ram_mib(pid: u32) -> f64 {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | 0x0010, 0, pid);
        if h.is_null() {
            return 0.0;
        }
        let mut z: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
        z.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        let ok = GetProcessMemoryInfo(h, &mut z, z.cb);
        CloseHandle(h);
        if ok == 0 { 0.0 } else { z.WorkingSetSize as f64 / 1048576.0 }
    }
}

pub fn prozess_name(pid: u32) -> Option<String> {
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
        let voll = String::from_utf16_lossy(&puffer[..laenge as usize]);
        Path::new(&voll).file_name().map(|n| n.to_string_lossy().into_owned())
    }
}

/// Tage seit 1970 fuer JJJJ-MM-TT (fuer Altersvergleiche genuegt das)
pub fn tage_seit_1970(d: &str) -> i64 {
    let teile: Vec<i64> = d.split('-').filter_map(|t| t.parse().ok()).collect();
    if teile.len() < 3 {
        return 0;
    }
    let (mut j, m, t) = (teile[0], teile[1], teile[2]);
    let m2 = if m <= 2 {
        j -= 1;
        m + 9
    } else {
        m - 3
    };
    let era = j.div_euclid(400);
    let yoe = j - era * 400;
    let doy = (153 * m2 + 2) / 5 + t - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// JJJJ-MM-TT aus Tagen seit 1970 (Umkehrung von `tage_seit_1970`)
pub fn datum(tage: i64) -> String {
    let z = tage + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let m2 = (5 * doy + 2) / 153;
    let (t, m) = (doy - (153 * m2 + 2) / 5 + 1, if m2 < 10 { m2 + 3 } else { m2 - 9 });
    format!("{:04}-{m:02}-{t:02}", yoe + era * 400 + (m <= 2) as i64)
}

pub struct Gpu {
    pub gesamt: f64,
    pub belegt: f64,
    pub frei: f64,
}

static NVML: OnceLock<Option<nvml_wrapper::Nvml>> = OnceLock::new();

/// Speicher der ersten GPU in MiB (NVML, sonst nvidia-smi)
pub fn gpu() -> Option<Gpu> {
    let nvml = NVML.get_or_init(|| nvml_wrapper::Nvml::init().ok());
    if let Some(n) = nvml
        && let Ok(d) = n.device_by_index(0)
        && let Ok(m) = d.memory_info()
    {
        return Some(Gpu { gesamt: m.total as f64 / 1048576.0, belegt: m.used as f64 / 1048576.0, frei: m.free as f64 / 1048576.0 });
    }
    let aus =
        befehl("nvidia-smi").args(["--query-gpu=memory.total,memory.used,memory.free", "--format=csv,noheader,nounits"]).output().ok()?;
    let text = String::from_utf8_lossy(&aus.stdout);
    let teile: Vec<&str> = text.lines().next()?.split(',').map(str::trim).collect();
    Some(Gpu { gesamt: teile.first()?.parse().ok()?, belegt: teile.get(1)?.parse().ok()?, frei: teile.get(2)?.parse().ok()? })
}

/// Hauptversion von CUDA, die der Treiber kann; None ohne NVIDIA-Karte
pub fn cuda_version() -> Option<u32> {
    let nvml = NVML.get_or_init(|| nvml_wrapper::Nvml::init().ok()).as_ref()?;
    nvml.device_by_index(0).ok()?;
    nvml.sys_cuda_driver_version().ok().map(|v| v as u32 / 1000)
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

/// Zufaelliger Schluessel aus dem Zufallsgenerator von Windows
pub fn zufall_hex(bytes: usize) -> String {
    use windows_sys::Win32::Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom};
    let mut puffer = vec![0u8; bytes];
    let r = unsafe { BCryptGenRandom(std::ptr::null_mut(), puffer.as_mut_ptr(), bytes as u32, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    assert_eq!(r, 0, "Zufallsgenerator von Windows antwortet nicht");
    crate::laden::hex(&puffer)
}

/// PID, die auf dem TCP-Port lauscht
pub fn port_pid(port: u16) -> Option<u32> {
    let aus = befehl("netstat").args(["-ano", "-p", "TCP"]).output().ok()?;
    let text = String::from_utf8_lossy(&aus.stdout);
    for zeile in text.lines() {
        let t: Vec<&str> = zeile.split_whitespace().collect();
        if t.len() >= 5 && t[0].eq_ignore_ascii_case("TCP") {
            let lokal_port = t[1].rsplit(':').next().unwrap_or("");
            if lokal_port == port.to_string() && t[2].ends_with(":0") {
                return t[4].parse().ok();
            }
        }
    }
    None
}

pub fn beenden(pid: u32, baum: bool) {
    let mut c = befehl("taskkill");
    c.args(["/PID", &pid.to_string(), "/F"]);
    if baum {
        c.arg("/T");
    }
    let _ = c.output();
}

pub fn llama_server_finden() -> Option<PathBuf> {
    #[cfg(debug_assertions)]
    if crate::attrappe::aktiv() {
        return std::env::current_exe().ok();
    }
    let ordner = crate::konfig::llama_ordner();
    let direkt = ordner.join("llama-server.exe");
    if direkt.exists() {
        return Some(direkt);
    }
    let mut stapel = vec![ordner];
    let mut treffer: Vec<PathBuf> = Vec::new();
    while let Some(o) = stapel.pop() {
        for e in std::fs::read_dir(&o).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                stapel.push(p);
            } else if p.file_name().map(|n| n.eq_ignore_ascii_case("llama-server.exe")).unwrap_or(false) {
                treffer.push(p);
            }
        }
    }
    treffer.into_iter().max_by_key(|p| p.metadata().and_then(|m| m.modified()).ok())
}

fn autostart_lnk() -> PathBuf {
    let appdata = std::env::var("APPDATA").unwrap_or_default();
    PathBuf::from(appdata).join(r"Microsoft\Windows\Start Menu\Programs\Startup").join(format!("{}.lnk", crate::konfig::NAME))
}

pub fn autostart_an() -> bool {
    autostart_lnk().exists()
}

pub fn autostart_umschalten() -> Result<bool, String> {
    let lnk = autostart_lnk();
    if lnk.exists() {
        std::fs::remove_file(&lnk).map_err(|e| e.to_string())?;
        return Ok(false);
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let ordner = exe.parent().unwrap_or(Path::new(".")).to_path_buf();
    let ps = format!(
        "$ws = New-Object -ComObject WScript.Shell; $l = $ws.CreateShortcut('{}'); $l.TargetPath = '{}'; $l.Arguments = '--versteckt'; $l.WorkingDirectory = '{}'; $l.Save()",
        lnk.display(),
        exe.display(),
        ordner.display()
    );
    let _ = befehl("powershell.exe").args(["-NoProfile", "-Command", &ps]).output();
    if lnk.exists() { Ok(true) } else { Err("Verknüpfung konnte nicht angelegt werden.".into()) }
}

/// MiB als GB-Text mit Komma
pub fn gb(mib: f64) -> String {
    let mib = mib + 0.0; // macht aus -0.0 eine 0.0, sonst steht „-0,0“ da
    format!("{:.1}", mib / 1024.0).replace('.', ",")
}

/// Hauptfenster dieses Prozesses (Titel = konfig::NAME) direkt ueber Windows zeigen/verbergen.
/// egui/winit ignoriert das Ausblenden direkt nach dem Start, daher dieser Weg.
pub fn fenster_zeigen(zeigen: bool) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, GetWindowThreadProcessId, SW_HIDE, SW_SHOWNORMAL, SetForegroundWindow, ShowWindow,
    };
    let titel = breit(crate::konfig::NAME);
    unsafe {
        let h = FindWindowW(std::ptr::null(), titel.as_ptr());
        if h.is_null() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(h, &mut pid);
        if pid != std::process::id() {
            return false;
        }
        if zeigen {
            ShowWindow(h, SW_SHOWNORMAL);
            SetForegroundWindow(h);
        } else {
            ShowWindow(h, SW_HIDE);
        }
        true
    }
}

/// Text als nullterminierte UTF-16-Zeichenkette fuer Win32-Aufrufe
pub fn breit(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Die letzten `zeilen` Zeilen einer Textdatei (liest hoechstens die letzten 512 KB)
pub fn datei_ende(pfad: &Path, zeilen: usize) -> String {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = std::fs::File::open(pfad) else { return String::new() };
    let laenge = f.metadata().map(|m| m.len()).unwrap_or(0);
    let ab = laenge.saturating_sub(512 * 1024);
    let _ = f.seek(SeekFrom::Start(ab));
    let mut puffer = Vec::new();
    let _ = f.read_to_end(&mut puffer);
    let text = String::from_utf8_lossy(&puffer);
    let alle: Vec<&str> = text.lines().collect();
    alle[alle.len().saturating_sub(zeilen)..].join("\n")
}

/// Namen aller Windows-Benutzervariablen, die nach einem API-Schluessel aussehen
pub fn schluessel_variablen() -> Vec<String> {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, KEY_READ, RegCloseKey, RegEnumValueW, RegOpenKeyExW};
    let mut namen = Vec::new();
    let mut h = std::ptr::null_mut();
    unsafe {
        if RegOpenKeyExW(HKEY_CURRENT_USER, breit("Environment").as_ptr(), 0, KEY_READ, &mut h) != 0 {
            return namen;
        }
        for i in 0.. {
            let mut puffer = [0u16; 512];
            let mut laenge = puffer.len() as u32;
            let nichts = std::ptr::null_mut();
            if RegEnumValueW(
                h,
                i,
                puffer.as_mut_ptr(),
                &mut laenge,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                nichts,
            ) != 0
            {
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

/// Aktueller Wert einer Windows-Benutzervariable (HKCU\\Environment), unabhaengig vom Startzeitpunkt
/// (leere Werte zaehlen als nicht gesetzt)
pub fn benutzer_variable(name: &str) -> Option<String> {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_NOEXPAND, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ, RegGetValueW};
    let schluessel = breit("Environment");
    let wert = breit(name);
    let mut puffer = vec![0u16; 4096];
    let mut groesse = (puffer.len() * 2) as u32;
    let ok = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            schluessel.as_ptr(),
            wert.as_ptr(),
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

#[cfg(test)]
mod tests {
    use super::{datum, tage_seit_1970};

    #[test]
    fn tage() {
        assert_eq!(tage_seit_1970("1970-01-01"), 0);
        assert_eq!(tage_seit_1970("2024-03-01") - tage_seit_1970("2024-02-28"), 2);
        assert_eq!(tage_seit_1970("2026-12-15"), 20802);
        for tag in (0..40_000).step_by(17) {
            assert_eq!(tage_seit_1970(&datum(tag)), tag);
        }
        assert_eq!(datum(20_802), "2026-12-15");
    }

    #[test]
    fn gb_ohne_negative_null() {
        assert_eq!(super::gb(-0.0), "0,0");
        assert_eq!(super::gb(1536.0), "1,5");
    }
}
