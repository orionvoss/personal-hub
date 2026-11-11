//! Private local files used by the adapter. The wire and journal formats are portable.
use std::{
    fs::{self, File},
    io::{self, BufWriter, Read, Write},
    path::Path,
};

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;
#[cfg(unix)]
use unix as platform;
#[cfg(windows)]
use windows as platform;

pub(super) fn absolute_local_path(path: &Path) -> bool {
    path.is_absolute() && platform::local_path(path)
}

pub(super) fn read(path: &Path, max: u64) -> Result<Vec<u8>, String> {
    if !absolute_local_path(path) {
        return Err("absolute_private_path_required".into());
    }
    let mut file = platform::open_file(path, false).map_err(|_| "private_file_unavailable")?;
    platform::check_file(&file).map_err(|_| "private_file_permissions_required")?;
    if file
        .metadata()
        .map_err(|_| "private_file_unavailable")?
        .len()
        > max
    {
        return Err("private_file_too_large".into());
    }
    let mut bytes = Vec::new();
    Read::by_ref(&mut file)
        .take(max + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "private_file_unavailable")?;
    if bytes.len() as u64 > max {
        return Err("private_file_too_large".into());
    }
    Ok(bytes)
}

pub(super) fn create_directory(path: &Path) -> Result<(), String> {
    match platform::create_directory(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(_) => Err("state_directory_unavailable".into()),
    }
}

pub(super) struct DirectoryLock {
    _directory: File,
    #[cfg(windows)]
    _startup_file: File,
}

pub(super) fn lock_directory(path: &Path, in_use: &str) -> Result<DirectoryLock, String> {
    let directory =
        platform::open_directory(path).map_err(|_| "private_state_directory_required")?;
    #[cfg(unix)]
    directory.try_lock().map_err(|_| in_use)?;
    // Windows locks a file region. Keep adapter.lock as the initialized-journal
    // marker and use a separate file to serialize even the first login.
    #[cfg(windows)]
    let startup_file = lock_file(&path.join("startup.lock"), in_use)?;
    Ok(DirectoryLock {
        _directory: directory,
        #[cfg(windows)]
        _startup_file: startup_file,
    })
}

pub(super) fn lock_file(path: &Path, in_use: &str) -> Result<File, String> {
    let lock = platform::open_file(path, true).map_err(|_| "state_lock_unavailable")?;
    platform::check_file(&lock).map_err(|_| "private_state_lock_required")?;
    lock.try_lock().map_err(|_| in_use)?;
    Ok(lock)
}

pub(super) fn publish(
    directory: &Path,
    name: &str,
    value: &impl serde::Serialize,
    error: &'static str,
) -> Result<(), String> {
    let mut temporary = tempfile::NamedTempFile::new_in(directory).map_err(|_| error)?;
    platform::protect_temp(temporary.as_file()).map_err(|_| error)?;
    // JSON emits many small tokens. Buffer them before the file boundary while
    // still surfacing flush failures before fsync and atomic replacement.
    {
        let mut writer = BufWriter::with_capacity(64 * 1024, &mut temporary);
        serde_json::to_writer(&mut writer, value).map_err(|_| error)?;
        writer.flush().map_err(|_| error)?;
    }
    temporary
        .flush()
        .and_then(|()| temporary.as_file().sync_all())
        .map_err(|_| error)?;
    platform::replace(temporary, &directory.join(name)).map_err(|_| error)?;
    Ok(())
}

pub(super) fn exists(path: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(_) => Err("private_state_unavailable".into()),
    }
}
