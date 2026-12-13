//! Windows-Hilfen: Speicher (RAM/GPU), Port -> PID, Prozessname, Beenden, Autostart.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};

pub const OHNE_FENSTER: u32 = 0x0800_0000;

pub fn befehl(programm: &str) -> Command {
    let mut c = Command::new(programm);
    c.creation_flags(OHNE_FENSTER);
    c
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

pub struct Gpu {
    pub gesamt: f64,
    pub belegt: f64,
    pub frei: f64,
    pub name: String,
}

static NVML: OnceLock<Option<nvml_wrapper::Nvml>> = OnceLock::new();

/// Speicher der ersten GPU in MiB (NVML, sonst nvidia-smi)
pub fn gpu() -> Option<Gpu> {
    let nvml = NVML.get_or_init(|| nvml_wrapper::Nvml::init().ok());
    if let Some(n) = nvml {
        if let Ok(d) = n.device_by_index(0) {
            if let Ok(m) = d.memory_info() {
                return Some(Gpu {
                    gesamt: m.total as f64 / 1048576.0,
                    belegt: m.used as f64 / 1048576.0,
                    frei: m.free as f64 / 1048576.0,
                    name: d.name().unwrap_or_default(),
                });
            }
        }
    }
    let aus = befehl("nvidia-smi")
        .args(["--query-gpu=memory.total,memory.used,memory.free,name", "--format=csv,noheader,nounits"])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&aus.stdout);
    let teile: Vec<&str> = text.lines().next()?.split(',').map(str::trim).collect();
    Some(Gpu {
        gesamt: teile.first()?.parse().ok()?,
        belegt: teile.get(1)?.parse().ok()?,
        frei: teile.get(2)?.parse().ok()?,
        name: teile.get(3).unwrap_or(&"").to_string(),
    })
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
    let ordner = Path::new(crate::konfig::LLAMA_ORDNER);
    let direkt = ordner.join("llama-server.exe");
    if direkt.exists() {
        return Some(direkt);
    }
    let mut stapel = vec![ordner.to_path_buf()];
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

pub fn gb(mib: f64) -> String {
    let mib = mib + 0.0;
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
