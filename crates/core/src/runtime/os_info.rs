//! What the Node.js `os` module tells about the host, for the diagnostics report and the
//! telemetry metrics. The names and values are the ones of Node.js (`x64`, `Windows_NT`, ...).
//! A value that the platform does not give is `None`, never a made-up one.

/// Node.js `os.arch()` (`process.arch`).
pub fn arch() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        "x86" => "ia32",
        "powerpc64" => "ppc64",
        other => other,
    }
}

/// Node.js `os.platform()`.
pub fn platform() -> &'static str {
    match std::env::consts::OS {
        "macos" => "darwin",
        "windows" => "win32",
        other => other,
    }
}

#[cfg(unix)]
fn uname() -> Option<(String, String, String)> {
    // SAFETY: `uname` fills the zeroed struct, its fields are NUL-terminated.
    unsafe {
        let mut u: libc::utsname = std::mem::zeroed();
        if libc::uname(&mut u) != 0 {
            return None;
        }
        let field = |f: &[libc::c_char]| std::ffi::CStr::from_ptr(f.as_ptr()).to_string_lossy().into_owned();
        Some((field(&u.sysname), field(&u.release), field(&u.version)))
    }
}

#[cfg(not(unix))]
fn uname() -> Option<(String, String, String)> {
    None
}

/// Node.js `os.type()`.
pub fn os_type() -> Option<String> {
    if cfg!(windows) { Some("Windows_NT".to_owned()) } else { uname().map(|u| u.0) }
}

/// Node.js `os.release()`.
pub fn release() -> Option<String> {
    uname().map(|u| u.1)
}

/// Node.js `os.version()`.
pub fn version() -> Option<String> {
    uname().map(|u| u.2)
}

fn proc_file(name: &str) -> Option<String> {
    std::fs::read_to_string(format!("/proc/{name}")).ok()
}

fn meminfo(key: &str) -> Option<u64> {
    let text = proc_file("meminfo")?;
    let line = text.lines().find(|l| l.starts_with(key) && l[key.len()..].starts_with(':'))?;
    let kb: u64 = line[key.len() + 1..].trim().trim_end_matches("kB").trim().parse().ok()?;
    Some(kb * 1024)
}

/// Node.js `os.totalmem()`, in bytes (Linux).
pub fn totalmem() -> Option<u64> {
    meminfo("MemTotal")
}

/// Node.js `os.freemem()`, in bytes: `MemAvailable` on Linux, as libuv.
pub fn freemem() -> Option<u64> {
    meminfo("MemAvailable")
}

/// Node.js `os.loadavg()` (Linux).
pub fn loadavg() -> Option<[f64; 3]> {
    let text = proc_file("loadavg")?;
    let mut parts = text.split_whitespace().map(|p| p.parse::<f64>().ok());
    Some([parts.next()??, parts.next()??, parts.next()??])
}

/// Node.js `os.uptime()`, in seconds (Linux).
pub fn uptime() -> Option<f64> {
    proc_file("uptime")?.split_whitespace().next()?.parse().ok()
}

/// The resident set size of the process, in bytes (Linux).
pub fn rss() -> Option<u64> {
    let text = proc_file("self/status")?;
    let line = text.lines().find(|l| l.starts_with("VmRSS:"))?;
    let kb: u64 = line["VmRSS:".len()..].trim().trim_end_matches("kB").trim().parse().ok()?;
    Some(kb * 1024)
}

/// Upstream `isInContainer` of the diagnostics: `/.dockerenv`, or a container in the cgroup.
pub fn containerised() -> bool {
    std::path::Path::new("/.dockerenv").exists()
        || proc_file("self/cgroup").is_some_and(|s| s.contains("docker") || s.contains("kubepod") || s.contains("lxc"))
}

/// Upstream `isInWsl` of the diagnostics.
pub fn wsl() -> bool {
    cfg!(target_os = "linux")
        && (release().is_some_and(|r| r.to_lowercase().contains("microsoft"))
            || proc_file("version").is_some_and(|v| v.to_lowercase().contains("microsoft")))
        && !containerised()
}

/// The heap of the process, in bytes: `(total, used)` from the allocator of glibc (`mallinfo2`),
/// in the place of the V8 heap of Node.js. Memory that `mmap` gives to large blocks counts in both.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
pub fn heap() -> Option<(u64, u64)> {
    // SAFETY: `mallinfo2` only reads the statistics of the allocator.
    let info = unsafe { libc::mallinfo2() };
    Some(((info.arena + info.hblkhd) as u64, (info.uordblks + info.hblkhd) as u64))
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
pub fn heap() -> Option<(u64, u64)> {
    None
}
