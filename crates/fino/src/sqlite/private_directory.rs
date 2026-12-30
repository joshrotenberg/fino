//! A Windows directory that only the current user can access.
//!
//! The access control list is part of the create call. A directory that starts
//! with inherited permissions could be opened by another user before a later
//! change, and that open handle would keep its access.

use std::{
    ffi::c_void,
    fs::File,
    io,
    mem::size_of,
    os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle},
    path::Path,
    ptr,
};

use windows_sys::Win32::{
    Foundation::{ERROR_INSUFFICIENT_BUFFER, HANDLE},
    Security::{
        ACCESS_ALLOWED_ACE, ACL, ACL_REVISION, AddAccessAllowedAceEx, CONTAINER_INHERIT_ACE,
        DACL_SECURITY_INFORMATION, EqualSid, GetKernelObjectSecurity, GetLengthSid,
        GetSecurityDescriptorControl, GetSecurityDescriptorOwner, GetTokenInformation,
        InitializeAcl, InitializeSecurityDescriptor, OBJECT_INHERIT_ACE,
        OWNER_SECURITY_INFORMATION, PSID, SE_DACL_PROTECTED, SECURITY_ATTRIBUTES,
        SECURITY_DESCRIPTOR, SetSecurityDescriptorControl, SetSecurityDescriptorDacl,
        SetSecurityDescriptorOwner, TOKEN_USER, TokenUser,
    },
    Storage::FileSystem::{
        CreateDirectoryW, FILE_ALL_ACCESS, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_LIST_DIRECTORY, FILE_SHARE_READ, FILE_SHARE_WRITE,
        READ_CONTROL,
    },
    System::SystemServices::SECURITY_DESCRIPTOR_REVISION,
};

/// The documented value of `GetCurrentThreadEffectiveToken`. It names the
/// impersonated user when a host impersonates one, and needs no close call.
const EFFECTIVE_TOKEN: HANDLE = -6_isize as HANDLE;

/// Create `path` with one inheritable entry that grants the current user full
/// access, and with inheritance from the parent turned off. The returned handle
/// stops other processes from renaming or deleting the directory. Drop it before
/// removing the directory.
pub(super) fn create(path: &Path) -> io::Result<File> {
    let user = query(|buffer, size, needed| {
        // SAFETY: the buffer has `size` writable bytes.
        unsafe { GetTokenInformation(EFFECTIVE_TOKEN, TokenUser, buffer, size, needed) }
    })?;
    // SAFETY: a successful TokenUser query starts with a TOKEN_USER, and its
    // identifier points into the same live, aligned buffer.
    let sid = unsafe { (*user.as_ptr().cast::<TOKEN_USER>()).User.Sid };
    create_for(path, sid)?;

    let directory = File::options()
        // Windows applies share modes only to handles with data access.
        .access_mode(FILE_LIST_DIRECTORY | READ_CONTROL)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    // A file system without access control lists ignores the requested one.
    if !is_private(&directory, sid)? {
        return Err(io::Error::other(
            "the temporary directory does not support private permissions",
        ));
    }
    Ok(directory)
}

fn create_for(path: &Path, sid: PSID) -> io::Result<()> {
    let name: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: `sid` is a valid identifier. Every structure stays alive and in
    // place until CreateDirectoryW has copied the descriptor.
    unsafe {
        // The entry structure already contains the first four identifier bytes.
        let size = size_of::<ACL>() + size_of::<ACCESS_ALLOWED_ACE>() - size_of::<u32>()
            + GetLengthSid(sid) as usize;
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
            OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE,
            FILE_ALL_ACCESS,
            sid,
        ))?;
        let mut descriptor = SECURITY_DESCRIPTOR::default();
        let security = (&raw mut descriptor).cast::<c_void>();
        check(InitializeSecurityDescriptor(
            security,
            SECURITY_DESCRIPTOR_REVISION,
        ))?;
        check(SetSecurityDescriptorOwner(security, sid, 0))?;
        check(SetSecurityDescriptorDacl(security, 1, acl, 0))?;
        check(SetSecurityDescriptorControl(
            security,
            SE_DACL_PROTECTED,
            SE_DACL_PROTECTED,
        ))?;
        let attributes = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: security,
            bInheritHandle: 0,
        };
        check(CreateDirectoryW(name.as_ptr(), &attributes))
    }
}

/// Whether the opened directory has the requested owner and takes no
/// permissions from its parent.
fn is_private(directory: &File, sid: PSID) -> io::Result<bool> {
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
    let (mut owner, mut defaulted) = (ptr::null_mut(), 0);
    // SAFETY: the query returned a valid self-relative descriptor, and the
    // owner points into it. Neither call writes to the descriptor.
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
        Ok(control & SE_DACL_PROTECTED != 0 && !owner.is_null() && EqualSid(owner, sid) != 0)
    }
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
