use super::{
    error::Context,
    manifest::{MANIFEST, SNAPSHOT},
};
use rustix::fs::{CWD, Mode, OFlags, RenameFlags, open, renameat_with};
use sha2::{Digest, Sha256};
use std::{
    ffi::OsString,
    fs::{self, File, OpenOptions},
    io::Read,
    os::unix::{
        ffi::OsStrExt,
        fs::{OpenOptionsExt, PermissionsExt},
    },
    path::{Path, PathBuf},
};
use tempfile::{Builder, TempDir};
pub(super) const PENDING: &str = ".personal-hub-pending-";

pub(super) fn open_regular(path: &Path) -> Result<File, String> {
    let fd = open(
        path,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK,
        Mode::empty(),
    )
    .context("required file is missing, unreadable or a symbolic link")?;
    let file = File::from(fd);
    if !file
        .metadata()
        .context("cannot inspect required file")?
        .is_file()
    {
        return Err("required path is not a regular file".to_owned());
    }
    Ok(file)
}

pub(super) fn new_file(path: &Path) -> Result<File, String> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .context("cannot create private output file")
}

pub(super) fn output_path(target: &Path) -> Result<PathBuf, String> {
    let bytes = target.as_os_str().as_bytes();
    if bytes == b"." || bytes == b".." || bytes.ends_with(b"/.") || bytes.ends_with(b"/..") {
        return Err("target must have an explicit new directory name".to_owned());
    }
    let name = target
        .file_name()
        .filter(|name| !name.as_bytes().starts_with(PENDING.as_bytes()))
        .ok_or("target must name a new directory, not a pending artifact")?;
    if target.as_os_str().as_bytes().ends_with(b"/") {
        return Err("target must name a new directory without a trailing slash".to_owned());
    }
    let parent = target
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let parent = fs::canonicalize(parent).context("target parent must already exist")?;
    if !parent.is_dir() {
        return Err("target parent is not a directory".to_owned());
    }
    let path = parent.join(name);
    match fs::symlink_metadata(&path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(path),
        _ => Err("target already exists or cannot be inspected; refusing overwrite".to_owned()),
    }
}

pub(super) fn stage_in(parent: &Path) -> Result<TempDir, String> {
    Builder::new()
        .prefix(PENDING)
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(parent)
        .context("cannot create private staging directory")
}

// The destination is never replaced, even if another process creates it after preflight.
// A successful rename exposes only complete files. A later fsync failure is reported
// explicitly; the fully prepared artifact may then exist and must be checked.
pub(super) fn publish(stage: TempDir, target: &Path) -> Result<(), String> {
    File::open(stage.path())
        .and_then(|file| file.sync_all())
        .context("cannot sync prepared directory; artifact not published")?;
    let parent = File::open(target.parent().ok_or("missing target parent")?)
        .context("cannot open target parent")?;
    parent
        .sync_all()
        .context("cannot sync target parent; artifact not published")?;
    renameat_with(CWD, stage.path(), CWD, target, RenameFlags::NOREPLACE)
        .context("cannot publish artifact without replacing a target; artifact not published")?;
    // The TempDir's old name no longer exists; it must never own/delete the final name.
    let _ = stage.keep();
    parent.sync_all().context("complete artifact published but parent sync failed; verify the explicit target before retrying")
}

pub(super) fn digest(file: &mut File) -> Result<String, String> {
    let mut hash = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let count = file
            .read(&mut buffer)
            .context("cannot read snapshot for checksum")?;
        if count == 0 {
            break;
        }
        hash.update(&buffer[..count]);
    }
    Ok(hash
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

pub(super) fn backup_directory(source: &Path) -> Result<PathBuf, String> {
    let metadata = fs::symlink_metadata(source).context("backup directory is missing")?;
    if !metadata.is_dir()
        || metadata.file_type().is_symlink()
        || source
            .file_name()
            .is_some_and(|name| name.as_bytes().starts_with(PENDING.as_bytes()))
    {
        return Err(
            "backup must be a published regular directory, not a link or pending artifact"
                .to_owned(),
        );
    }
    let source = fs::canonicalize(source).context("cannot resolve backup directory")?;
    if source
        .file_name()
        .is_some_and(|name| name.as_bytes().starts_with(PENDING.as_bytes()))
    {
        return Err("pending directories are not published backups".to_owned());
    }
    let mut entries: Vec<_> = fs::read_dir(&source)
        .context("cannot read backup directory")?
        .map(|entry| entry.map(|entry| entry.file_name()))
        .collect::<Result<_, _>>()
        .context("cannot enumerate backup files")?;
    entries.sort();
    if entries != [OsString::from(SNAPSHOT), OsString::from(MANIFEST)] {
        return Err("backup must contain exactly database.sqlite3 and manifest.json; side files are not supported".to_owned());
    }
    Ok(source)
}
