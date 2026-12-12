use std::time::{SystemTime, UNIX_EPOCH};

pub mod async_util;
pub mod exec;

#[allow(clippy::all)]
pub mod graph;

pub mod time;
pub mod topo;

pub fn generate_uid() -> u64 {
    let mut rng = rand::rng();
    let random_part: u64 = rand::RngCore::next_u64(&mut rng);
    let timestamp_part = SystemTime::now().duration_since(UNIX_EPOCH).expect("Time error!!!").as_nanos() as u64;

    timestamp_part ^ random_part
}

pub fn generate_str_uid() -> String {
    format!("{:016x}", generate_uid())
}

/// Write a file through a temporary file and a rename, so a crash never leaves a part-written file.
pub fn write_file_atomic(path: &std::path::Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = std::path::PathBuf::from(tmp);
    let mut file = std::fs::File::create(&tmp)?;
    file.write_all(data)?;
    file.sync_all()?;
    std::fs::rename(&tmp, path)
}
