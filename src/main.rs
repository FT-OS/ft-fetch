//! FT Fetch — privacy-safe system information for FT Linux.
//!
//! Default output contains only locally discoverable, non-sensitive facts.
//! It never prints: username, home path, IP addresses, serial numbers,
//! device/part UUIDs, hostname, or installed-package lists. GPU output is
//! vendor/device class only. `--json` emits the documented ft-fetch/1 schema:
//! {"schema":"ft-fetch/1","generated_by":"ft-fetch 0.1.0","sections":{...}}

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

const VERSION: &str = "0.1.0";

fn read(path: &str) -> String { std::fs::read_to_string(path).unwrap_or_default() }

pub fn parse_os_release(content: &str) -> BTreeMap<String, String> {
    let mut m = BTreeMap::new();
    for line in content.lines() {
        if let Some((k, v)) = line.split_once('=') {
            m.insert(k.trim().to_string(), v.trim().trim_matches('"').to_string());
        }
    }
    m
}
pub fn parse_meminfo_kib(content: &str, key: &str) -> Option<u64> {
    content.lines().find(|l| l.starts_with(key)).and_then(|l| l.split_whitespace().nth(1)).and_then(|v| v.parse().ok())
}
pub fn parse_cpuinfo(content: &str) -> (String, usize) {
    let model = content.lines().find(|l| l.starts_with("model name")).map(|l| l.split(':').nth(1).map(|s| s.trim().to_string()).unwrap_or_default()).unwrap_or_default();
    let n = content.lines().filter(|l| l.starts_with("processor")).count();
    (model, n)
}
pub fn parse_uptime_secs(content: &str) -> Option<f64> {
    content.split_whitespace().next().and_then(|v| v.parse().ok())
}
pub fn fmt_human_secs(s: f64) -> String {
    let s = s as u64;
    let (d, h, m) = (s / 86400, (s % 86400) / 3600, (s % 3600) / 60);
    if d > 0 { format!("{d}d {h}h {m}m") } else if h > 0 { format!("{h}h {m}m") } else { format!("{m}m") }
}
pub fn mib(kib: u64) -> u64 { kib / 1024 }

fn gpu_info() -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir("/sys/class/drm") {
        let mut entries: Vec<_> = rd.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let name = e.file_name().to_string_lossy().to_string();
            if !name.starts_with("card") || name.contains('-') { continue; }
            let vendor_path = e.path().join("device/vendor");
            let device_path = e.path().join("device/device");
            let v = read(&vendor_path.to_string_lossy()).trim().to_string();
            let d = read(&device_path.to_string_lossy()).trim().to_string();
            if v.is_empty() { continue; }
            let vendor_name = match v.as_str() {
                "0x8086" => "Intel",
                "0x1002" => "AMD",
                "0x10de" => "NVIDIA",
                other => other,
            };
            out.push(format!("{vendor_name} ({v}:{d})"));
        }
    }
    out
}

fn disk_summary() -> Option<(u64, u64)> {
    // statvfs on / : (total MiB, available MiB)
    let cstr = std::ffi::CString::new("/").unwrap();
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::statvfs(cstr.as_ptr(), &mut st) };
    if rc != 0 { return None; }
    let total = (st.f_blocks as u64) * (st.f_frsize as u64) / (1024 * 1024);
    let avail = (st.f_bavail as u64) * (st.f_frsize as u64) / (1024 * 1024);
    Some((total, avail))
}

fn kernel_files() -> Vec<String> {
    let mut v = Vec::new();
    if let Ok(rd) = std::fs::read_dir("/boot") {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            if n.starts_with("vmlinuz") { v.push(n); }
        }
    }
    v.sort();
    v
}

fn socket_probe(path: &str, request: &str) -> Option<String> {
    let mut s = UnixStream::connect(path).ok()?;
    s.set_read_timeout(Some(Duration::from_millis(700))).ok()?;
    s.set_write_timeout(Some(Duration::from_millis(700))).ok()?;
    s.write_all(request.as_bytes()).ok()?;
    let mut buf = [0u8; 4096];
    let n = s.read(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf[..n]).trim().to_string())
}

pub fn gather() -> BTreeMap<String, serde_json::Value> {
    use serde_json::{json, Value};
    let mut sections: BTreeMap<String, Value> = BTreeMap::new();
    let osr = parse_os_release(&read("/etc/os-release"));
    sections.insert("os".into(), json!({
        "name": osr.get("NAME").cloned().unwrap_or_else(|| "FT Linux".into()),
        "id": osr.get("ID").cloned().unwrap_or_default(),
        "version": osr.get("VERSION_ID").cloned().unwrap_or_default(),
        "pretty_name": osr.get("PRETTY_NAME").cloned().unwrap_or_default(),
    }));
    sections.insert("kernel".into(), json!({
        "release": read("/proc/sys/kernel/osrelease").trim(),
        "arch": std::env::consts::ARCH,
    }));
    let up = parse_uptime_secs(&read("/proc/uptime")).unwrap_or(0.0);
    sections.insert("system".into(), json!({
        "uptime": fmt_human_secs(up),
        "boot_mode": if std::path::Path::new("/sys/firmware/efi").exists() { "UEFI" } else { "BIOS/legacy or unknown" },
        "init": read("/proc/1/comm").trim(),
    }));
    let (model, cores) = parse_cpuinfo(&read("/proc/cpuinfo"));
    let mem = read("/proc/meminfo");
    sections.insert("hardware".into(), json!({
        "cpu_model": model,
        "cpu_count": cores,
        "gpu": gpu_info(),
        "memory_total_mib": parse_meminfo_kib(&mem, "MemTotal:").map(mib),
        "memory_available_mib": parse_meminfo_kib(&mem, "MemAvailable:").map(mib),
        "swap_total_mib": parse_meminfo_kib(&mem, "SwapTotal:").map(mib),
    }));
    if let Some((t, a)) = disk_summary() {
        sections.insert("storage".into(), json!({"root_total_mib": t, "root_available_mib": a}));
    }
    sections.insert("session".into(), json!({
        "desktop": std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default(),
        "session": std::env::var("DESKTOP_SESSION").unwrap_or_default(),
        "display_protocol": if std::env::var_os("WAYLAND_DISPLAY").is_some() { "Wayland" } else if std::env::var_os("DISPLAY").is_some() { "X11" } else { "" },
        "shell": std::env::var("SHELL").ok().and_then(|s| s.rsplit('/').next().map(|x| x.to_string())).unwrap_or_default(),
        "terminal": std::env::var("TERM").unwrap_or_default(),
    }));
    sections.insert("kernels".into(), json!({"boot_images": kernel_files()}));
    // FT services (availability only — no package list disclosure)
    let mut ft = serde_json::Map::new();
    ft.insert("pkg_daemon_socket".into(), json!(std::path::Path::new("/run/ftpkgd.sock").exists()));
    if let Some(r) = socket_probe("/run/ftpkgd.sock", "{\"op\":\"ping\"}\n") {
        ft.insert("pkg_daemon".into(), json!(r.contains("\"ok\":true") || r.contains("\"ok\": true")));
    }
    let db_path = "/var/lib/ftpkg/db.json";
    if let Ok(db) = std::fs::read_to_string(db_path) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&db) {
            let count = v["packages"].as_object().map(|o| o.len()).unwrap_or(0);
            ft.insert("native_package_count".into(), json!(count));
        }
    }
    ft.insert("luma_socket".into(), json!(std::path::Path::new("/run/ft-luma.sock").exists()));
    sections.insert("ft".into(), Value::Object(ft));
    sections
}

const LOGO: &str = r"
 ███████╗████████╗     ██╗     ██╗███╗   ██╗██╗   ██╗██╗  ██╗
 ██╔════╝╚══██╔══╝     ██║     ██║████╗  ██║██║   ██║╚██╗██╔╝
 █████╗     ██║        ██║     ██║██╔██╗ ██║██║   ██║ ╚███╔╝
 ██╔══╝     ██║        ██║     ██║██║╚██╗██║██║   ██║ ██╔██╗
 ██║        ██║        ███████╗██║██║ ╚████║╚██████╔╝██╔╝ ██╗
 ╚═╝        ╚═╝        ╚══════╝╚═╝╚═╝  ╚═══╝ ╚═════╝ ╚═╝  ╚═╝
";

fn print_human(sections: &BTreeMap<String, serde_json::Value>, color: bool, logo: bool) {
    use serde_json::Value;
    let c = |code: &str, s: &str| if color { format!("\x1b[{code}m{s}\x1b[0m") } else { s.to_string() };
    if logo { println!("{}", c("36", LOGO.trim_matches('\n'))); }
    let get = |sec: &str, key: &str| sections.get(sec).and_then(|s| s.get(key)).cloned().unwrap_or(Value::Null);
    println!("{}", c("1;36", &get("os", "pretty_name").as_str().unwrap_or("FT Linux").to_string()));
    let ver = get("os", "version"); let rel = get("os", "version");
    let _ = (ver, rel);
    let mut row = |label: &str, val: String| { if !val.is_empty() && val != "null" { println!("{} {}", c("36", &format!("{label:>12}")), val); } };
    row("OS", get("os", "pretty_name").as_str().unwrap_or("").to_string());
    row("Kernel", format!("{} ({})", get("kernel", "release").as_str().unwrap_or(""), get("kernel", "arch").as_str().unwrap_or("")));
    row("Uptime", get("system", "uptime").as_str().unwrap_or("").to_string());
    row("Boot", format!("{} · init {}", get("system", "boot_mode").as_str().unwrap_or(""), get("system", "init").as_str().unwrap_or("")));
    row("CPU", format!("{} ({} threads)", get("hardware", "cpu_model").as_str().unwrap_or("unknown"), get("hardware", "cpu_count").as_u64().unwrap_or(0)));
    if let Some(g) = get("hardware", "gpu").as_array() { for x in g { row("GPU", x.as_str().unwrap_or("").to_string()); } }
    row("Memory", format!("{} MiB used of {} MiB", {
        let t = get("hardware", "memory_total_mib").as_u64().unwrap_or(0);
        let a = get("hardware", "memory_available_mib").as_u64().unwrap_or(0);
        t.saturating_sub(a)
    }, get("hardware", "memory_total_mib").as_u64().unwrap_or(0)));
    row("Disk (/)", format!("{} MiB free of {} MiB", get("storage", "root_available_mib").as_u64().unwrap_or(0), get("storage", "root_total_mib").as_u64().unwrap_or(0)));
    row("Desktop", {
        let d = get("session", "desktop").as_str().unwrap_or("").to_string();
        let p = get("session", "display_protocol").as_str().unwrap_or("").to_string();
        if d.is_empty() && p.is_empty() { String::new() } else { format!("{d} ({p})") }
    });
    row("Shell", get("session", "shell").as_str().unwrap_or("").to_string());
    if let Some(k) = get("kernels", "boot_images").as_array() {
        if !k.is_empty() { row("Kernels", k.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(", ")); }
    }
    if let Some(n) = get("ft", "native_package_count").as_u64() { row("FT packages", n.to_string()); }
    let luma = get("ft", "luma_socket").as_bool().unwrap_or(false);
    row("LUMA", if luma { "socket present".into() } else { "not installed".into() });
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version" || a == "-v") { println!("ft-fetch {VERSION}"); return; }
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("FT Fetch — privacy-safe FT Linux system information");
        println!("Usage: ft-fetch [--json] [--plain] [--minimal] [--logo] [--no-color] [--version] [--help]");
        println!("  --json     machine-readable ft-fetch/1 schema (stdout, no color)");
        println!("  --minimal  only OS/kernel/CPU/memory sections");
        println!("  --logo     show FT ASCII logo");
        println!("Privacy: never prints username, hostname, home path, IPs, serials or UUIDs.");
        return;
    }
    let json_mode = args.iter().any(|a| a == "--json");
    let plain = args.iter().any(|a| a == "--plain");
    let minimal = args.iter().any(|a| a == "--minimal");
    let logo = args.iter().any(|a| a == "--logo");
    let is_tty = unsafe { libc::isatty(1) == 1 };
    let color = is_tty && !plain && !args.iter().any(|a| a == "--no-color") && std::env::var_os("NO_COLOR").is_none() && !json_mode;
    let mut sections = gather();
    if minimal {
        let keep = ["os", "kernel", "hardware", "system"];
        sections.retain(|k, _| keep.contains(&k.as_str()));
    }
    if json_mode {
        let doc = serde_json::json!({"schema": "ft-fetch/1", "generated_by": format!("ft-fetch {VERSION}"), "sections": sections});
        println!("{}", serde_json::to_string_pretty(&doc).unwrap());
        return;
    }
    print_human(&sections, color, logo);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn os_release_parse() {
        let m = parse_os_release("NAME=\"FT Linux\"\nID=ftlinux\nVERSION_ID=\"0.1.0\"\n");
        assert_eq!(m["NAME"], "FT Linux");
        assert_eq!(m["ID"], "ftlinux");
    }
    #[test]
    fn meminfo_parse() {
        let c = "MemTotal:       16384000 kB\nMemAvailable:    8192000 kB\nSwapTotal:             0 kB\n";
        assert_eq!(parse_meminfo_kib(c, "MemTotal:"), Some(16384000));
        assert_eq!(mib(16384000), 16000);
    }
    #[test]
    fn cpuinfo_parse() {
        let c = "processor\t: 0\nmodel name\t: Intel(R) Core(TM) Ultra 5\nprocessor\t: 1\nmodel name\t: Intel(R) Core(TM) Ultra 5\n";
        let (m, n) = parse_cpuinfo(c);
        assert!(m.contains("Ultra 5"));
        assert_eq!(n, 2);
    }
    #[test]
    fn uptime_fmt() {
        assert_eq!(parse_uptime_secs("90061.5 123"), Some(90061.5));
        assert_eq!(fmt_human_secs(90061.0), "1d 1h 1m");
        assert_eq!(fmt_human_secs(125.0), "2m");
    }
    #[test]
    fn gather_has_no_forbidden_keys() {
        // Privacy contract: these section keys must never appear.
        let s = gather();
        let blob = serde_json::to_string(&s).unwrap();
        for bad in ["hostname", "\"user\"", "home", "\"ip\"", "serial"] {
            assert!(!blob.to_lowercase().contains(&bad.to_lowercase()), "forbidden field {bad} in output");
        }
    }
}
