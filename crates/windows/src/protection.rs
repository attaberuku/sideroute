//! Users can create directories in ProgramData. Never adopt an untrusted
//! directory, even temporarily, or follow a junction while installing as admin.
use crate::{state, tray::wide};
use std::{os::windows::fs::MetadataExt, path::Path, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::{ERROR_ALREADY_EXISTS, GetLastError, LocalFree},
    Security::{Authorization::*, *},
    Storage::FileSystem::{CreateDirectoryW, FILE_ATTRIBUTE_REPARSE_POINT},
};

pub fn trusted(path: &Path) -> bool {
    if !std::fs::symlink_metadata(path)
        .is_ok_and(|m| m.is_dir() && m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0)
    {
        return false;
    }
    let (mut owner, mut acl, mut sd) = (null_mut(), null_mut(), null_mut());
    unsafe {
        if GetNamedSecurityInfoW(
            wide(&path.to_string_lossy()).as_ptr(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            &mut acl,
            null_mut(),
            &mut sd,
        ) != 0
        {
            return false;
        }
        let privileged = |sid: PSID| {
            !sid.is_null()
                && (IsWellKnownSid(sid, WinLocalSystemSid) != 0
                    || IsWellKnownSid(sid, WinBuiltinAdministratorsSid) != 0)
        };
        let ok = privileged(owner)
            && !acl.is_null()
            && (0..(*acl).AceCount).all(|i| {
                let mut p = null_mut();
                if GetAce(acl, i.into(), &mut p) == 0 {
                    return false;
                }
                let ace = p.cast::<ACCESS_ALLOWED_ACE>();
                (*ace).Header.AceType == 0 && privileged(std::ptr::addr_of_mut!((*ace).SidStart).cast())
            });
        LocalFree(sd);
        ok
    }
}

pub fn ensure_data() -> Result<(), String> {
    let dir = state::dir();
    let mut sd = null_mut();
    unsafe {
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            wide("O:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)").as_ptr(),
            SDDL_REVISION_1,
            &mut sd,
            null_mut(),
        ) == 0
        {
            return Err(std::io::Error::last_os_error().to_string());
        }
        let sa = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd,
            bInheritHandle: 0,
        };
        let created = CreateDirectoryW(wide(&dir.to_string_lossy()).as_ptr(), &sa);
        let error = GetLastError();
        LocalFree(sd);
        if created == 0 && error != ERROR_ALREADY_EXISTS {
            return Err(format!(
                "{}: {}",
                dir.display(),
                std::io::Error::from_raw_os_error(error as i32)
            ));
        }
    }
    if !trusted(&dir) {
        return Err(error());
    }
    Ok(())
}
pub fn error() -> String {
    crate::i18n::t("Unsafe Sideroute data folder. Ask an administrator to check its owner and permissions in ProgramData.",
    "Sideroute veri klasörü güvenli değil. Bir yöneticiden ProgramData altındaki klasörün sahibini ve izinlerini kontrol etmesini iste.").into()
}
