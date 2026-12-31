//! Who may access a file: the only code here that talks to the security
//! interface of Windows.
#![allow(unsafe_code)]

use std::{
    ffi::c_void,
    fs::File,
    io,
    mem::{offset_of, size_of, size_of_val},
    os::windows::io::AsRawHandle,
    path::Path,
    ptr,
};

use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree},
        Security::{
            ACCESS_ALLOWED_ACE, ACE_HEADER, ACL,
            Authorization::{
                ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
                GetSecurityInfo, SDDL_REVISION_1, SE_FILE_OBJECT, SetSecurityInfo,
            },
            DACL_SECURITY_INFORMATION, GetAce, GetSecurityDescriptorDacl, GetTokenInformation,
            OWNER_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR,
            PSID, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser,
        },
        Storage::FileSystem::{CreateDirectoryW, REPLACE_FILE_FLAGS, ReplaceFileW},
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    },
    core::{BOOL, HSTRING, PCWSTR, PWSTR},
};

const SYSTEM: &str = "S-1-5-18";
const ADMINISTRATORS: &str = "S-1-5-32-544";
/// Stand for whoever owns the file.
const CREATOR_OWNER: &str = "S-1-3-0";
const OWNER_RIGHTS: &str = "S-1-3-4";
/// `ACCESS_ALLOWED_ACE_TYPE`, and the types that deny, which give nothing.
const ALLOWED: u8 = 0;
const DENYING: [u8; 4] = [1, 6, 10, 12];

/// Memory that Windows allocated and the caller has to free.
struct Local(*mut c_void);

impl Drop for Local {
    fn drop(&mut self) {
        // SAFETY: made only from pointers that `LocalFree` is documented to
        // free, and freed once.
        unsafe { LocalFree(Some(HLOCAL(self.0))) };
    }
}

/// The security identifier of the user that this process runs as.
pub fn current_user() -> io::Result<String> {
    struct Token(HANDLE);
    impl Drop for Token {
        fn drop(&mut self) {
            // SAFETY: opened below and closed once.
            let _ = unsafe { CloseHandle(self.0) };
        }
    }

    let mut token = HANDLE::default();
    // SAFETY: the pseudo handle needs no closing, and `token` receives the
    // result.
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }?;
    let token = Token(token);

    // Aligned for the structure, with room for the longest identifier after it.
    let mut buffer = [0_u64; 16];
    let mut used = 0;
    // SAFETY: the size is that of the buffer, which holds a `TOKEN_USER` and
    // the identifier that it points to once the call succeeds.
    unsafe {
        GetTokenInformation(
            token.0,
            TokenUser,
            Some(buffer.as_mut_ptr().cast()),
            size_of_val(&buffer) as u32,
            &mut used,
        )?;
        sid_text((*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid)
    }
}

/// # Safety
/// `sid` must point to a valid security identifier.
unsafe fn sid_text(sid: PSID) -> io::Result<String> {
    let mut text = PWSTR::null();
    // SAFETY: the caller vouches for `sid`; on success `text` is a terminated
    // string that has to be freed.
    unsafe {
        ConvertSidToStringSidW(sid, &mut text)?;
        let _free = Local(text.0.cast());
        text.to_string().map_err(io::Error::other)
    }
}

/// The access that Crontray gives: everything to one user and to the system,
/// and nothing to anyone else, whatever the directory above says.
struct Private(Local);

impl Private {
    fn new(user: &str) -> io::Result<Self> {
        // The flags pass the access on to what is created inside, and mean
        // nothing on a file.
        let text = format!("D:P(A;OICI;FA;;;{user})(A;OICI;FA;;;SY)");
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        // SAFETY: the text is terminated, and `descriptor` receives memory that
        // has to be freed.
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                &HSTRING::from(text),
                SDDL_REVISION_1,
                &mut descriptor,
                None,
            )
        }?;

        Ok(Self(Local(descriptor.0)))
    }

    fn list(&self) -> io::Result<*const ACL> {
        let (mut present, mut defaulted) = (BOOL::default(), BOOL::default());
        let mut list = ptr::null_mut();
        // SAFETY: the descriptor is valid for as long as `self`, and so is the
        // list inside it.
        unsafe {
            GetSecurityDescriptorDacl(
                PSECURITY_DESCRIPTOR(self.0.0),
                &mut present,
                &mut list,
                &mut defaulted,
            )
        }?;

        Ok(list)
    }
}

/// Creates a directory that only `user` and the system can access.
pub fn create_private_dir(path: &Path, user: &str) -> io::Result<()> {
    let private = Private::new(user)?;
    let attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: private.0.0,
        bInheritHandle: false.into(),
    };
    // SAFETY: the path is terminated, and the descriptor outlives the call.
    unsafe { CreateDirectoryW(&HSTRING::from(path), Some(&attributes)) }?;

    Ok(())
}

/// Takes the access to `file` away from everyone but `user` and the system.
pub fn make_private(file: &File, user: &str) -> io::Result<()> {
    let private = Private::new(user)?;
    let list = private.list()?;
    // SAFETY: the handle is open for as long as `file`, and the list is valid
    // for as long as `private`.
    let result = unsafe {
        SetSecurityInfo(
            HANDLE(file.as_raw_handle()),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            None,
            None,
            Some(list),
            None,
        )
    };

    Ok(result.ok()?)
}

/// Who a file belongs to and who else can access it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Access {
    /// It is the user's. Files that an elevated process of the user made
    /// belong to the administrators, who can access everything anyway.
    pub own: bool,
    /// Someone else than the user, the system and administrators has access.
    pub broad: bool,
}

/// What `file` allows, as seen by `user`.
pub fn access(file: &File, user: &str) -> io::Result<Access> {
    let mut owner = PSID::default();
    let mut list: *mut ACL = ptr::null_mut();
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    // SAFETY: the handle is open for as long as `file`, and each pointer
    // receives a value.
    let result = unsafe {
        GetSecurityInfo(
            HANDLE(file.as_raw_handle()),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            Some(&mut owner),
            None,
            Some(&mut list),
            None,
            Some(&mut descriptor),
        )
    };
    result.ok()?;
    let _free = Local(descriptor.0);

    // SAFETY: the owner and the list are inside of the descriptor, which is
    // freed at the end of this function.
    unsafe {
        let owner = sid_text(owner)?;
        Ok(Access {
            own: [user, ADMINISTRATORS].contains(&owner.as_str()),
            broad: is_broad(list, user)?,
        })
    }
}

/// # Safety
/// `list` must be null or point to a valid list.
unsafe fn is_broad(list: *const ACL, user: &str) -> io::Result<bool> {
    // SAFETY: the caller vouches for a pointer that is not null.
    let Some(header) = (unsafe { list.as_ref() }) else {
        // Without a list, everyone has access.
        return Ok(true);
    };

    for index in 0..u32::from(header.AceCount) {
        let mut entry = ptr::null_mut();
        // SAFETY: the index is below the count. Every entry starts with a
        // header, and one of this type goes on with a mask and the identifier.
        let who = unsafe {
            GetAce(list, index, &mut entry)?;
            let kind = (*entry.cast::<ACE_HEADER>()).AceType;
            if DENYING.contains(&kind) {
                continue;
            }
            // The other types that allow something are not used on files.
            if kind != ALLOWED {
                return Ok(true);
            }
            sid_text(PSID(
                entry.byte_add(offset_of!(ACCESS_ALLOWED_ACE, SidStart)),
            ))?
        };
        let expected = [user, SYSTEM, ADMINISTRATORS, CREATOR_OWNER, OWNER_RIGHTS];
        if !expected.contains(&who.as_str()) {
            return Ok(true);
        }
    }

    Ok(false)
}

/// Puts the file `new` in the place of `old` in one step, with the access that
/// `old` gave.
pub fn replace_file(old: &Path, new: &Path) -> io::Result<()> {
    // SAFETY: both paths are terminated and outlive the call.
    unsafe {
        ReplaceFileW(
            &HSTRING::from(old),
            &HSTRING::from(new),
            PCWSTR::null(),
            REPLACE_FILE_FLAGS(0),
            None,
            None,
        )
    }?;

    Ok(())
}
