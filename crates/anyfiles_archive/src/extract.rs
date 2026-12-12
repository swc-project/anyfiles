//! Extract untrusted archives relative to a caller-managed destination. The caller
//! must prevent other processes from moving or replacing destination directories
//! for the entire operation, including callbacks and deferred link publication.

use std::collections::{BTreeMap, HashMap, HashSet, hash_map::Entry as MapEntry};
use std::ffi::{OsStr, OsString};
use std::fs::{self, OpenOptions};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::reader::resolve_target;
use crate::{Entry, Error, Kind, Limits, Result};

/// How to handle an existing regular file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Collision {
    /// Fail before replacing the file.
    #[default]
    Error,
    /// Atomically replace an existing regular file.
    Replace,
    /// Keep existing regular files.
    Skip,
    /// Keep a regular file newer than the archive member.
    KeepNewer,
}
/// How to handle links found in an archive.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Links {
    /// Reject links.
    #[default]
    Reject,
    /// Omit links.
    Skip,
    /// Rebase links to their selected, confined targets.
    Safe,
}
/// Permissions applied to extracted files.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Permissions {
    /// Restore ordinary permission bits.
    #[default]
    Archive,
    /// Respect the process default.
    Default,
    /// Preserve executable intent, subject to the process umask.
    Executable,
}
/// Settings shared by indexed and sequential extraction.
#[derive(Clone, Copy, Debug, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ExtractOptions {
    /// Drop this many leading path components after validating the name.
    pub strip: usize,
    /// Handle existing files.
    pub collision: Collision,
    /// Handle symbolic links and hardlinks.
    pub links: Links,
    /// Handle ordinary permission bits.
    pub permissions: Permissions,
    /// Restore modification times where present.
    pub preserve_mtime: bool,
}
impl Default for ExtractOptions {
    fn default() -> Self {
        Self {
            strip: 0,
            collision: Collision::Error,
            links: Links::Reject,
            permissions: Permissions::Archive,
            preserve_mtime: true,
        }
    }
}

fn unsafe_path() -> Error {
    Error::new("UNSAFE_PATH", "unsafe extraction path or filesystem object")
}
fn components(name: &str) -> Result<Vec<&str>> {
    if name.starts_with('/') || name.contains(['\\', ':', '\0']) {
        return Err(unsafe_path());
    }
    let mut parts = Vec::new();
    for part in name.split('/').filter(|v| !v.is_empty() && *v != ".") {
        if part == ".."
            || part.ends_with(['.', ' '])
            || part.bytes().any(|c| c < 32)
            || part.contains(['<', '>', '"', '|', '?', '*'])
        {
            return Err(unsafe_path());
        }
        let stem = part
            .split('.')
            .next()
            .unwrap_or("")
            .trim_end()
            .to_ascii_uppercase();
        if matches!(
            stem.as_str(),
            "CON" | "NUL" | "PRN" | "AUX" | "CONIN$" | "CONOUT$"
        ) || ((stem.starts_with("COM") || stem.starts_with("LPT"))
            && matches!(
                stem.get(3..),
                Some("1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³")
            ))
        {
            return Err(unsafe_path());
        }
        parts.push(part);
    }
    Ok(parts)
}

// The caller keeps destination directories in place. Regular files can
// change while extraction runs, so only directory spellings are cached.
#[derive(Default)]
struct DirectoryNames(HashMap<PathBuf, HashSet<OsString>>);

impl DirectoryNames {
    fn check_existing(&mut self, parent: &Path, name: &str) -> Result<Option<fs::Metadata>> {
        let path = parent.join(name);
        let meta = match fs::symlink_metadata(&path) {
            Ok(m) => m,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        if meta.file_type().is_symlink() {
            return Err(unsafe_path());
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if meta.file_attributes() & 0x400 != 0 {
                return Err(unsafe_path());
            }
        }
        let name = OsStr::new(name);
        if !meta.is_dir() {
            return if live_file_name_matches(&path, name)? {
                Ok(Some(meta))
            } else {
                Err(unsafe_path())
            };
        }
        let names = match self.0.entry(parent.to_owned()) {
            MapEntry::Occupied(entry) => entry.into_mut(),
            MapEntry::Vacant(entry) => {
                let mut names = HashSet::new();
                for item in fs::read_dir(parent)? {
                    let item = item?;
                    if item.file_type()?.is_dir() {
                        names.insert(item.file_name());
                    }
                }
                entry.insert(names)
            }
        };
        if names.contains(name) {
            return Ok(Some(meta));
        }
        // A callback or another process may add an entry after the cache
        // was filled. Check its exact spelling before accepting it.
        for item in fs::read_dir(parent)? {
            let actual = item?.file_name();
            if actual == name {
                names.insert(actual);
                return Ok(Some(meta));
            }
        }
        Err(unsafe_path())
    }

    fn record(&mut self, parent: &Path, name: &str) {
        if let Some(names) = self.0.get_mut(parent) {
            names.insert(name.into());
        }
    }

    fn directory(&mut self, parent: &Path, name: &str, create: bool) -> Result<PathBuf> {
        let path = parent.join(name);
        if create {
            match fs::create_dir(&path) {
                Ok(()) => {
                    self.record(parent, name);
                    return Ok(path);
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e.into()),
            }
        }
        match self.check_existing(parent, name)? {
            Some(meta) if meta.is_dir() => Ok(path),
            _ => Err(unsafe_path()),
        }
    }

    fn walk(&mut self, root: &Path, parts: &[&str], create: bool) -> Result<PathBuf> {
        let mut dir = root.to_owned();
        for part in parts {
            dir = self.directory(&dir, part, create)?
        }
        Ok(dir)
    }
}

fn live_file_name_matches(path: &Path, name: &OsStr) -> io::Result<bool> {
    let Some(parent) = path.parent() else {
        return Ok(false);
    };
    #[cfg(any(target_os = "linux", target_os = "android"))]
    if ext_directory_has_exact_lookup(parent).unwrap_or(false) {
        return Ok(true);
    }
    for item in fs::read_dir(parent)? {
        if item?.file_name() == name {
            return Ok(true);
        }
    }
    Ok(false)
}

// On ext2, ext3, and ext4, a directory without the case-folding flag
// resolves the live entry only when the spelling is exact.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn ext_directory_has_exact_lookup(parent: &Path) -> Option<bool> {
    const EXT_SUPER_MAGIC: u32 = 0xef53;
    const FS_CASEFOLD_FL: u32 = 0x4000_0000;
    let directory = fs::File::open(parent).ok()?;
    let kind = rustix::fs::fstatfs(&directory).ok()?.f_type;
    if kind != EXT_SUPER_MAGIC as rustix::fs::FsWord {
        return None;
    }
    let flags = rustix::fs::ioctl_getflags(&directory).ok()?;
    Some(flags.bits() & FS_CASEFOLD_FL == 0)
}

// Use a no-replace rename where the host has one. WASI preview 1 exposes
// atomic link creation but has no no-replace rename primitive. On WASI the
// temporary name is removed when `stage` drops, after the new link exists.
fn publish_new(stage: tempfile::TempPath, destination: &Path) -> io::Result<()> {
    #[cfg(not(target_os = "wasi"))]
    {
        stage
            .persist_noclobber(destination)
            .map_err(|error| error.error)
    }
    #[cfg(target_os = "wasi")]
    {
        fs::hard_link(&stage, destination)
    }
}

fn system_time(ms: i64) -> Option<SystemTime> {
    let d = Duration::from_millis(ms.unsigned_abs());
    if ms < 0 {
        UNIX_EPOCH.checked_sub(d)
    } else {
        UNIX_EPOCH.checked_add(d)
    }
}

// WASI preview 1 cannot set POSIX modes. The Node host performs these
// operations on the validated path and acknowledges them before publication.
#[cfg(target_os = "wasi")]
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase", tag = "action")]
pub(crate) enum HostAction<'a> {
    Chmod {
        path: &'a Path,
        mode: u32,
        mask: bool,
    },
    Symlink {
        path: &'a Path,
        target: &'a str,
    },
}
#[cfg(target_os = "wasi")]
type Host<'a> = Box<dyn Fn(HostAction<'_>) -> Result<()> + 'a>;

impl Extraction<'_> {
    fn attributes(
        &self,
        path: &Path,
        mode: Option<u32>,
        mtime: Option<i64>,
        executable: bool,
    ) -> Result<()> {
        #[cfg(unix)]
        if let Some(mode) = mode {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(path, fs::Permissions::from_mode(mode & 0o777))?
        }
        #[cfg(target_os = "wasi")]
        if let Some(mode) = mode.or(executable.then_some(0o777)) {
            (self.host)(HostAction::Chmod {
                path,
                mode: mode & 0o777,
                mask: executable,
            })?;
        }
        #[cfg(windows)]
        let _ = mode;
        #[cfg(not(target_os = "wasi"))]
        let _ = executable;
        if let Some(t) = mtime.and_then(system_time) {
            fs::set_times(path, fs::FileTimes::new().set_modified(t))?
        }
        Ok(())
    }
}

#[derive(Clone)]
struct Target {
    path: String,
    kind: Kind,
}
struct PendingLink {
    original: String,
    path: String,
    target: String,
    kind: Kind,
}
/// A confined extraction operation. Finalize to publish links and directory metadata.
pub(crate) struct Extraction<'a> {
    #[cfg(target_os = "wasi")]
    host: Host<'a>,
    root: PathBuf,
    options: &'a ExtractOptions,
    limits: Limits,
    total: u64,
    targets: HashMap<String, Option<Target>>,
    links: Vec<PendingLink>,
    directories: BTreeMap<String, (Option<u32>, Option<i64>)>,
    directory_names: DirectoryNames,
    // Creation modes of the process default, for each destination directory.
    #[cfg(unix)]
    default_modes: HashMap<PathBuf, [Option<u32>; 2]>,
}

impl<'a> Extraction<'a> {
    /// Open the caller's destination, creating it if needed.
    pub fn new(
        destination: &Path,
        options: &'a ExtractOptions,
        limits: Limits,
        #[cfg(target_os = "wasi")] host: Host<'a>,
    ) -> Result<Self> {
        let absolute = if destination.is_absolute() {
            destination.to_owned()
        } else {
            std::path::absolute(destination)?
        };
        let root: PathBuf = absolute.components().collect();
        let destination = &root;
        std::fs::create_dir_all(destination)?;
        let meta = std::fs::symlink_metadata(destination)?;
        if !meta.is_dir() || meta.is_symlink() {
            return Err(unsafe_path());
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if meta.file_attributes() & 0x400 != 0 {
                return Err(unsafe_path());
            }
        }
        Ok(Self {
            #[cfg(target_os = "wasi")]
            host,
            root,
            options,
            limits,
            total: 0,
            targets: HashMap::new(),
            links: Vec::new(),
            directories: BTreeMap::new(),
            directory_names: DirectoryNames::default(),
            #[cfg(unix)]
            default_modes: HashMap::new(),
        })
    }
    // The mode that a new file gets from the process (umask, and a default ACL of
    // the directory). A private file cannot tell it, so create and remove a probe
    // once for each directory and kind.
    #[cfg(unix)]
    fn default_mode(&mut self, parent: &Path, executable: bool) -> io::Result<u32> {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let slot = usize::from(executable);
        if let Some(mode) = self.default_modes.get(parent).and_then(|modes| modes[slot]) {
            return Ok(mode);
        }
        let probe = tempfile::Builder::new()
            .prefix(".anyfiles-")
            .make_in(parent, |path| {
                let mut opts = OpenOptions::new();
                opts.create_new(true).write(true);
                if executable {
                    opts.mode(0o777);
                }
                opts.open(path)
            })?;
        let mode = probe.as_file().metadata()?.permissions().mode() & 0o777;
        self.default_modes.entry(parent.to_owned()).or_default()[slot] = Some(mode);
        Ok(mode)
    }
    /// Extract one already-selected entry. A replacement stream can provide transformed data.
    fn put(
        &mut self,
        entry: &Entry,
        name: &str,
        mode: Option<u32>,
        mut data: impl Read,
    ) -> Result<&'static str> {
        let mut outcome = "written";
        let original = components(&entry.name)?;
        let mapped = components(name)?;
        let Some(parts) = mapped.get(self.options.strip..) else {
            return Ok("skipped");
        };
        let Some((leaf, parents)) = parts.split_last() else {
            return Ok("skipped");
        };
        let path = parts.join("/");
        let mtime = entry.mtime.filter(|_| self.options.preserve_mtime);
        let mode = mode.or(entry
            .mode
            .filter(|_| self.options.permissions == Permissions::Archive));
        if matches!(entry.kind, Kind::Symlink | Kind::Hardlink) {
            match self.options.links {
                Links::Reject => return Err(unsafe_path()),
                Links::Skip => return Ok("skipped"),
                Links::Safe => {}
            }
        }
        let parent = self.directory_names.walk(&self.root, parents, true)?;
        match entry.kind {
            Kind::Directory => {
                self.directory_names.directory(&parent, leaf, true)?;
                self.directories.insert(path.clone(), (mode, mtime));
            }
            Kind::File => 'regular: {
                outcome = "skipped";
                let dest = parent.join(leaf);
                let executable = mode.is_none()
                    && self.options.permissions == Permissions::Executable
                    && entry.mode.is_some_and(|m| m & 0o111 != 0);
                // One temporary file in the destination parent. Its name is not
                // the final name, so a crash cannot leave a partial member. The
                // file starts private (mode 0600 on POSIX), so no other user can
                // read the bytes before the final permissions are applied.
                let mut staged = tempfile::Builder::new()
                    .prefix(".anyfiles-")
                    .tempfile_in(&parent)?;
                // A member without a mode keeps the creation mode of the
                // process default. Apply it before publication.
                #[cfg(unix)]
                let mode = match mode {
                    Some(mode) => Some(mode),
                    None => Some(self.default_mode(&parent, executable)?),
                };
                let limit = self
                    .limits
                    .max_entry_bytes
                    .min(self.limits.max_total_bytes - self.total);
                let size = io::copy(&mut (&mut data).take(limit), &mut staged)?;
                if data.read(&mut [0])? != 0 {
                    return Err(Error::limit());
                }
                self.total += size;
                self.attributes(staged.path(), mode, mtime, executable)?;
                let mut stage = staged.into_temp_path();
                if let Some(existing) = self.directory_names.check_existing(&parent, leaf)? {
                    if !existing.is_file() {
                        return Err(unsafe_path());
                    }
                    match self.options.collision {
                        Collision::Skip => break 'regular,
                        Collision::KeepNewer => {
                            let Some(time) = entry.mtime.and_then(system_time) else {
                                break 'regular;
                            };
                            if existing.modified()? > time {
                                break 'regular;
                            }
                        }
                        Collision::Error | Collision::Replace => {}
                    }
                }
                if matches!(self.options.collision, Collision::Error | Collision::Skip) {
                    match publish_new(stage, &dest) {
                        Ok(()) => {}
                        Err(e)
                            if self.options.collision == Collision::Skip
                                && e.kind() == io::ErrorKind::AlreadyExists =>
                        {
                            return Ok("skipped");
                        }
                        Err(e) => return Err(e.into()),
                    }
                } else {
                    fs::rename(&stage, &dest)?;
                    // Rename removed the temporary name. Do not unlink it on drop.
                    stage.disable_cleanup(true);
                }
                outcome = "written";
            }
            Kind::Symlink | Kind::Hardlink => {
                let target = entry.link_target.clone().ok_or_else(unsafe_path)?;
                outcome = "deferred";
                self.links.push(PendingLink {
                    original: original.join("/"),
                    path: path.clone(),
                    target,
                    kind: entry.kind,
                });
            }
            Kind::Other => {
                return Err(Error::new(
                    "UNSUPPORTED_FEATURE",
                    "special files cannot be extracted",
                ));
            }
        }
        if self.options.links == Links::Safe {
            let mut src = original.clone();
            let mut dst = parts.to_vec();
            let mut kind = entry.kind;
            loop {
                let key = src.join("/");
                let path = dst.join("/");
                let value = self.targets.entry(key).or_insert_with(|| {
                    Some(Target {
                        path: path.clone(),
                        kind,
                    })
                });
                if value
                    .as_ref()
                    .is_some_and(|v| v.path != path || v.kind != kind)
                {
                    *value = None
                }
                if dst.is_empty() || src.is_empty() {
                    break;
                }
                src.pop();
                dst.pop();
                kind = Kind::Directory;
            }
        }
        Ok(outcome)
    }
    /// Resolve selected link targets and apply directory metadata after writing children.
    pub fn finish(mut self) -> Result<()> {
        for link in &self.links {
            let parent = if link.kind == Kind::Symlink {
                link.original.rsplit_once('/').map_or("", |(p, _)| p)
            } else {
                ""
            };
            let target = resolve_target(parent, &link.target)?;
            let target = self
                .targets
                .get(&target)
                .and_then(Option::as_ref)
                .ok_or_else(unsafe_path)?;
            if !matches!(target.kind, Kind::Directory | Kind::File)
                || (link.kind == Kind::Hardlink && target.kind != Kind::File)
            {
                return Err(unsafe_path());
            }
            let src: Vec<_> = components(&target.path)?;
            let dst: Vec<_> = link.path.split('/').collect();
            let (leaf, parents) = dst.split_last().ok_or_else(unsafe_path)?;
            let parent = self.directory_names.walk(&self.root, parents, false)?;
            self.directory_names.check_existing(&parent, leaf)?;
            if link.kind == Kind::Hardlink {
                let (target_leaf, target_parents) = src.split_last().ok_or_else(unsafe_path)?;
                let source = self
                    .directory_names
                    .walk(&self.root, target_parents, false)?;
                if !self
                    .directory_names
                    .check_existing(&source, target_leaf)?
                    .is_some_and(|m| m.is_file())
                {
                    return Err(unsafe_path());
                }
                fs::hard_link(source.join(target_leaf), parent.join(leaf))?;
            } else {
                let common = src.iter().zip(parents).take_while(|(a, b)| a == b).count();
                let rel = std::iter::repeat_n("..", parents.len() - common)
                    .chain(src[common..].iter().copied())
                    .collect::<Vec<_>>()
                    .join("/");
                let rel = if rel.is_empty() { "." } else { &rel };
                #[cfg(unix)]
                std::os::unix::fs::symlink(rel, parent.join(leaf))?;
                #[cfg(target_os = "wasi")]
                (self.host)(HostAction::Symlink {
                    path: &parent.join(leaf),
                    target: rel,
                })?;
                #[cfg(windows)]
                if target.kind == Kind::Directory {
                    std::os::windows::fs::symlink_dir(rel, parent.join(leaf))?
                } else {
                    std::os::windows::fs::symlink_file(rel, parent.join(leaf))?
                }
            }
        }
        for (path, &(mode, mtime)) in self.directories.iter().rev() {
            let dir = self.directory_names.walk(
                &self.root,
                &path.split('/').collect::<Vec<_>>(),
                false,
            )?;
            self.attributes(&dir, mode, mtime, false)?;
        }
        Ok(())
    }
}

/// Metadata supplied by an indexed reader or a forward cursor.
#[derive(serde::Deserialize)]
pub(crate) struct Member {
    pub index: usize,
    pub name: String,
    pub mapped_name: Option<String>,
    pub kind: Kind,
    pub mtime: Option<i64>,
    pub mode: Option<u32>,
    pub mapped_mode: Option<u32>,
    pub link_target: Option<String>,
}
impl Member {
    pub(crate) fn publish(
        self,
        extraction: &mut Extraction<'_>,
        data: impl Read,
    ) -> Result<&'static str> {
        let entry = Entry {
            name: self.name,
            kind: self.kind,
            size: 0,
            mtime: self.mtime,
            mode: self.mode,
            link_target: self.link_target,
            zip: None,
        };
        extraction
            .put(
                &entry,
                self.mapped_name.as_deref().unwrap_or(&entry.name),
                self.mapped_mode,
                data,
            )
            .map_err(|e| e.at(self.index))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Entry, Kind, Limits};
    use std::time::Duration;

    const WHEN: i64 = 1_700_000_000_000;

    fn file(name: &str, mode: Option<u32>, mtime: Option<i64>) -> Entry {
        Entry {
            name: name.to_owned(),
            kind: Kind::File,
            size: 0,
            mode,
            mtime,
            link_target: None,
            zip: None,
        }
    }

    fn publish(
        destination: &Path,
        options: &ExtractOptions,
        limits: Limits,
        members: &[(&Entry, &[u8])],
    ) -> Result<()> {
        let mut extraction = Extraction::new(destination, options, limits)?;
        for (entry, data) in members {
            extraction.put(entry, &entry.name, None, *data)?;
        }
        extraction.finish()
    }

    fn leftovers(dir: &Path) -> Vec<String> {
        let mut found = Vec::new();
        for item in fs::read_dir(dir).unwrap() {
            let item = item.unwrap();
            let name = item.file_name().into_string().unwrap();
            if name.starts_with(".anyfiles-") {
                found.push(item.path().strip_prefix(dir).unwrap().display().to_string());
            } else if item.file_type().unwrap().is_dir() {
                found.extend(leftovers(&item.path()));
            }
        }
        found
    }

    fn stamp(path: &Path, ms: i64) {
        let time = UNIX_EPOCH + Duration::from_millis(ms as u64);
        fs::set_times(path, fs::FileTimes::new().set_modified(time)).unwrap();
    }

    #[test]
    fn regular_file_keeps_bytes_metadata_and_removes_the_temporary_file() {
        let destination = tempfile::tempdir().unwrap();
        let options = ExtractOptions::default();
        let entry = file("dir/file", Some(0o640), Some(WHEN));
        publish(
            destination.path(),
            &options,
            Limits::default(),
            &[(&entry, b"payload")],
        )
        .unwrap();
        let path = destination.path().join("dir/file");
        assert_eq!(fs::read(&path).unwrap(), b"payload");
        assert!(leftovers(destination.path()).is_empty());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o640
            );
        }
        let modified = fs::metadata(&path)
            .unwrap()
            .modified()
            .unwrap()
            .duration_since(UNIX_EPOCH)
            .unwrap();
        assert_eq!(modified, Duration::from_millis(WHEN as u64));
    }

    #[test]
    fn collisions_keep_the_previous_rules() {
        let destination = tempfile::tempdir().unwrap();
        let path = destination.path().join("a");
        fs::write(&path, b"old").unwrap();
        stamp(&path, WHEN + 60_000);
        let entry = file("a", Some(0o640), Some(WHEN));
        let error = publish(
            destination.path(),
            &ExtractOptions::default(),
            Limits::default(),
            &[(&entry, b"new")],
        )
        .unwrap_err();
        assert_eq!(error.io.unwrap().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&path).unwrap(), b"old");

        for collision in [Collision::Skip, Collision::KeepNewer] {
            let options = ExtractOptions {
                collision,
                ..ExtractOptions::default()
            };
            publish(
                destination.path(),
                &options,
                Limits::default(),
                &[(&entry, b"new")],
            )
            .unwrap();
            assert_eq!(fs::read(&path).unwrap(), b"old");
        }

        stamp(&path, WHEN - 60_000);
        let options = ExtractOptions {
            collision: Collision::KeepNewer,
            ..ExtractOptions::default()
        };
        publish(
            destination.path(),
            &options,
            Limits::default(),
            &[(&entry, b"newer")],
        )
        .unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"newer");

        let options = ExtractOptions {
            collision: Collision::Replace,
            ..ExtractOptions::default()
        };
        publish(
            destination.path(),
            &options,
            Limits::default(),
            &[(&entry, b"replaced")],
        )
        .unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"replaced");
        assert!(leftovers(destination.path()).is_empty());
    }

    #[test]
    fn a_rejected_write_does_not_replace_or_create_the_final_name() {
        let destination = tempfile::tempdir().unwrap();
        fs::write(destination.path().join("a"), b"old").unwrap();
        let limits = Limits {
            max_entry_bytes: 3,
            ..Limits::default()
        };
        let existing = file("a", None, None);
        let created = file("b", None, None);
        let options = ExtractOptions {
            collision: Collision::Replace,
            ..ExtractOptions::default()
        };
        let error = publish(
            destination.path(),
            &options,
            limits,
            &[(&existing, b"abcd"), (&created, b"abcd")],
        )
        .unwrap_err();
        assert_eq!(error.code, "LIMIT_EXCEEDED");
        assert_eq!(fs::read(destination.path().join("a")).unwrap(), b"old");
        assert!(!destination.path().join("b").exists());
        assert!(leftovers(destination.path()).is_empty());
    }

    #[test]
    fn skipped_bytes_still_count_toward_the_total_limit() {
        let destination = tempfile::tempdir().unwrap();
        fs::write(destination.path().join("a"), b"old").unwrap();
        let limits = Limits {
            max_total_bytes: 10,
            ..Limits::default()
        };
        let options = ExtractOptions {
            collision: Collision::Skip,
            ..ExtractOptions::default()
        };
        let first = file("a", None, None);
        let second = file("b", None, None);
        let error = publish(
            destination.path(),
            &options,
            limits,
            &[(&first, b"123456"), (&second, b"12345")],
        )
        .unwrap_err();
        assert_eq!(error.code, "LIMIT_EXCEEDED");
        assert_eq!(fs::read(destination.path().join("a")).unwrap(), b"old");
        assert!(!destination.path().join("b").exists());
    }

    #[cfg(unix)]
    #[test]
    fn creation_mode_follows_the_permission_policy() {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

        fn created(mode: Option<u32>) -> u32 {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("control");
            let mut opts = OpenOptions::new();
            opts.create_new(true).write(true);
            if let Some(mode) = mode {
                opts.mode(mode);
            }
            opts.open(&path).unwrap();
            fs::metadata(&path).unwrap().permissions().mode() & 0o777
        }

        let destination = tempfile::tempdir().unwrap();
        let options = ExtractOptions {
            permissions: Permissions::Default,
            ..ExtractOptions::default()
        };
        let entry = file("plain", Some(0o751), None);
        publish(
            destination.path(),
            &options,
            Limits::default(),
            &[(&entry, b"x")],
        )
        .unwrap();
        let mode = fs::metadata(destination.path().join("plain"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, created(None));

        let options = ExtractOptions {
            permissions: Permissions::Executable,
            ..ExtractOptions::default()
        };
        let executable = file("program", Some(0o755), None);
        publish(
            destination.path(),
            &options,
            Limits::default(),
            &[(&executable, b"x")],
        )
        .unwrap();
        let mode = fs::metadata(destination.path().join("program"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, created(Some(0o777)));
    }

    #[cfg(unix)]
    #[test]
    fn staged_bytes_stay_private_until_the_final_mode_is_applied() {
        use std::os::unix::fs::PermissionsExt;

        struct Probe<'a>(&'a Path, &'a [u8], Vec<u32>);
        impl Read for Probe<'_> {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                for item in fs::read_dir(self.0)? {
                    let item = item?;
                    if item.file_name().to_string_lossy().starts_with(".anyfiles-") {
                        let mode = item.metadata()?.permissions().mode() & 0o777;
                        self.2.push(mode);
                    }
                }
                self.1.read(buf)
            }
        }

        let destination = tempfile::tempdir().unwrap();
        for (name, mode, permissions) in [
            ("archive", Some(0o644), Permissions::Archive),
            ("default", None, Permissions::Default),
            ("program", Some(0o755), Permissions::Executable),
        ] {
            let options = ExtractOptions {
                permissions,
                ..ExtractOptions::default()
            };
            let entry = file(name, mode, None);
            let mut extraction =
                Extraction::new(destination.path(), &options, Limits::default()).unwrap();
            let mut data = Probe(destination.path(), b"secret", Vec::new());
            extraction.put(&entry, name, None, &mut data).unwrap();
            extraction.finish().unwrap();
            assert!(!data.2.is_empty());
            assert!(
                data.2.iter().all(|&mode| mode == 0o600),
                "{name}: {:?}",
                data.2
                    .iter()
                    .map(|mode| format!("{mode:o}"))
                    .collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn a_skipped_file_remains_a_hardlink_target() {
        let destination = tempfile::tempdir().unwrap();
        fs::write(destination.path().join("a"), b"old").unwrap();
        let options = ExtractOptions {
            collision: Collision::Skip,
            links: Links::Safe,
            ..ExtractOptions::default()
        };
        let existing = file("a", None, Some(WHEN));
        let mut link = file("b", None, None);
        link.kind = Kind::Hardlink;
        link.link_target = Some("a".to_owned());
        publish(
            destination.path(),
            &options,
            Limits::default(),
            &[(&existing, b"new"), (&link, b"")],
        )
        .unwrap();
        assert_eq!(fs::read(destination.path().join("b")).unwrap(), b"old");
        assert_eq!(
            fs::metadata(destination.path().join("a")).unwrap().len(),
            fs::metadata(destination.path().join("b")).unwrap().len()
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            assert_eq!(
                fs::metadata(destination.path().join("a")).unwrap().ino(),
                fs::metadata(destination.path().join("b")).unwrap().ino()
            );
        }
    }

    #[test]
    fn caches_directory_names_and_checks_live_metadata() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        fs::create_dir(root.join("first")).unwrap();
        let mut names = DirectoryNames::default();
        assert!(
            names
                .check_existing(root, "first")
                .unwrap()
                .unwrap()
                .is_dir()
        );

        names.directory(root, "created", true).unwrap();
        assert!(
            names
                .check_existing(root, "created")
                .unwrap()
                .unwrap()
                .is_dir()
        );
        fs::remove_dir(root.join("first")).unwrap();
        assert!(names.check_existing(root, "first").unwrap().is_none());

        fs::create_dir(root.join("external")).unwrap();
        assert!(
            names
                .check_existing(root, "external")
                .unwrap()
                .unwrap()
                .is_dir()
        );
        assert!(names.0[root].contains(OsStr::new("external")));
    }

    #[test]
    fn checks_the_live_spelling_of_renamed_files() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        fs::create_dir(root.join("directory")).unwrap();
        let before = root.join("member");
        let after = root.join("MEMBER");
        let intermediate = root.join("rename-in-progress");
        fs::write(&before, []).unwrap();
        let mut names = DirectoryNames::default();
        names.check_existing(root, "directory").unwrap();
        assert!(
            names
                .check_existing(root, "member")
                .unwrap()
                .unwrap()
                .is_file()
        );
        assert!(!names.0[root].contains(OsStr::new("member")));

        fs::rename(&before, &intermediate).unwrap();
        fs::rename(&intermediate, &after).unwrap();
        assert!(
            names
                .check_existing(root, "MEMBER")
                .unwrap()
                .unwrap()
                .is_file()
        );
        if fs::symlink_metadata(&before).is_ok() {
            assert_eq!(
                names.check_existing(root, "member").unwrap_err().code,
                "UNSAFE_PATH"
            );
        } else {
            assert!(names.check_existing(root, "member").unwrap().is_none());
        }
    }
}
