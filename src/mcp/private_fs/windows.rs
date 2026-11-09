use std::{
    ffi::{OsString, c_void},
    fs::{self, File, OpenOptions},
    io,
    mem::{MaybeUninit, offset_of, size_of},
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Component, Path, Prefix},
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::{ERROR_SUCCESS, LocalFree},
    Security::{
        ACCESS_ALLOWED_ACE, ACE_HEADER,
        Authorization::{GetSecurityInfo, SE_FILE_OBJECT},
        DACL_SECURITY_INFORMATION, EqualSid, GetAce, GetTokenInformation, IsValidAcl, IsValidSid,
        IsWellKnownSid, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SID, TOKEN_QUERY,
        TOKEN_USER, TokenUser, WinBuiltinAdministratorsSid, WinLocalSystemSid,
    },
    Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_REPARSE_POINT,
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
        FILE_SHARE_WRITE, GetDriveTypeW, GetFileInformationByHandle, GetFinalPathNameByHandleW,
        MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW, SetFileAttributesW,
    },
    System::{
        SystemServices::{ACCESS_ALLOWED_ACE_TYPE, ACCESS_DENIED_ACE_TYPE},
        Threading::{GetCurrentProcess, OpenProcessToken},
        WindowsProgramming::DRIVE_FIXED,
    },
};

pub(super) fn local_path(path: &Path) -> bool {
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return false;
    };
    let drive = match prefix.kind() {
        Prefix::Disk(drive) | Prefix::VerbatimDisk(drive) => drive,
        _ => return false,
    };
    let root = [u16::from(drive), u16::from(b':'), u16::from(b'\\'), 0];
    // SAFETY: root is a nul-terminated drive root valid for the call.
    unsafe { GetDriveTypeW(root.as_ptr()) == DRIVE_FIXED }
}

pub(super) fn create_directory(path: &Path) -> io::Result<()> {
    // The caller's private parent directory supplies the inheritable ACL.
    let parent = path.parent().ok_or(io::ErrorKind::PermissionDenied)?;
    let _parent = open_directory(parent)?;
    fs::create_dir(path)
}

pub(super) fn open_directory(path: &Path) -> io::Result<File> {
    let directory = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    if !directory.metadata()?.is_dir() {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    check_security(&directory, true)?;
    Ok(directory)
}

pub(super) fn open_file(path: &Path, create: bool) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(create)
        .create(create)
        .truncate(false)
        .share_mode(if create {
            FILE_SHARE_READ | FILE_SHARE_WRITE
        } else {
            FILE_SHARE_READ
        })
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

pub(super) fn check_file(file: &File) -> io::Result<()> {
    if !file.metadata()?.is_file() {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    check_security(file, false)
}

pub(super) fn protect_temp(file: &File) -> io::Result<()> {
    check_file(file)
}

pub(super) fn replace(temporary: tempfile::NamedTempFile, path: &Path) -> io::Result<()> {
    let temp_path = temporary.into_temp_path();
    let parent = path
        .parent()
        .expect("private state has a parent")
        .canonicalize()?;
    let source = parent.join(temp_path.file_name().expect("named temporary file"));
    let destination = parent.join(path.file_name().expect("private state file"));
    let source: Vec<_> = source.as_os_str().encode_wide().chain([0]).collect();
    let destination: Vec<_> = destination.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: both paths are nul-terminated and reside in the same validated directory.
    unsafe {
        if SetFileAttributesW(source.as_ptr(), FILE_ATTRIBUTE_NORMAL) == 0
            || MoveFileExW(
                source.as_ptr(),
                destination.as_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            ) == 0
        {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

struct SecurityDescriptor(PSECURITY_DESCRIPTOR);

impl Drop for SecurityDescriptor {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: GetSecurityInfo allocated this descriptor with LocalAlloc.
            unsafe { LocalFree(self.0) };
        }
    }
}

fn check_security(file: &File, directory: bool) -> io::Result<()> {
    let handle = file.as_raw_handle();
    let mut info = MaybeUninit::<BY_HANDLE_FILE_INFORMATION>::uninit();
    // SAFETY: handle is live and info has the layout required by the API.
    let info = unsafe {
        if GetFileInformationByHandle(handle, info.as_mut_ptr()) == 0 {
            return Err(io::Error::last_os_error());
        }
        info.assume_init()
    };
    if info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || (!directory && info.nNumberOfLinks != 1)
        || !on_local_disk(file)
    {
        return Err(io::ErrorKind::PermissionDenied.into());
    }

    let token = current_user()?;
    let mut descriptor = SecurityDescriptor(null_mut());
    let mut owner = null_mut();
    let mut acl = null_mut();
    // SAFETY: the token buffer remains live and aligned. GetSecurityInfo owns
    // the returned ACL and SIDs for the lifetime of the descriptor.
    unsafe {
        let user = (*token.as_ptr().cast::<TOKEN_USER>()).User.Sid;
        let error = GetSecurityInfo(
            handle,
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            &mut acl,
            null_mut(),
            &mut descriptor.0,
        );
        if error != ERROR_SUCCESS
            || acl.is_null()
            || IsValidAcl(acl) == 0
            || !trusted_sid(owner, user)
        {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        for index in 0..u32::from((*acl).AceCount) {
            let mut ace = null_mut();
            if GetAce(acl, index, &mut ace) == 0 || ace.is_null() {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            let header = &*ace.cast::<ACE_HEADER>();
            match u32::from(header.AceType) {
                ACCESS_DENIED_ACE_TYPE => {}
                ACCESS_ALLOWED_ACE_TYPE if allowed_ace(ace, usize::from(header.AceSize), user) => {}
                _ => return Err(io::ErrorKind::PermissionDenied.into()),
            }
        }
    }
    Ok(())
}

fn on_local_disk(file: &File) -> bool {
    let handle = file.as_raw_handle();
    // SAFETY: the live handle is queried for the required buffer size first.
    unsafe {
        let length = GetFinalPathNameByHandleW(handle, null_mut(), 0, 0);
        if length == 0 {
            return false;
        }
        let mut path = vec![0; length as usize];
        let used = GetFinalPathNameByHandleW(handle, path.as_mut_ptr(), length, 0);
        used != 0
            && used < length
            && local_path(Path::new(&OsString::from_wide(&path[..used as usize])))
    }
}

unsafe fn allowed_ace(ace: *mut c_void, size: usize, user: PSID) -> bool {
    let offset = offset_of!(ACCESS_ALLOWED_ACE, SidStart);
    if size < offset + size_of::<SID>() {
        return false;
    }
    // SAFETY: the ACE belongs to the validated ACL. Check the variable-length
    // SID fits inside this ACE before calling APIs that read its subauthorities.
    unsafe {
        let sid = ace.cast::<u8>().add(offset).cast::<SID>();
        let sid_size = offset_of!(SID, SubAuthority)
            + usize::from((*sid).SubAuthorityCount) * size_of::<u32>();
        offset + sid_size <= size && IsValidSid(sid.cast()) != 0 && trusted_sid(sid.cast(), user)
    }
}

unsafe fn trusted_sid(sid: PSID, user: PSID) -> bool {
    // SAFETY: callers pass a SID from a live token or a validated security descriptor.
    unsafe {
        !sid.is_null()
            && (EqualSid(sid, user) != 0
                || IsWellKnownSid(sid, WinLocalSystemSid) != 0
                || IsWellKnownSid(sid, WinBuiltinAdministratorsSid) != 0)
    }
}

fn current_user() -> io::Result<Vec<usize>> {
    let mut raw = null_mut();
    // SAFETY: OpenProcessToken fills raw with a new owned handle on success.
    let token = unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut raw) == 0 {
            return Err(io::Error::last_os_error());
        }
        OwnedHandle::from_raw_handle(raw)
    };
    let mut size = 0;
    // SAFETY: first query requests the buffer size, then supplies aligned storage.
    unsafe {
        GetTokenInformation(token.as_raw_handle(), TokenUser, null_mut(), 0, &mut size);
        if (size as usize) < size_of::<TOKEN_USER>() {
            return Err(io::Error::last_os_error());
        }
        let mut buffer = vec![0_usize; (size as usize).div_ceil(size_of::<usize>())];
        if GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            buffer.as_mut_ptr().cast(),
            size,
            &mut size,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(buffer)
    }
}
