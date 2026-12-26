//! The native security-descriptor boundary of the Windows private-directory primitives
//! (MEDULLA-CONTRACT-R070.11). Every call into the Win32 security API sits in one of the
//! functions below, each behind its own listed `allow(unsafe_code)` and a SAFETY note; the
//! rest of the crate stays safe code.
//!
//! * A private directory is created with its security descriptor already set
//!   (`CreateDirectoryW` with `SECURITY_ATTRIBUTES`), so it is never open to anyone else,
//!   not even for an instant.
//! * An existing file or directory is restricted with `SetSecurityInfo` on a handle opened
//!   for `WRITE_DAC`, and checked with `GetSecurityInfo` on the handle that is used, so
//!   the check and the use cannot name different files.
//! * The DACL granted is protected (no inherited entry) and allows full control only to
//!   the current user, SYSTEM and Administrators.

use std::ffi::c_void;
use std::fs::{File, OpenOptions};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{LocalFree, ERROR_SUCCESS, HANDLE};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
    ConvertStringSidToSidW, GetSecurityInfo, SetSecurityInfo, SDDL_REVISION_1, SE_FILE_OBJECT,
};
use windows_sys::Win32::Security::{
    AclSizeInformation, EqualSid, GetAce, GetAclInformation, GetLengthSid,
    GetSecurityDescriptorDacl, GetTokenInformation, TokenUser, ACCESS_ALLOWED_ACE, ACE_HEADER, ACL,
    ACL_SIZE_INFORMATION, DACL_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION,
    SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
};
use windows_sys::Win32::Storage::FileSystem::{CreateDirectoryW, READ_CONTROL, WRITE_DAC};
use windows_sys::Win32::System::SystemServices::ACCESS_ALLOWED_ACE_TYPE;
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

const SHARE_ALL: u32 = 0x7;
const BACKUP_SEMANTICS_AND_OPEN_REPARSE_POINT: u32 = 0x0200_0000 | 0x0020_0000;
const SID_SYSTEM: &str = "S-1-5-18";
const SID_ADMINISTRATORS: &str = "S-1-5-32-544";
const SID_CREATOR_OWNER: &str = "S-1-3-0";

fn unavailable(what: &str, code: u32) -> String {
    format!(
        "{}: {what} failed with Win32 error {code}",
        medulla_method_contract::contract::ServerErrorCode::DirectStateAclUnavailable.as_str()
    )
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn wide_path(path: &Path) -> Vec<u16> {
    path.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

/// A block the system allocated with `LocalAlloc`, freed when it goes out of scope.
struct LocalBlock(*mut c_void);

impl Drop for LocalBlock {
    // SAFETY: the pointer came from a Win32 call that allocates with `LocalAlloc`, is owned
    // by this value alone and is freed once; `LocalFree(null)` is a no-op.
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { LocalFree(self.0) };
        }
    }
}

/// The SID of the user this process runs as, as bytes.
#[allow(unsafe_code)]
fn current_user_sid() -> Result<Vec<u8>, String> {
    let mut raw: HANDLE = null_mut();
    // SAFETY: `GetCurrentProcess` returns a pseudo handle that needs no close; `raw` is a
    // valid out pointer. On success the token handle is owned by the `OwnedHandle` below.
    let token = unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut raw) == 0 {
            return Err(unavailable(
                "open the process token",
                std::io::Error::last_os_error().raw_os_error().unwrap_or(0) as u32,
            ));
        }
        OwnedHandle::from_raw_handle(raw)
    };
    let mut length = 0u32;
    // SAFETY: a size query with a null buffer; `length` is a valid out pointer.
    unsafe { GetTokenInformation(token.as_raw_handle(), TokenUser, null_mut(), 0, &mut length) };
    // A u64 buffer keeps the TOKEN_USER structure (which holds a pointer) aligned.
    let mut buffer = vec![0u64; (length as usize).div_ceil(8).max(1)];
    // SAFETY: `buffer` holds at least `length` bytes; the structure it receives is read
    // only while `buffer` lives, and the SID it points to lies inside `buffer`.
    unsafe {
        if GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            buffer.as_mut_ptr().cast(),
            length,
            &mut length,
        ) == 0
        {
            return Err(unavailable(
                "read the process user",
                std::io::Error::last_os_error().raw_os_error().unwrap_or(0) as u32,
            ));
        }
        let user = &*(buffer.as_ptr().cast::<TOKEN_USER>());
        let size = GetLengthSid(user.User.Sid) as usize;
        Ok(std::slice::from_raw_parts(user.User.Sid.cast::<u8>(), size).to_vec())
    }
}

/// The text form of a SID.
#[allow(unsafe_code)]
fn sid_to_string(sid: &[u8]) -> Result<String, String> {
    let mut text: *mut u16 = null_mut();
    // SAFETY: `sid` is a complete SID obtained from the system; `text` is a valid out
    // pointer, and the string it receives is copied out and freed by `LocalBlock`.
    unsafe {
        if ConvertSidToStringSidW(sid.as_ptr().cast_mut().cast(), &mut text) == 0 {
            return Err(unavailable(
                "write a SID as text",
                std::io::Error::last_os_error().raw_os_error().unwrap_or(0) as u32,
            ));
        }
        let _free = LocalBlock(text.cast());
        let mut length = 0;
        while *text.add(length) != 0 {
            length += 1;
        }
        Ok(String::from_utf16_lossy(std::slice::from_raw_parts(
            text, length,
        )))
    }
}

/// A SID from its text form, as bytes.
#[allow(unsafe_code)]
fn sid_from_string(text: &str) -> Result<Vec<u8>, String> {
    let wide = wide(text);
    let mut sid: *mut c_void = null_mut();
    // SAFETY: `wide` is a null terminated string; the SID received is copied out and freed
    // by `LocalBlock`.
    unsafe {
        if ConvertStringSidToSidW(wide.as_ptr(), &mut sid) == 0 {
            return Err(unavailable(
                "read a SID from text",
                std::io::Error::last_os_error().raw_os_error().unwrap_or(0) as u32,
            ));
        }
        let _free = LocalBlock(sid);
        let size = GetLengthSid(sid) as usize;
        Ok(std::slice::from_raw_parts(sid.cast::<u8>(), size).to_vec())
    }
}

/// The security descriptor of a private directory: a protected DACL that grants full
/// control to the current user, SYSTEM and Administrators and inherits nothing.
#[allow(unsafe_code)]
fn owner_descriptor() -> Result<LocalBlock, String> {
    let user = sid_to_string(&current_user_sid()?)?;
    let sddl = wide(&format!(
        "D:PAI(A;OICI;FA;;;{user})(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)"
    ));
    let mut descriptor: *mut c_void = null_mut();
    // SAFETY: `sddl` is a null terminated string; the descriptor received is owned by the
    // returned `LocalBlock`.
    let converted = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            null_mut(),
        )
    };
    if converted == 0 {
        return Err(unavailable(
            "build the owner-only descriptor",
            std::io::Error::last_os_error().raw_os_error().unwrap_or(0) as u32,
        ));
    }
    Ok(LocalBlock(descriptor))
}

/// Create a directory whose security descriptor is the owner-only one from the first
/// instant, so it is never open to another principal.
#[allow(unsafe_code)]
pub(crate) fn create_private_directory(path: &Path) -> std::io::Result<()> {
    let descriptor = owner_descriptor().map_err(std::io::Error::other)?;
    let attributes = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor.0,
        bInheritHandle: 0,
    };
    let path = wide_path(path);
    // SAFETY: `path` is null terminated and `attributes` points at a live descriptor for
    // the duration of the call.
    if unsafe { CreateDirectoryW(path.as_ptr(), &attributes) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

/// Replace the DACL of an open file or directory with the owner-only one.
#[allow(unsafe_code)]
pub(crate) fn set_dacl(file: &File) -> Result<(), String> {
    let descriptor = owner_descriptor()?;
    let mut present = 0;
    let mut defaulted = 0;
    let mut dacl: *mut ACL = null_mut();
    // SAFETY: the descriptor lives until the end of the function; the DACL pointer it
    // yields points into it, and `SetSecurityInfo` copies it before returning.
    unsafe {
        if GetSecurityDescriptorDacl(descriptor.0, &mut present, &mut dacl, &mut defaulted) == 0
            || present == 0
        {
            return Err(unavailable("read the owner-only DACL", 0));
        }
        let code = SetSecurityInfo(
            file.as_raw_handle(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            dacl,
            null(),
        );
        if code != ERROR_SUCCESS {
            return Err(unavailable("set the DACL", code));
        }
    }
    Ok(())
}

/// Restrict an existing file or directory to its owner.
pub(crate) fn restrict_path(path: &Path) -> Result<(), String> {
    let handle = OpenOptions::new()
        .access_mode(WRITE_DAC | READ_CONTROL)
        .share_mode(SHARE_ALL)
        .custom_flags(BACKUP_SEMANTICS_AND_OPEN_REPARSE_POINT)
        .open(path)
        .map_err(|error| {
            unavailable(
                "open for WRITE_DAC",
                error.raw_os_error().unwrap_or(0) as u32,
            )
        })?;
    set_dacl(&handle)
}

/// The trustees (as SID bytes) and rights of every access-allowed entry in the DACL of an open file,
/// or an error when the DACL is missing (which grants everyone access) or holds an
/// allow-entry kind this check does not understand.
#[allow(unsafe_code)]
fn dacl_trustees(file: &File) -> Result<Vec<(Vec<u8>, u32)>, String> {
    let mut dacl: *mut ACL = null_mut();
    let mut descriptor: *mut c_void = null_mut();
    // SAFETY: the handle is open for READ_CONTROL; the out pointers are valid, and the
    // descriptor received is freed by `LocalBlock` after every pointer into it is dropped.
    unsafe {
        let code = GetSecurityInfo(
            file.as_raw_handle(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            &mut dacl,
            null_mut(),
            &mut descriptor,
        );
        let _free = LocalBlock(descriptor);
        if code != ERROR_SUCCESS {
            return Err(unavailable("read the DACL", code));
        }
        if dacl.is_null() {
            return Err("the object has no DACL, which grants every principal access".to_string());
        }
        let mut size = ACL_SIZE_INFORMATION {
            AceCount: 0,
            AclBytesInUse: 0,
            AclBytesFree: 0,
        };
        if GetAclInformation(
            dacl,
            (&mut size as *mut ACL_SIZE_INFORMATION).cast(),
            std::mem::size_of::<ACL_SIZE_INFORMATION>() as u32,
            AclSizeInformation,
        ) == 0
        {
            return Err(unavailable("read the DACL size", 0));
        }
        let mut trustees = Vec::new();
        for index in 0..size.AceCount {
            let mut entry: *mut c_void = null_mut();
            if GetAce(dacl, index, &mut entry) == 0 {
                return Err(unavailable("read a DACL entry", 0));
            }
            let kind = (*(entry as *const ACE_HEADER)).AceType;
            match u32::from(kind) {
                ACCESS_ALLOWED_ACE_TYPE => {
                    let sid = entry
                        .cast::<u8>()
                        .add(std::mem::offset_of!(ACCESS_ALLOWED_ACE, SidStart))
                        .cast::<c_void>();
                    let length = GetLengthSid(sid) as usize;
                    let rights = (*(entry as *const ACCESS_ALLOWED_ACE)).Mask;
                    trustees.push((
                        std::slice::from_raw_parts(sid.cast::<u8>(), length).to_vec(),
                        rights,
                    ));
                }
                // Deny, audit and alarm entries grant nothing.
                1 | 2 | 3 | 6 | 7 | 8 | 10 | 12 | 13 | 14 | 15 => {}
                other => {
                    return Err(format!(
                        "the DACL holds an allow entry of kind {other} that this check does not read"
                    ));
                }
            }
        }
        Ok(trustees)
    }
}

/// Whether two SIDs are equal.
#[allow(unsafe_code)]
fn same_sid(first: &[u8], second: &[u8]) -> bool {
    // SAFETY: both slices are complete SIDs obtained from the system.
    unsafe {
        EqualSid(
            first.as_ptr().cast_mut().cast(),
            second.as_ptr().cast_mut().cast(),
        ) != 0
    }
}

fn trusted_sids() -> Result<Vec<Vec<u8>>, String> {
    let mut allowed = vec![current_user_sid()?];
    for well_known in [SID_SYSTEM, SID_ADMINISTRATORS, SID_CREATOR_OWNER] {
        allowed.push(sid_from_string(well_known)?);
    }
    Ok(allowed)
}

/// Fail unless the DACL of the open file grants access only to the current user, SYSTEM,
/// Administrators and CREATOR OWNER.
pub(crate) fn require_private(file: &File) -> Result<(), String> {
    let allowed = trusted_sids()?;
    for (trustee, _) in dacl_trustees(file)? {
        if !allowed.iter().any(|sid| same_sid(sid, &trustee)) {
            let name = sid_to_string(&trustee).unwrap_or_else(|_| "an unreadable SID".into());
            return Err(format!(
                "direct-state staging root grants access to {name}; it must be private to its owner"
            ));
        }
    }
    Ok(())
}

/// Every right that lets a principal change a file or directory, or what is in it.
const WRITE_RIGHTS: u32 = 0x0000_0002 // write data, add file
    | 0x0000_0004 // append data, add subdirectory
    | 0x0000_0010 // write extended attributes
    | 0x0000_0040 // delete child
    | 0x0000_0100 // write attributes
    | 0x0001_0000 // delete
    | 0x0004_0000 // write DACL
    | 0x0008_0000 // write owner
    | 0x4000_0000 // generic write
    | 0x1000_0000; // generic all

/// The Windows counterpart of "not writable by group or other": fail when the DACL grants a
/// right that changes the object to anyone but the current user, SYSTEM, Administrators and
/// CREATOR OWNER. Read access by others is allowed, as on Unix.
pub(crate) fn require_not_writable_by_others(file: &File) -> Result<(), String> {
    let allowed = trusted_sids()?;
    for (trustee, rights) in dacl_trustees(file)? {
        if rights & WRITE_RIGHTS != 0 && !allowed.iter().any(|sid| same_sid(sid, &trustee)) {
            let name = sid_to_string(&trustee).unwrap_or_else(|_| "an unreadable SID".into());
            return Err(format!("{name} may change this object"));
        }
    }
    Ok(())
}
