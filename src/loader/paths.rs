use crate::diagnostic::io_message;
use caseless::Caseless;
use same_file::Handle;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use unicode_normalization::UnicodeNormalization;

/// Compare only file names under this rule. Identifiers and color names stay exact.
pub fn folded(s: &str) -> String {
    s.nfc().default_case_fold().nfc().collect()
}

// A component trie checks spelling and file/directory roles without disk reads.
struct InputNode {
    id: usize,
    name: String,
    file: bool,
}

#[derive(Default)]
pub(crate) struct PathSet {
    names: HashMap<(usize, String), InputNode>,
    pub(crate) paths: HashSet<PathBuf>,
}

impl PathSet {
    pub(crate) fn record(&mut self, path: &Path) -> std::result::Result<(), String> {
        let mut parent = 0;
        let mut parts = path.iter().peekable();
        while let Some(component) = parts.next() {
            let file = parts.peek().is_none();
            let name = component.to_str().ok_or("path is not valid UTF-8")?;
            let key = (parent, folded(name));
            let next = self.names.len() + 1;
            let node = self.names.entry(key).or_insert_with(|| InputNode {
                id: next,
                name: name.to_owned(),
                file,
            });
            if node.name != name {
                return Err(format!(
                    "path components {} and {name} differ only in case",
                    node.name
                ));
            }
            if node.file != file {
                return Err(format!(
                    "path conflict: {name} is used as both a file and a directory"
                ));
            }
            parent = node.id;
        }
        self.paths.insert(path.to_owned());
        Ok(())
    }
}

fn portable(name: &str) -> bool {
    if name.is_empty()
        || name.ends_with([' ', '.'])
        || name
            .chars()
            .any(|c| c.is_control() || "<>:\"/\\|?*".contains(c))
    {
        return false;
    }
    let stem = name
        .split('.')
        .next()
        .unwrap()
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) {
        return false;
    }
    !stem
        .strip_prefix("LPT")
        .or_else(|| stem.strip_prefix("COM"))
        .is_some_and(|suffix| suffix.chars().count() == 1 && "0123456789¹²³".contains(suffix))
}

/// Resolve a PF string relative to the declaring module, without touching the disk.
pub fn asset_path(module: &Path, path: &str) -> Result<PathBuf, String> {
    let result = relative_path(module, path)?;
    if matches!(path.rsplit('/').next(), Some("." | "..")) {
        return Err(format!("expected a file path: {path}"));
    }
    Ok(result)
}

fn relative_path(module: &Path, path: &str) -> Result<PathBuf, String> {
    let mut result = module.parent().ok_or("missing module path")?.to_owned();
    if result
        .components()
        .any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err("module paths must be relative to the project root".into());
    }
    for part in path.split('/') {
        match part {
            "." => (),
            ".." if !result.pop() => return Err(format!("path escapes the project root: {path}")),
            ".." => (),
            name if portable(name) => result.push(name.nfc().collect::<String>()),
            _ => return Err(format!("invalid PF path: {path:?}")),
        }
    }
    Ok(result)
}

fn absolute(path: &Path) -> Result<PathBuf, String> {
    let mut out = PathBuf::new();
    for part in std::path::absolute(path).map_err(io_message)?.components() {
        match part {
            Component::CurDir => (),
            Component::ParentDir => {
                out.pop();
            }
            _ => out.push(part),
        }
    }
    Ok(out)
}

fn logical(root: &Path, path: &Path) -> Result<PathBuf, String> {
    let mut out = PathBuf::new();
    for component in path
        .strip_prefix(root)
        .map_err(|_| "file is outside the project root")?
        .iter()
    {
        let s = component
            .to_str()
            .filter(|s| portable(s))
            .ok_or("invalid filename in PF path")?;
        out.push(s.nfc().collect::<String>());
    }
    Ok(out)
}

/// Normalize a CLI entry lexically so editors can query an unsaved file.
pub(crate) fn entry_paths(entry: &Path, root: Option<&Path>) -> Result<(PathBuf, PathBuf), String> {
    let entry = absolute(entry)?;
    let root = match root {
        Some(dir) => absolute(dir)?,
        None => entry.parent().ok_or("missing entry file")?.to_owned(),
    };
    let path = logical(&root, &entry)?;
    Ok((root, path))
}

pub(super) struct Inputs<'a> {
    pub root: PathBuf,
    disk_root: PathBuf,
    // A collision only matters when a reachable path uses the ambiguous name.
    buffers: HashMap<String, Option<(PathBuf, &'a str)>>,
    remaining: usize,
}

impl<'a> Inputs<'a> {
    pub fn new(
        entry: &Path,
        root: Option<&Path>,
        overlays: &'a HashMap<PathBuf, String>,
    ) -> Result<(Self, PathBuf), String> {
        let (root, path) = entry_paths(entry, root)?;
        let disk_root = disk_root(&root)?;
        let mut buffers = HashMap::new();
        for (key, content) in overlays {
            if let Ok(relative) = logical(&root, key) {
                buffers
                    .entry(folded(&relative.to_string_lossy()))
                    .and_modify(|item| *item = None)
                    .or_insert(Some((relative, content.as_str())));
            }
        }
        Ok((
            Self {
                root,
                disk_root,
                buffers,
                remaining: 16 * 1024 * 1024,
            },
            path,
        ))
    }

    /// A missing file permits directory imports. Case conflicts, redirects
    /// and permission errors still belong to the original file.
    pub(super) fn module_missing(&self, path: &Path) -> bool {
        !self.buffers.contains_key(&folded(&path.to_string_lossy()))
            && resolve(&self.disk_root, path, Leaf::File)
                .is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
    }

    pub fn source(&mut self, path: &Path) -> Result<String, String> {
        if path.extension().and_then(|s| s.to_str()) != Some("pf") {
            return Err(format!(
                "module must have the .pf extension: {}",
                path.display()
            ));
        }
        let buffer = match self.buffers.get(&folded(&path.to_string_lossy())) {
            None => None,
            Some(Some((name, text))) if name == path => Some(*text),
            Some(_) => {
                return Err(format!(
                    "editor filename conflict after normalization or case folding: {}",
                    path.display()
                ));
            }
        };
        let source = self
            .read_source(path, buffer)
            .map_err(|e| format!("cannot read {}: {}", path.display(), io_message(e)))?;
        self.remaining = self
            .remaining
            .checked_sub(source.len())
            .ok_or("total PF source size limit exceeded")?;
        Ok(source)
    }

    fn read_source(&self, path: &Path, buffer: Option<&str>) -> io::Result<String> {
        let leaf = if buffer.is_some() {
            Leaf::Editor
        } else {
            Leaf::File
        };
        let disk = resolve(&self.disk_root, path, leaf)?;
        if let Some(text) = buffer {
            if text.len() > self.remaining {
                return Err(io::Error::other("total PF source size limit exceeded"));
            }
            return Ok(text.to_owned());
        }
        let bytes = read_limited(&disk, self.remaining)?;
        String::from_utf8(bytes).map_err(|_| io::Error::other("PF source must be UTF-8"))
    }
}

fn disk_root(root: &Path) -> Result<PathBuf, String> {
    let disk = fs::canonicalize(root)
        .map_err(|e| format!("cannot resolve the project root: {}", io_message(e)))?;
    if !disk.is_dir() {
        return Err("project root must be a directory".into());
    }
    Ok(disk)
}

fn normal(path: &Path) -> Result<PathBuf, String> {
    if path.as_os_str().is_empty()
        || path
            .components()
            .any(|p| !matches!(p, Component::Normal(_)))
    {
        return Err("expected a relative path within the project root".into());
    }
    logical(Path::new(""), path)
}

/// Resolve an existing input to its exact spelling, even on decomposing filesystems.
/// Use this for publication identity. Asset bytes go through the verified reader below.
pub fn resolve_path(root: &Path, logical: &Path) -> Result<PathBuf, String> {
    let name = normal(logical)?;
    resolve(&disk_root(root)?, &name, Leaf::File)
        .map_err(|e| format!("cannot resolve {}: {}", name.display(), io_message(e)))
}

enum Leaf {
    File,
    Editor,
    Directory,
}

fn resolve(root: &Path, path: &Path, kind: Leaf) -> io::Result<PathBuf> {
    // Check the actual spelling even on case-insensitive filesystems.
    let mut disk = root.to_owned();
    let mut parts = path.iter().peekable();
    while let Some(part) = parts.next() {
        let leaf = parts.peek().is_none();
        let name = part.to_str().expect("validated UTF-8 path");
        let key = folded(name);
        let mut found = None;
        for entry in fs::read_dir(&disk)? {
            let candidate = entry?.file_name();
            if let Some(s) = candidate.to_str()
                && folded(s) == key
            {
                if found.is_some() {
                    return Err(io::Error::other(
                        "directory entry conflict after normalization or case folding",
                    ));
                }
                found = Some(candidate);
            }
        }
        let Some(actual) = found else {
            if leaf && matches!(kind, Leaf::Editor) {
                disk.push(name);
                break;
            }
            return Err(io::Error::new(io::ErrorKind::NotFound, "file not found"));
        };
        if !actual.to_str().unwrap().nfc().eq(name.chars()) {
            return Err(io::Error::other("path case mismatch"));
        }
        disk.push(actual);
        let meta = fs::symlink_metadata(&disk)?;
        if redirected(&meta) {
            return Err(io::Error::other(
                "symbolic links and junctions are not allowed inside the project root",
            ));
        }
        let file = leaf && !matches!(kind, Leaf::Directory);
        if (file && !meta.is_file()) || (!file && !meta.is_dir()) {
            return Err(io::Error::other("expected a regular file or directory"));
        }
    }
    Ok(disk)
}

/// List only the requested directory, using exactly the same root, spelling
/// and redirection rules as a subsequent import. Never follow a directory link.
pub(crate) fn module_paths(
    root: &Path,
    module: &Path,
    directory: &str,
    overlays: &HashMap<PathBuf, String>,
) -> Vec<(String, bool)> {
    let Ok(parent) = relative_path(module, directory.strip_suffix('/').unwrap_or(".")) else {
        return Vec::new();
    };
    let Ok(disk) = disk_root(root)
        .and_then(|root| resolve(&root, &parent, Leaf::Directory).map_err(io_message))
    else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(disk) else {
        return Vec::new();
    };
    let mut names = BTreeMap::new();
    for entry in entries.flatten() {
        let file = entry.file_name();
        let Some(name) = file.to_str().filter(|s| portable(s)) else {
            continue;
        };
        let available = fs::symlink_metadata(entry.path()).ok().and_then(|m| {
            (!redirected(&m) && (m.is_dir() || m.is_file() && name.ends_with(".pf")))
                .then(|| (name.to_owned(), m.is_dir()))
        });
        names
            .entry(folded(name))
            .and_modify(|item| *item = None)
            .or_insert(available);
    }
    for file in overlays.keys() {
        if let Ok(logical) = logical(root, file)
            && logical.parent() == Some(parent.as_path())
            && logical.extension().is_some_and(|e| e == "pf")
        {
            let name = logical.file_name().unwrap().to_string_lossy();
            names
                .entry(folded(&name))
                .or_insert_with(|| Some((name.into_owned(), false)));
        }
    }
    names
        .into_values()
        .flatten()
        .filter(|(name, dir)| *dir || parent.join(name.nfc().collect::<String>()) != module)
        .collect()
}

/// Snapshot a workspace only for explicit project-wide editor queries. Use
/// the editor's path spelling for results, even if the root itself is a link.
/// Never return a truncated snapshot for a rename.
pub(crate) fn editor_sources(
    root: &Path,
    overlays: &HashMap<PathBuf, String>,
) -> Option<BTreeMap<PathBuf, String>> {
    let disk = disk_root(root).ok()?;
    let mut pending = vec![disk.clone()];
    let mut paths = BTreeMap::new();
    let mut open_files = HashSet::new();
    let mut budget = 50_000usize;
    let mut bytes = 16 * 1024 * 1024usize;
    let source = |p: &Path| matches!(p.extension().and_then(|s| s.to_str()), Some("pf" | "pm"));
    for (path, text) in overlays {
        if path.starts_with(root) && source(path) {
            let logical = logical(root, path).ok()?;
            // Match the disk spelling during traversal, but keep the editor's
            // spelling in results so edits reach the original buffer.
            if !open_files.insert(resolve(&disk, &logical, Leaf::Editor).ok()?) {
                return None;
            }
            bytes = bytes.checked_sub(text.len())?;
            paths.insert(path.clone(), text.clone());
        }
    }
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(dir).ok()? {
            budget = budget.checked_sub(1)?;
            let entry = entry.ok()?;
            let path = entry.path();
            let meta = fs::symlink_metadata(&path).ok()?;
            if redirected(&meta) {
                continue;
            }
            if meta.is_dir() {
                let name = entry.file_name();
                if !matches!(
                    name.to_str(),
                    Some(".git" | ".hg" | ".svn" | ".prtm" | "build" | "target" | "node_modules")
                ) {
                    pending.push(path);
                }
            } else if meta.is_file() && source(&path) && !open_files.contains(&path) {
                let host = root.join(path.strip_prefix(&disk).ok()?);
                let contents = read_limited(&path, bytes).ok()?;
                bytes -= contents.len();
                paths.insert(host, String::from_utf8(contents).ok()?);
            }
            if paths.len() > 1024 {
                return None;
            }
        }
    }
    Some(paths)
}

fn read_limited(disk: &Path, remaining: usize) -> io::Result<Vec<u8>> {
    let file = fs::File::open(disk)?;
    // Verify the opened object before reading. A pathname check alone is insufficient.
    let metadata = file.metadata()?;
    if !metadata.is_file()
        || Handle::from_file(file.try_clone()?)? != Handle::from_path(disk)?
        || fs::canonicalize(disk)? != disk
    {
        return Err(io::Error::other("file was redirected while opening"));
    }
    if metadata.len() > remaining as u64 {
        return Err(io::Error::other("input byte limit exceeded"));
    }
    // The file may grow after the metadata check.
    let mut bytes = Vec::new();
    file.take((remaining as u64).saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() > remaining {
        return Err(io::Error::other("input byte limit exceeded"));
    }
    Ok(bytes)
}

struct Snapshot {
    path: PathBuf,
    bytes: Arc<[u8]>,
}

/// A job-local cache. The request owner selects which declared inputs are visible.
/// Repeated reads of the same logical name use one snapshot and one budget charge.
pub struct Assets {
    disk_root: PathBuf,
    remaining: usize,
    snapshots: BTreeMap<PathBuf, Snapshot>,
}

impl Assets {
    pub fn new(root: &Path) -> Result<Self, String> {
        Self::with_limit(root, 512 * 1024 * 1024)
    }

    pub fn with_limit(root: &Path, bytes: usize) -> Result<Self, String> {
        Ok(Self {
            disk_root: disk_root(root)?,
            remaining: bytes,
            snapshots: BTreeMap::new(),
        })
    }

    pub fn read(&mut self, logical: &Path) -> Result<Arc<[u8]>, String> {
        let name = normal(logical)?;
        if let Some(item) = self.snapshots.get(&name) {
            return Ok(Arc::clone(&item.bytes));
        }
        let at = |e| format!("cannot read {}: {}", name.display(), io_message(e));
        let path = resolve(&self.disk_root, &name, Leaf::File).map_err(at)?;
        let bytes: Arc<[u8]> = read_limited(&path, self.remaining).map_err(at)?.into();
        self.remaining -= bytes.len();
        self.snapshots.insert(
            name,
            Snapshot {
                path,
                bytes: Arc::clone(&bytes),
            },
        );
        Ok(bytes)
    }

    /// Actual files consumed in the current job, ordered by logical name.
    pub fn paths(&self) -> impl Iterator<Item = &Path> {
        self.snapshots.values().map(|item| item.path.as_path())
    }
}

#[cfg(windows)]
fn redirected(meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn redirected(meta: &fs::Metadata) -> bool {
    meta.is_symlink()
}
