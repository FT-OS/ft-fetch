//! FT Fetch — privacy-first system information for FT Linux.
//!
//! Human output is a Fastfetch-style, two-column view. JSON output remains
//! compatible with the documented ft-fetch/1 schema.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

const VERSION: &str = env!("CARGO_PKG_VERSION");
const LOGO_WIDTH: usize = 52;
const LOGO_GAP: usize = 3;
const LOGO: [&str; 19] = [
    "                                                    ",
    "                     +++++++++++++++#+              ",
    "                  ++++++++++++#######+              ",
    "                 ++++++++###########                ",
    "               ++++++##++                           ",
    "               +++###+                              ",
    "              ++####+                               ",
    "              +#############                        ",
    "             +#############                         ",
    "          +++++++#######+++++++##++#####+           ",
    "         ++++++###########################+         ",
    "         +++++#####++++++++++######+++++++          ",
    "             +#####         +######                 ",
    "            ++####+         +#####                  ",
    "            +++###         +#####+                  ",
    "           ++++###         +#####                   ",
    "           +++###+        +#####+                   ",
    "          -++###+         +#####                    ",
    "          ++#++           #####+                    ",
];

fn read(path: &str) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

fn unquote_os_value(value: &str) -> String {
    let value = value.trim();
    if value.len() >= 2 && value.starts_with('"') && value.ends_with('"') {
        let inner = &value[1..value.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                match chars.next() {
                    Some(next @ ('"' | '\\' | '$' | '`')) => out.push(next),
                    Some(next) => {
                        out.push('\\');
                        out.push(next);
                    }
                    None => out.push('\\'),
                }
            } else {
                out.push(ch);
            }
        }
        out
    } else if value.len() >= 2 && value.starts_with('\'') && value.ends_with('\'') {
        value[1..value.len() - 1].to_string()
    } else {
        value.to_string()
    }
}

pub fn parse_os_release(content: &str) -> BTreeMap<String, String> {
    let mut values = BTreeMap::new();
    for line in content.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            let key = key.trim();
            if !key.is_empty() {
                values.insert(key.to_string(), unquote_os_value(value));
            }
        }
    }
    values
}

pub fn parse_meminfo_kib(content: &str, key: &str) -> Option<u64> {
    let wanted = key.trim_end_matches(':');
    for line in content.lines() {
        let mut fields = line.split_whitespace();
        let Some(current) = fields.next() else { continue };
        if current.trim_end_matches(':') == wanted {
            return fields.next()?.parse::<u64>().ok();
        }
    }
    None
}

pub fn parse_cpuinfo(content: &str) -> (String, usize) {
    let mut model = String::new();
    let mut count = 0usize;
    for line in content.lines() {
        let Some((key, value)) = line.split_once(':') else { continue };
        let key = key.trim().to_ascii_lowercase();
        let value = value.trim();
        if key == "processor" {
            count += 1;
            if model.is_empty() && !value.is_empty() && value.parse::<usize>().is_err() {
                model = value.to_string();
            }
        } else if model.is_empty() && matches!(key.as_str(), "model name" | "hardware" | "cpu model") {
            model = value.to_string();
        }
    }
    if count == 0 {
        count = std::thread::available_parallelism().map(|count| count.get()).unwrap_or(0);
    }
    if model.is_empty() {
        model = "Unknown CPU".to_string();
    }
    (model, count)
}

pub fn parse_uptime_secs(content: &str) -> Option<f64> {
    content.split_whitespace().next()?.parse().ok()
}

pub fn fmt_human_secs(seconds: f64) -> String {
    let seconds = if seconds.is_finite() && seconds > 0.0 { seconds as u64 } else { 0 };
    let (days, hours, minutes) = (seconds / 86_400, (seconds % 86_400) / 3_600, (seconds % 3_600) / 60);
    if days > 0 {
        format!("{days}d {hours}h {minutes}m")
    } else if hours > 0 {
        format!("{hours}h {minutes}m")
    } else {
        format!("{minutes}m")
    }
}

pub fn mib(kib: u64) -> u64 {
    kib / 1024
}

fn gpu_info() -> Vec<String> {
    let mut output = Vec::new();
    if let Ok(entries) = std::fs::read_dir("/sys/class/drm") {
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let name = entry.file_name().to_string_lossy().to_string();
            if !name.starts_with("card") || name.contains('-') {
                continue;
            }
            let base = entry.path().join("device");
            let vendor = read(&base.join("vendor").to_string_lossy()).trim().to_string();
            let device = read(&base.join("device").to_string_lossy()).trim().to_string();
            if vendor.is_empty() {
                continue;
            }
            let vendor_name = match vendor.as_str() {
                "0x8086" => "Intel",
                "0x1002" => "AMD",
                "0x10de" => "NVIDIA",
                _ => "Other",
            };
            if device.is_empty() {
                output.push(vendor_name.to_string());
            } else {
                output.push(format!("{vendor_name} ({device})"));
            }
        }
    }
    output
}

fn disk_summary() -> Option<(u64, u64)> {
    let path = std::ffi::CString::new("/").ok()?;
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(path.as_ptr(), &mut stat) } != 0 {
        return None;
    }
    let block_size = stat.f_frsize as u128;
    let total = (stat.f_blocks as u128).saturating_mul(block_size) / (1024 * 1024);
    let available = (stat.f_bavail as u128).saturating_mul(block_size) / (1024 * 1024);
    Some((total.min(u64::MAX as u128) as u64, available.min(u64::MAX as u128) as u64))
}

fn kernel_files() -> Vec<String> {
    let mut files = Vec::new();
    if let Ok(entries) = std::fs::read_dir("/boot") {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with("vmlinuz") {
                files.push(name);
            }
        }
    }
    files.sort();
    files
}

fn socket_probe(path: &str, request: &str) -> Option<String> {
    let mut stream = UnixStream::connect(path).ok()?;
    stream.set_read_timeout(Some(Duration::from_millis(700))).ok()?;
    stream.set_write_timeout(Some(Duration::from_millis(700))).ok()?;
    stream.write_all(request.as_bytes()).ok()?;
    let mut buffer = [0u8; 4096];
    let read = stream.read(&mut buffer).ok()?;
    Some(String::from_utf8_lossy(&buffer[..read]).trim().to_string())
}

pub fn gather() -> BTreeMap<String, serde_json::Value> {
    use serde_json::{json, Value};
    let mut sections: BTreeMap<String, Value> = BTreeMap::new();
    let os_release = parse_os_release(&read("/etc/os-release"));
    sections.insert("os".into(), json!({
        "name": os_release.get("NAME").cloned().unwrap_or_else(|| "FT Linux".into()),
        "id": os_release.get("ID").cloned().unwrap_or_default(),
        "version": os_release.get("VERSION_ID").cloned().unwrap_or_default(),
        "pretty_name": os_release.get("PRETTY_NAME").cloned().unwrap_or_default(),
    }));
    sections.insert("kernel".into(), json!({
        "release": read("/proc/sys/kernel/osrelease").trim(),
        "arch": std::env::consts::ARCH,
    }));

    let uptime = parse_uptime_secs(&read("/proc/uptime")).unwrap_or(0.0);
    sections.insert("system".into(), json!({
        "uptime": fmt_human_secs(uptime),
        "boot_mode": if std::path::Path::new("/sys/firmware/efi").exists() { "UEFI" } else { "BIOS/legacy or unknown" },
        "init": read("/proc/1/comm").trim(),
    }));

    let (cpu_model, cpu_count) = parse_cpuinfo(&read("/proc/cpuinfo"));
    let memory = read("/proc/meminfo");
    sections.insert("hardware".into(), json!({
        "cpu_model": cpu_model,
        "cpu_count": cpu_count,
        "gpu": gpu_info(),
        "memory_total_mib": parse_meminfo_kib(&memory, "MemTotal:").map(mib),
        "memory_available_mib": parse_meminfo_kib(&memory, "MemAvailable:").map(mib),
        "swap_total_mib": parse_meminfo_kib(&memory, "SwapTotal:").map(mib),
    }));

    if let Some((total, available)) = disk_summary() {
        sections.insert("storage".into(), json!({ "root_total_mib": total, "root_available_mib": available }));
    }

    sections.insert("session".into(), json!({
        "desktop": std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default(),
        "session": std::env::var("DESKTOP_SESSION").unwrap_or_default(),
        "display_protocol": if std::env::var_os("WAYLAND_DISPLAY").is_some() { "Wayland" } else if std::env::var_os("DISPLAY").is_some() { "X11" } else { "" },
        "shell": std::env::var("SHELL").ok().and_then(|value| value.rsplit('/').next().map(str::to_string)).unwrap_or_default(),
        "terminal": std::env::var("TERM").unwrap_or_default(),
    }));
    sections.insert("kernels".into(), json!({ "boot_images": kernel_files() }));

    let mut ft = serde_json::Map::new();
    ft.insert("pkg_daemon_socket".into(), json!(std::path::Path::new("/run/ftpkgd.sock").exists()));
    if let Some(response) = socket_probe("/run/ftpkgd.sock", "{\"op\":\"ping\"}\n") {
        ft.insert("pkg_daemon".into(), json!(response.contains("\"ok\":true") || response.contains("\"ok\": true")));
    }
    if let Ok(database) = std::fs::read_to_string("/var/lib/ftpkg/db.json") {
        if let Ok(value) = serde_json::from_str::<Value>(&database) {
            let count = value["packages"].as_object().map(|packages| packages.len()).unwrap_or(0);
            ft.insert("native_package_count".into(), json!(count));
        }
    }
    ft.insert("luma_socket".into(), json!(std::path::Path::new("/run/ft-luma.sock").exists()));
    sections.insert("ft".into(), Value::Object(ft));
    sections
}

fn terminal_width() -> Option<usize> {
    let mut size: libc::winsize = unsafe { std::mem::zeroed() };
    let result = unsafe { libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, &mut size) };
    if result == 0 && size.ws_col > 0 {
        Some(size.ws_col as usize)
    } else {
        std::env::var("COLUMNS").ok().and_then(|value| value.parse().ok())
    }
}

fn colorize_logo(line: &str, color: bool) -> String {
    if !color {
        return line.to_string();
    }
    let mut output = String::with_capacity(line.len() * 8);
    for character in line.chars() {
        match character {
            '+' | '-' => output.push_str(&format!("\x1b[36m{character}\x1b[0m")),
            '#' => output.push_str(&format!("\x1b[31m{character}\x1b[0m")),
            _ => output.push(character),
        }
    }
    output
}

fn make_human_rows(sections: &BTreeMap<String, serde_json::Value>) -> Vec<String> {
    use serde_json::Value;
    let get = |section: &str, key: &str| sections.get(section).and_then(|value| value.get(key)).cloned().unwrap_or(Value::Null);
    let string = |section: &str, key: &str| get(section, key).as_str().unwrap_or("").to_string();
    let mut rows = Vec::new();
    let title = string("os", "pretty_name");
    rows.push(if title.is_empty() { "FT Linux".to_string() } else { title });
    rows.push(format!("OS            {}", string("os", "name")));
    rows.push(format!("Kernel        {} ({})", string("kernel", "release"), string("kernel", "arch")));
    rows.push(format!("Uptime        {}", string("system", "uptime")));
    rows.push(format!("Boot / Init   {} / {}", string("system", "boot_mode"), string("system", "init")));

    let cpu = string("hardware", "cpu_model");
    let threads = get("hardware", "cpu_count").as_u64().unwrap_or(0);
    rows.push(format!("CPU           {cpu} ({threads} threads)"));
    if let Some(gpus) = get("hardware", "gpu").as_array() {
        let values = gpus.iter().filter_map(Value::as_str).collect::<Vec<_>>();
        if !values.is_empty() { rows.push(format!("GPU           {}", values.join(" / "))); }
    }

    let total_memory = get("hardware", "memory_total_mib").as_u64().unwrap_or(0);
    let available_memory = get("hardware", "memory_available_mib").as_u64().unwrap_or(0);
    let swap = get("hardware", "swap_total_mib").as_u64().unwrap_or(0);
    if total_memory > 0 {
        let swap_text = if swap > 0 { format!("; swap {swap} MiB") } else { String::new() };
        rows.push(format!("Memory        {} / {} MiB{swap_text}", total_memory.saturating_sub(available_memory), total_memory));
    }

    let disk_total = get("storage", "root_total_mib").as_u64().unwrap_or(0);
    let disk_available = get("storage", "root_available_mib").as_u64().unwrap_or(0);
    if disk_total > 0 { rows.push(format!("Disk (/)      {disk_available} / {disk_total} MiB free")); }

    let desktop = string("session", "desktop");
    let protocol = string("session", "display_protocol");
    let desktop_text = match (desktop.is_empty(), protocol.is_empty()) {
        (true, true) => String::new(),
        (true, false) => protocol,
        (false, true) => desktop,
        (false, false) => format!("{desktop} ({protocol})"),
    };
    if !desktop_text.is_empty() { rows.push(format!("Desktop       {desktop_text}")); }
    let shell = string("session", "shell");
    if !shell.is_empty() { rows.push(format!("Shell         {shell}")); }

    let package_count = get("ft", "native_package_count").as_u64().map(|count| format!("{count} pkgs"));
    let daemon = if get("ft", "pkg_daemon").as_bool().unwrap_or(false) {
        Some("daemon online")
    } else if get("ft", "pkg_daemon_socket").as_bool().unwrap_or(false) {
        Some("daemon socket found")
    } else {
        None
    };
    let ft_status = [package_count.as_deref(), daemon].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    if !ft_status.is_empty() { rows.push(format!("FT            {ft_status}")); }
    if sections.contains_key("ft") {
        rows.push(format!("LUMA          {}", if get("ft", "luma_socket").as_bool().unwrap_or(false) { "socket present" } else { "not installed" }));
    }
    rows
}

fn print_human(sections: &BTreeMap<String, serde_json::Value>, color: bool, logo: bool) {
    let rows = make_human_rows(sections);
    let cyan = |value: &str| if color { format!("\x1b[36m{value}\x1b[0m") } else { value.to_string() };
    let heading = |value: &str| if color { format!("\x1b[1;36m{value}\x1b[0m") } else { value.to_string() };

    if !logo {
        if let Some((first, rest)) = rows.split_first() {
            println!("{}", heading(first));
            for row in rest { println!("{}", colorize_info_row(row, color, &cyan)); }
        }
        return;
    }

    let width = terminal_width().unwrap_or(80);
    let minimum_width = LOGO_WIDTH + LOGO_GAP + 24;
    if width < minimum_width {
        for line in LOGO { println!("{}", colorize_logo(line, color).trim_end()); }
        println!();
        if let Some((first, rest)) = rows.split_first() {
            println!("{}", heading(first));
            for row in rest { println!("{}", colorize_info_row(row, color, &cyan)); }
        }
        return;
    }

    let height = LOGO.len().max(rows.len());
    let logo_start = (height - LOGO.len()) / 2;
    let info_start = (height - rows.len()) / 2;
    for line_number in 0..height {
        let left = if (logo_start..logo_start + LOGO.len()).contains(&line_number) {
            colorize_logo(LOGO[line_number - logo_start], color)
        } else {
            String::new()
        };
        let info = if (info_start..info_start + rows.len()).contains(&line_number) {
            let index = line_number - info_start;
            if index == 0 { heading(&rows[index]) } else { colorize_info_row(&rows[index], color, &cyan) }
        } else {
            String::new()
        };
        if left.is_empty() {
            println!("{}{}", " ".repeat(LOGO_WIDTH + LOGO_GAP), info);
        } else {
            println!("{}{}{}", left, " ".repeat(LOGO_GAP), info);
        }
    }
}

fn colorize_info_row<F>(row: &str, color: bool, cyan: &F) -> String
where
    F: Fn(&str) -> String,
{
    if !color { return row.to_string(); }
    if let Some((label, value)) = row.split_once("  ") {
        format!("{}  {}", cyan(label), value.trim_start())
    } else {
        row.to_string()
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|arg| arg == "--version" || arg == "-v") {
        println!("ft-fetch {VERSION}");
        return;
    }
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        println!("FT Fetch — privacy-first FT Linux system information");
        println!("Usage: ft-fetch [--json] [--plain] [--minimal] [--logo] [--no-logo] [--no-color] [--version] [--help]");
        println!("  --json      machine-readable ft-fetch/1 schema (stdout, no color)");
        println!("  --plain     disable ANSI color output");
        println!("  --minimal   show only OS/kernel/CPU/memory/system sections");
        println!("  --logo      show the FT ASCII logo (default)\n  --no-logo   hide the FT ASCII logo");
        println!("  --no-color  disable ANSI color output");
        println!("Privacy: no usernames, hostnames, home paths, IPs, serials or UUIDs are emitted.");
        return;
    }

    let json_mode = args.iter().any(|arg| arg == "--json");
    let plain = args.iter().any(|arg| arg == "--plain");
    let minimal = args.iter().any(|arg| arg == "--minimal");
    let show_logo = !args.iter().any(|arg| arg == "--no-logo");
    let is_tty = unsafe { libc::isatty(libc::STDOUT_FILENO) == 1 };
    let color = is_tty
        && !plain
        && !args.iter().any(|arg| arg == "--no-color")
        && std::env::var_os("NO_COLOR").is_none()
        && !json_mode;

    let mut sections = gather();
    if minimal {
        let keep = ["os", "kernel", "hardware", "system"];
        sections.retain(|key, _| keep.contains(&key.as_str()));
    }
    if json_mode {
        let document = serde_json::json!({
            "schema": "ft-fetch/1",
            "generated_by": format!("ft-fetch {VERSION}"),
            "sections": sections,
        });
        println!("{}", serde_json::to_string_pretty(&document).unwrap());
        return;
    }
    print_human(&sections, color, show_logo);
}
