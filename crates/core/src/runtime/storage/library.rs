//! Upstream `storage/localfilesystem/library.js`: the `local` library in `<userDir>/lib/<type>/`.
//! An entry is a file that starts with `// key: value` meta lines.

use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use super::util::{node_join, write_file};
use super::{SResult, StorageError};

fn is_meta_key(key: &str) -> bool {
    !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn meta_line(line: &str) -> Option<(&str, &str)> {
    line.strip_prefix("// ").and_then(|l| l.split_once(": ")).filter(|(k, _)| is_meta_key(k))
}

/// The `// key: value` lines that start an entry (upstream `getFileMeta`).
pub fn file_meta(text: &str) -> Map<String, Value> {
    let mut meta = Map::new();
    for line in text.split('\n') {
        let Some((key, value)) = meta_line(line) else { break };
        meta.insert(key.to_owned(), Value::String(from_single_line(value)));
    }
    meta
}

/// The entry without its meta lines (upstream `getFileBody`).
pub fn file_body(text: &str) -> String {
    let mut body = Vec::new();
    let mut scanning = true;
    for line in text.split('\n') {
        if meta_line(line).is_none() || !scanning {
            body.push(line);
            scanning = false;
        }
    }
    body.join("\n")
}

pub fn to_single_line(text: &str) -> String {
    text.replace('\\', "\\\\").replace('\n', "\\n")
}

fn from_single_line(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, chars.peek()) {
            ('\\', Some('\\')) => {
                out.push('\\');
                chars.next();
            }
            ('\\', Some('n')) => {
                out.push('\n');
                chars.next();
            }
            _ => out.push(c),
        }
    }
    out
}

/// The `local` library of a user directory.
pub struct Library {
    lib_dir: PathBuf,
    read_only: bool,
    flow_file_pretty: bool,
}

impl Library {
    /// Upstream `library.init`: make `<userDir>/lib/flows` unless the storage is read-only.
    pub fn init(user_dir: &Path, read_only: bool, flow_file_pretty: bool) -> SResult<Self> {
        let lib_dir = user_dir.join("lib");
        if !read_only {
            std::fs::create_dir_all(lib_dir.join("flows"))?;
        }
        Ok(Library { lib_dir, read_only, flow_file_pretty })
    }

    /// The file of an entry, refused when it leaves the directory of its type.
    fn entry_path(&self, kind: &str, path: &str) -> SResult<(PathBuf, PathBuf)> {
        let root = node_join(&self.lib_dir, kind);
        let full = node_join(&root, path);
        if !super::util::is_inside(&self.lib_dir, &root) || !super::util::is_inside(&root, &full) {
            return Err(StorageError::coded("forbidden", "forbidden"));
        }
        Ok((root, full))
    }

    /// Upstream `getLibraryEntry(type, path)`: the body of an entry, or the listing of a directory
    /// (the sub-directories, then the meta of each file with its name as `fn`).
    pub fn get_entry(&self, kind: &str, path: &str) -> SResult<Value> {
        let (_, full) = self.entry_path(kind, path)?;
        match std::fs::symlink_metadata(&full) {
            Ok(meta) if meta.is_file() => Ok(Value::String(file_body(&std::fs::read_to_string(&full)?))),
            Ok(_) => {
                let mut names: Vec<String> = std::fs::read_dir(&full)?
                    .filter_map(|e| e.ok())
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect();
                names.sort();
                let (mut dirs, mut files) = (Vec::new(), Vec::new());
                for name in names.into_iter().filter(|n| !n.starts_with('.')) {
                    // A symbolic link is resolved, as upstream `fs.realpathSync`.
                    let child = full.join(&name);
                    if child.is_dir() {
                        dirs.push(Value::String(name));
                    } else {
                        let mut meta = file_meta(&std::fs::read_to_string(&child).unwrap_or_default());
                        meta.insert("fn".into(), Value::String(name));
                        files.push(Value::Object(meta));
                    }
                }
                dirs.extend(files);
                Ok(Value::Array(dirs))
            }
            Err(_) if path.is_empty() || path.ends_with('/') => Ok(Value::Array(vec![])),
            // Upstream reports the `lstat` error of the first path.
            Err(_) if kind == "flows" && !path.ends_with(".json") => {
                self.get_entry(kind, &format!("{path}.json")).map_err(|_| {
                    StorageError::coded("ENOENT", format!("ENOENT: no such file or directory, lstat '{kind}/{path}'"))
                })
            }
            Err(_) => Err(StorageError::new(format!("Library Entry not found {path}"))),
        }
    }

    /// Upstream `saveLibraryEntry(type, path, meta, body)`: the meta as `// key: value` lines, then
    /// the body. A flow gets the `.json` extension, and is formatted when `flowFilePretty` is set.
    pub fn save_entry(&self, kind: &str, path: &str, meta: &Map<String, Value>, body: &str) -> SResult<()> {
        if self.read_only {
            return Ok(());
        }
        let mut path = path.to_owned();
        if kind == "flows" && !path.ends_with(".json") {
            path.push_str(".json");
        }
        let (_, file) = self.entry_path(kind, &path)?;
        let mut headers = String::new();
        for (key, value) in meta {
            let value = match value {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            headers.push_str(&format!("// {key}: {}\n", to_single_line(&value)));
        }
        let mut body = body.to_owned();
        if kind == "flows" && self.flow_file_pretty {
            body = super::util::to_json_pretty(&super::util::parse_json(&body)?);
        }
        write_file(&file, &(headers + &body), None)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meta_lines_round_trip() {
        let text = format!("// name: {}\n// a: 1\nbody line\n// not: meta", to_single_line("x\\y\nz"));
        let meta = file_meta(&text);
        assert_eq!(meta["name"], "x\\y\nz");
        assert_eq!(meta["a"], "1");
        assert_eq!(file_body(&text), "body line\n// not: meta");
    }
}
