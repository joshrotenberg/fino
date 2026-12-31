//! A Windows directory that only the current user can access, below a parent
//! that other users may be able to write to.
//!
//! One system call creates the directory with its access control list and
//! returns the handle. A directory that starts with inherited permissions could
//! be opened before a later change, and a second call that opens it by name
//! could find another directory there.

use std::{
    ffi::{OsStr, OsString, c_void},
    fs::{self, File},
    io,
    mem::{offset_of, size_of},
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle},
    },
    path::{Path, PathBuf},
    ptr,
};

use windows_sys::{
    Wdk::{
        Foundation::OBJECT_ATTRIBUTES,
        Storage::FileSystem::{
            FILE_CREATE, FILE_DIRECTORY_FILE, FILE_OPEN_REPARSE_POINT,
            FILE_SYNCHRONOUS_IO_NONALERT, NtCreateFile,
        },
    },
    Win32::{
        Foundation::{
            ERROR_INSUFFICIENT_BUFFER, HANDLE, OBJ_CASE_INSENSITIVE, RtlNtStatusToDosError,
            UNICODE_STRING,
        },
        Security::{
            ACCESS_ALLOWED_ACE, ACL, ACL_REVISION, AddAccessAllowedAceEx, CONTAINER_INHERIT_ACE,
            DACL_SECURITY_INFORMATION, EqualSid, GetAce, GetKernelObjectSecurity, GetLengthSid,
            GetSecurityDescriptorControl, GetSecurityDescriptorDacl, GetSecurityDescriptorOwner,
            GetTokenInformation, InitializeAcl, InitializeSecurityDescriptor, OBJECT_INHERIT_ACE,
            OWNER_SECURITY_INFORMATION, PSID, SE_DACL_PROTECTED, SECURITY_DESCRIPTOR,
            SetSecurityDescriptorControl, SetSecurityDescriptorDacl, SetSecurityDescriptorOwner,
            TOKEN_USER, TokenUser,
        },
        Storage::FileSystem::{
            DELETE, FILE_ALL_ACCESS, FILE_ATTRIBUTE_NORMAL, FILE_DISPOSITION_INFO,
            FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_ID_INFO,
            FILE_LIST_DIRECTORY, FILE_NAME_OPENED, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE,
            FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_TRAVERSE, FileDispositionInfo, FileIdInfo,
            GetFileInformationByHandleEx, GetFinalPathNameByHandleW, READ_CONTROL, SYNCHRONIZE,
            SetFileInformationByHandle,
        },
        System::{
            IO::IO_STATUS_BLOCK,
            SystemServices::{ACCESS_ALLOWED_ACE_TYPE, SECURITY_DESCRIPTOR_REVISION},
        },
    },
};

/// The documented value of `GetCurrentThreadEffectiveToken`. It names the
/// impersonated user when a host impersonates one, and needs no close call.
const EFFECTIVE_TOKEN: HANDLE = -6_isize as HANDLE;

/// The inheritance flags of the one entry in the list. Files and directories
/// created below receive the same entry.
const INHERIT: u32 = OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE;

/// A directory with one inheritable entry that grants the current user full
/// access, and with inheritance from the parent turned off. Dropping it removes
/// the directory. Close every file inside first.
pub(super) struct PrivateDirectory {
    /// Open without delete sharing, so no process can rename, replace or delete
    /// the directory. Windows also refuses to rename a directory with an open
    /// handle below it, which keeps every directory above in place.
    handle: Option<File>,
    path: PathBuf,
}

impl PrivateDirectory {
    pub(super) fn create_in(parent: &Path) -> io::Result<Self> {
        Self::create_with_path_lookup(parent, final_path)
    }

    fn create_with_path_lookup(
        parent: &Path,
        lookup: impl FnOnce(&File) -> io::Result<PathBuf>,
    ) -> io::Result<Self> {
        let user = current_user()?;
        let opened = File::options()
            .access_mode(FILE_TRAVERSE)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(parent)?;
        // The builder supplies random names and retries one that exists. This
        // type does the cleanup.
        let created = tempfile::Builder::new()
            .prefix("fino-snapshot-")
            .disable_cleanup(true)
            .make_in(parent, |path| {
                let name = path.file_name().expect("generated name");
                create(&opened, name, sid(&user))
            })?;
        let named = created.path().to_owned();
        let handle = created.into_file();
        let path = match lookup(&handle) {
            Ok(path) => path,
            Err(error) => {
                let _ = remove_empty_directory(handle, &named);
                return Err(io::Error::new(
                    error.kind(),
                    format!(
                        "could not resolve the final path of snapshot directory {named:?} under TMP {parent:?}: {error}"
                    ),
                ));
            }
        };
        if let Err(error) = verify(&handle, &path, parent, sid(&user)) {
            let _ = remove_empty_directory(handle, &path);
            return Err(error);
        }
        Ok(Self {
            handle: Some(handle),
            path,
        })
    }

    /// The full path with junctions and symbolic links resolved. It has the
    /// `\\?\` prefix, so the usual path length limit does not apply.
    pub(super) fn path(&self) -> &Path {
        &self.path
    }
}

// A file system can ignore or change the requested access control list.
fn verify(handle: &File, path: &Path, parent: &Path, user: PSID) -> io::Result<()> {
    match is_private(handle, user) {
        Ok(true) => Ok(()),
        Ok(false) => Err(io::Error::other(format!(
            "snapshot directory {path:?} under TMP {parent:?} does not support private permissions"
        ))),
        Err(error) => Err(io::Error::new(
            error.kind(),
            format!(
                "could not verify private permissions for snapshot directory {path:?} under TMP {parent:?}: {error}"
            ),
        )),
    }
}

impl Drop for PrivateDirectory {
    fn drop(&mut self) {
        // Remove the files while the handle still keeps the directory in place.
        if let Ok(entries) = fs::read_dir(&self.path) {
            for entry in entries.flatten() {
                let _ = fs::remove_file(entry.path());
            }
        }
        let handle = self.handle.take().expect("open until drop");
        let _ = remove_empty_directory(handle, &self.path);
    }
}

fn open_for_cleanup(path: &Path, access: u32) -> io::Result<File> {
    File::options()
        .access_mode(access)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

fn directory_id(handle: &File) -> io::Result<(u64, [u8; 16])> {
    let mut info = FILE_ID_INFO::default();
    // SAFETY: the handle is live and the buffer is writable for FILE_ID_INFO.
    check(unsafe {
        GetFileInformationByHandleEx(
            handle.as_raw_handle(),
            FileIdInfo,
            (&raw mut info).cast(),
            size_of::<FILE_ID_INFO>() as u32,
        )
    })?;
    if info.FileId.Identifier == [0; 16] {
        return Err(io::Error::other(
            "snapshot directory has no usable file identity",
        ));
    }
    Ok((info.VolumeSerialNumber, info.FileId.Identifier))
}

fn remove_empty_directory(guard: File, path: &Path) -> io::Result<()> {
    // Keep the original object alive with a handle that permits deletion so
    // its file ID cannot be recycled after the guard closes.
    let original = open_for_cleanup(path, FILE_READ_ATTRIBUTES)?;
    if directory_id(&original)? != directory_id(&guard)? {
        return Ok(());
    }
    drop(guard);
    remove_empty_if_same(&original, path)
}

fn remove_empty_if_same(original: &File, path: &Path) -> io::Result<()> {
    let directory = open_for_cleanup(path, DELETE | FILE_READ_ATTRIBUTES)?;
    if directory_id(&directory)? != directory_id(original)? {
        return Ok(());
    }
    // Windows refuses deletion of a nonempty directory. Deleting through this
    // handle keeps the identity check and the operation on the same object.
    let disposition = FILE_DISPOSITION_INFO { DeleteFile: true };
    // SAFETY: the handle has DELETE access and the input lives through the call.
    check(unsafe {
        SetFileInformationByHandle(
            directory.as_raw_handle(),
            FileDispositionInfo,
            (&raw const disposition).cast(),
            size_of::<FILE_DISPOSITION_INFO>() as u32,
        )
    })
}

/// Create the directory `name` in `parent` and return the handle from that call.
/// It fails if the name exists, also as a junction.
fn create(parent: &File, name: &OsStr, user: PSID) -> io::Result<File> {
    let mut name: Vec<u16> = name.encode_wide().collect();
    let bytes = u16::try_from(name.len() * size_of::<u16>()).map_err(io::Error::other)?;
    let name = UNICODE_STRING {
        Length: bytes,
        MaximumLength: bytes,
        Buffer: name.as_mut_ptr(),
    };
    // SAFETY: `user` is a valid identifier. Every structure stays alive and in
    // place until NtCreateFile has returned. The kernel copies the name and the
    // descriptor, and on success the returned handle has no other owner.
    unsafe {
        // The entry structure already contains the first four identifier bytes.
        let size = size_of::<ACL>()
            + offset_of!(ACCESS_ALLOWED_ACE, SidStart)
            + GetLengthSid(user) as usize;
        let mut list = vec![0_u32; size.div_ceil(size_of::<u32>())];
        let acl = list.as_mut_ptr().cast::<ACL>();
        check(InitializeAcl(
            acl,
            (list.len() * size_of::<u32>()) as u32,
            ACL_REVISION,
        ))?;
        check(AddAccessAllowedAceEx(
            acl,
            ACL_REVISION,
            INHERIT,
            FILE_ALL_ACCESS,
            user,
        ))?;
        let mut descriptor = SECURITY_DESCRIPTOR::default();
        let security = (&raw mut descriptor).cast::<c_void>();
        check(InitializeSecurityDescriptor(
            security,
            SECURITY_DESCRIPTOR_REVISION,
        ))?;
        check(SetSecurityDescriptorOwner(security, user, 0))?;
        check(SetSecurityDescriptorDacl(security, 1, acl, 0))?;
        check(SetSecurityDescriptorControl(
            security,
            SE_DACL_PROTECTED,
            SE_DACL_PROTECTED,
        ))?;

        let attributes = OBJECT_ATTRIBUTES {
            Length: size_of::<OBJECT_ATTRIBUTES>() as u32,
            RootDirectory: parent.as_raw_handle(),
            ObjectName: &name,
            Attributes: OBJ_CASE_INSENSITIVE,
            SecurityDescriptor: &descriptor,
            SecurityQualityOfService: ptr::null(),
        };
        let mut handle = ptr::null_mut();
        let mut status_block = IO_STATUS_BLOCK::default();
        let status = NtCreateFile(
            &mut handle,
            // Windows applies share modes only to handles with data access.
            FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES | READ_CONTROL | SYNCHRONIZE,
            &attributes,
            &mut status_block,
            ptr::null(),
            FILE_ATTRIBUTE_NORMAL,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            FILE_CREATE,
            FILE_DIRECTORY_FILE | FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT,
            ptr::null(),
            0,
        );
        if status < 0 {
            return Err(io::Error::from_raw_os_error(
                RtlNtStatusToDosError(status) as i32
            ));
        }
        Ok(File::from_raw_handle(handle))
    }
}

/// Whether the opened directory belongs to `user`, takes no permissions from its
/// parent, and has exactly the one entry that `create` asks for.
fn is_private(directory: &File, user: PSID) -> io::Result<bool> {
    let descriptor = query(|buffer, size, needed| {
        // SAFETY: the handle has READ_CONTROL and the buffer `size` writable bytes.
        unsafe {
            GetKernelObjectSecurity(
                directory.as_raw_handle(),
                OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                buffer,
                size,
                needed,
            )
        }
    })?;
    let security = descriptor.as_ptr().cast_mut().cast::<c_void>();
    let (mut control, mut revision) = (0, 0);
    let (mut owner, mut acl) = (ptr::null_mut(), ptr::null_mut::<ACL>());
    let (mut present, mut defaulted) = (0, 0);
    // SAFETY: the query returned a valid self-relative descriptor. The owner,
    // the list and its entry point into it, and no call writes to it. The entry
    // is read as an allow entry only after its type says that it is one.
    unsafe {
        check(GetSecurityDescriptorControl(
            security,
            &mut control,
            &mut revision,
        ))?;
        check(GetSecurityDescriptorOwner(
            security,
            &mut owner,
            &mut defaulted,
        ))?;
        check(GetSecurityDescriptorDacl(
            security,
            &mut present,
            &mut acl,
            &mut defaulted,
        ))?;
        // A missing or null list grants everyone full access.
        if control & SE_DACL_PROTECTED == 0
            || owner.is_null()
            || EqualSid(owner, user) == 0
            || present == 0
            || acl.is_null()
            || (*acl).AceCount != 1
        {
            return Ok(false);
        }
        let mut entry = ptr::null_mut();
        check(GetAce(acl, 0, &mut entry))?;
        let entry = entry.cast::<ACCESS_ALLOWED_ACE>();
        Ok(
            u32::from((*entry).Header.AceType) == ACCESS_ALLOWED_ACE_TYPE
                && u32::from((*entry).Header.AceFlags) == INHERIT
                && (*entry).Mask == FILE_ALL_ACCESS
                && EqualSid((&raw mut (*entry).SidStart).cast(), user) != 0,
        )
    }
}

/// The path of the opened directory itself, however its parent was named.
fn final_path(directory: &File) -> io::Result<PathBuf> {
    let mut buffer = vec![0_u16; 512];
    loop {
        // SAFETY: the buffer has the given number of writable units.
        let length = unsafe {
            GetFinalPathNameByHandleW(
                directory.as_raw_handle(),
                buffer.as_mut_ptr(),
                buffer.len() as u32,
                // The normalized name can need list access to the parents.
                FILE_NAME_OPENED,
            )
        } as usize;
        if length == 0 {
            return Err(io::Error::last_os_error());
        }
        if length < buffer.len() {
            return Ok(OsString::from_wide(&buffer[..length]).into());
        }
        // The call returned the size it needs.
        buffer.resize(length + 1, 0);
    }
}

/// A `TOKEN_USER` for the user this thread acts as.
fn current_user() -> io::Result<Vec<u64>> {
    query(|buffer, size, needed| {
        // SAFETY: the buffer has `size` writable bytes.
        unsafe { GetTokenInformation(EFFECTIVE_TOKEN, TokenUser, buffer, size, needed) }
    })
}

/// The identifier inside the buffer from `current_user`. It is valid as long as
/// the buffer.
fn sid(user: &[u64]) -> PSID {
    assert!(size_of_val(user) >= size_of::<TOKEN_USER>());
    // SAFETY: the buffer is large enough and aligned, and every bit pattern is a
    // valid TOKEN_USER. This reads the pointer and does not follow it.
    unsafe { (*user.as_ptr().cast::<TOKEN_USER>()).User.Sid }
}

/// Run a sized Windows query twice: for the size, then for the data. The buffer
/// is aligned for the pointers in the returned structures.
fn query(read: impl Fn(*mut c_void, u32, *mut u32) -> i32) -> io::Result<Vec<u64>> {
    let mut needed = 0;
    if read(ptr::null_mut(), 0, &mut needed) == 0 {
        let error = io::Error::last_os_error();
        if error.raw_os_error() != Some(ERROR_INSUFFICIENT_BUFFER as i32) {
            return Err(error);
        }
    }
    let mut buffer = vec![0_u64; (needed as usize).div_ceil(size_of::<u64>())];
    check(read(buffer.as_mut_ptr().cast(), needed, &mut needed))?;
    Ok(buffer)
}

fn check(succeeded: i32) -> io::Result<()> {
    if succeeded == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    type Failure = Box<dyn std::error::Error>;

    fn run(command: &mut Command) -> Result<(), Failure> {
        let output = command.output()?;
        if !output.status.success() {
            return Err(format!("{command:?}: {output:?}").into());
        }
        Ok(())
    }

    fn open(path: &Path) -> io::Result<File> {
        use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
        File::options()
            .access_mode(READ_CONTROL)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)
    }

    #[test]
    fn only_the_requested_access_control_list_is_private() -> Result<(), Failure> {
        let parent = tempfile::tempdir()?;
        let user = current_user()?;
        // Each change leaves the owner alone. All but the last also leave the
        // list protected, so only the entries differ.
        for change in [
            &["/grant", "*S-1-1-0:(OI)(CI)F"][..],
            &["/grant", "*S-1-1-0:R"],
            &["/deny", "*S-1-1-0:(WD)"],
            &["/inheritance:e"],
        ] {
            let directory = PrivateDirectory::create_in(parent.path())?;
            let handle = directory.handle.as_ref().expect("open");
            assert!(is_private(handle, sid(&user))?);
            // The ordinary path form, which icacls accepts.
            let path = parent
                .path()
                .join(directory.path().file_name().expect("directory name"));
            run(Command::new("icacls").arg(&path).args(change))?;
            assert!(!is_private(handle, sid(&user))?, "{change:?}");
            let error = verify(handle, directory.path(), parent.path(), sid(&user)).unwrap_err();
            let message = error.to_string();
            assert!(
                message.contains(&format!("TMP {:?}", parent.path())),
                "{message}"
            );
            assert!(
                message.contains(&format!("{:?}", directory.path())),
                "{message}"
            );
        }
        let plain = parent.path().join("plain");
        fs::create_dir(&plain)?;
        assert!(!is_private(&open(&plain)?, sid(&user))?);
        Ok(())
    }

    #[test]
    fn a_failed_final_path_lookup_removes_the_empty_directory() -> Result<(), Failure> {
        let parent = tempfile::tempdir()?;
        let result = PrivateDirectory::create_with_path_lookup(parent.path(), |_| {
            let entry = fs::read_dir(parent.path())?
                .next()
                .expect("snapshot entry")?;
            assert!(
                fs::remove_dir(entry.path()).is_err(),
                "the creation handle is still open"
            );
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "injected lookup failure",
            ))
        });
        let error = result.err().expect("final path lookup failed");
        assert_eq!(error.kind(), io::ErrorKind::Unsupported);
        let message = error.to_string();
        assert!(
            message.contains("final path") && message.contains("injected lookup failure"),
            "{message}"
        );
        assert!(
            message.contains(&format!("TMP {:?}", parent.path())),
            "{message}"
        );
        assert!(message.contains("fino-snapshot-"), "{message}");
        assert_eq!(fs::read_dir(parent.path())?.count(), 0);
        Ok(())
    }

    #[test]
    fn empty_cleanup_refuses_a_replacement_and_a_nonempty_original() -> Result<(), Failure> {
        let parent = tempfile::tempdir()?;
        let original_path = parent.path().join("original");
        let replacement_path = parent.path().join("replacement");
        fs::create_dir(&original_path)?;
        fs::create_dir(&replacement_path)?;
        let original = open_for_cleanup(&original_path, FILE_READ_ATTRIBUTES)?;

        remove_empty_if_same(&original, &replacement_path)?;
        assert!(replacement_path.is_dir());
        fs::write(replacement_path.join("keep"), b"replacement")?;
        remove_empty_if_same(&original, &replacement_path)?;
        assert_eq!(fs::read(replacement_path.join("keep"))?, b"replacement");

        fs::write(original_path.join("keep"), b"original")?;
        assert!(remove_empty_if_same(&original, &original_path).is_err());
        assert_eq!(fs::read(original_path.join("keep"))?, b"original");
        fs::remove_file(original_path.join("keep"))?;
        remove_empty_if_same(&original, &original_path)?;
        drop(original);
        assert!(!original_path.exists());
        Ok(())
    }

    #[test]
    fn an_existing_name_is_never_used() -> Result<(), Failure> {
        let parent = tempfile::tempdir()?;
        let user = current_user()?;
        let target = parent.path().join("target");
        fs::create_dir(&target)?;
        run(Command::new("cmd")
            .args(["/D", "/C", "mklink", "/J"])
            .arg(parent.path().join("junction"))
            .arg(&target))?;
        // A junction whose target is missing must not create that target.
        fs::remove_dir(&target)?;
        fs::create_dir(parent.path().join("directory"))?;
        let opened = File::options()
            .access_mode(FILE_TRAVERSE)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(parent.path())?;
        for name in ["junction", "directory"] {
            let error = create(&opened, OsStr::new(name), sid(&user)).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::AlreadyExists, "{name}");
        }
        assert!(!target.exists());
        assert!(!is_private(
            &open(&parent.path().join("junction"))?,
            sid(&user)
        )?);
        Ok(())
    }

    #[test]
    fn the_path_does_not_go_through_a_junction() -> Result<(), Failure> {
        let root = tempfile::tempdir()?;
        let target = root.path().join("target");
        let junction = root.path().join("junction");
        fs::create_dir(&target)?;
        run(Command::new("cmd")
            .args(["/D", "/C", "mklink", "/J"])
            .arg(&junction)
            .arg(&target))?;
        let directory = PrivateDirectory::create_in(&junction)?;
        // Without the junction, the path still names the same directory.
        fs::remove_dir(&junction)?;
        fs::write(directory.path().join("file"), "")?;
        assert_eq!(fs::read_dir(&target)?.count(), 1);
        drop(directory);
        assert_eq!(fs::read_dir(&target)?.count(), 0);
        Ok(())
    }
}
