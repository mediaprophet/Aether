// Copyright (c) 2026 Timothy Charles Holborn.
// SPDX-License-Identifier: CC-BY-NC-ND-4.0
//! Windows DACL inspection for world-writable (`Everyone` / `BUILTIN\Users`) checks.

use crate::path_security::WorkerPathError;
use std::{ffi::c_void, io, os::windows::ffi::OsStrExt, path::Path, ptr::null_mut};

const ERROR_SUCCESS: u32 = 0;
const SE_FILE_OBJECT: u32 = 1;
const DACL_SECURITY_INFORMATION: u32 = 4;
const ACL_SIZE_INFORMATION: u32 = 2;
const ACCESS_ALLOWED_ACE_TYPE: u8 = 0;
const ACCESS_DENIED_ACE_TYPE: u8 = 1;
const INHERIT_ONLY_ACE: u8 = 0x08;
const WORLD_WRITE_MASK: u32 =
    0x0000_0002 | 0x0000_0004 | 0x0004_0000 | 0x0008_0000 | 0x4000_0000 | 0x1000_0000;

#[repr(C)]
struct AclSizeInformation {
    ace_count: u32,
    acl_bytes_in_use: u32,
    acl_bytes_free: u32,
}

#[repr(C)]
struct AceHeader {
    ace_type: u8,
    ace_flags: u8,
    ace_size: u16,
}

#[repr(C)]
struct AccessMaskAce {
    header: AceHeader,
    mask: u32,
    sid_start: u32,
}

struct LocalGuard(*mut c_void);
impl Drop for LocalGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                LocalFree(self.0);
            }
        }
    }
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn GetNamedSecurityInfoW(
        p_object_name: *const u16,
        object_type: u32,
        security_info: u32,
        ppsid_owner: *mut *mut c_void,
        ppsid_group: *mut *mut c_void,
        pp_dacl: *mut *mut c_void,
        pp_sacl: *mut *mut c_void,
        pp_security_descriptor: *mut *mut c_void,
    ) -> u32;
    fn GetAclInformation(
        p_acl: *const c_void,
        p_acl_information: *mut c_void,
        n_acl_information_length: u32,
        dw_acl_information_class: u32,
    ) -> i32;
    fn GetAce(p_acl: *const c_void, dw_ace_index: u32, p_ace: *mut *mut c_void) -> i32;
    fn EqualSid(p_sid1: *const c_void, p_sid2: *const c_void) -> i32;
    fn ConvertStringSidToSidW(string_sid: *const u16, sid: *mut *mut c_void) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LocalFree(h_mem: *mut c_void) -> *mut c_void;
}

fn string_sid(path: &Path, text: &str) -> Result<LocalGuard, WorkerPathError> {
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let mut sid = null_mut();
    let ok = unsafe { ConvertStringSidToSidW(wide.as_ptr(), &mut sid) };
    if ok == 0 || sid.is_null() {
        return Err(WorkerPathError::Io {
            path: path.to_path_buf(),
            kind: io::Error::last_os_error().kind(),
        });
    }
    Ok(LocalGuard(sid))
}

pub(crate) fn is_world_writable_windows(path: &Path) -> Result<bool, WorkerPathError> {
    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut dacl = null_mut();
    let mut sd = null_mut();
    let status = unsafe {
        GetNamedSecurityInfoW(
            wide.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            &mut dacl,
            null_mut(),
            &mut sd,
        )
    };
    if status != ERROR_SUCCESS {
        return Err(WorkerPathError::Io {
            path: path.to_path_buf(),
            kind: io::Error::from_raw_os_error(status as i32).kind(),
        });
    }
    let _sd_guard = LocalGuard(sd);
    if dacl.is_null() {
        return Ok(true);
    }
    let world_sid = string_sid(path, "S-1-1-0")?;
    let users_sid = string_sid(path, "S-1-5-32-545")?;
    let mut size_info = AclSizeInformation {
        ace_count: 0,
        acl_bytes_in_use: 0,
        acl_bytes_free: 0,
    };
    let ok = unsafe {
        GetAclInformation(
            dacl,
            (&mut size_info as *mut AclSizeInformation).cast::<c_void>(),
            std::mem::size_of::<AclSizeInformation>() as u32,
            ACL_SIZE_INFORMATION,
        )
    };
    if ok == 0 {
        return Err(WorkerPathError::Io {
            path: path.to_path_buf(),
            kind: io::Error::last_os_error().kind(),
        });
    }
    let mut world_denied = 0u32;
    let mut users_denied = 0u32;
    for index in 0..size_info.ace_count {
        let mut ace_ptr = null_mut();
        if unsafe { GetAce(dacl, index, &mut ace_ptr) } == 0 || ace_ptr.is_null() {
            continue;
        }
        let header = unsafe { &*(ace_ptr as *const AceHeader) };
        if (header.ace_flags & INHERIT_ONLY_ACE) != 0
            || (header.ace_size as usize) < std::mem::size_of::<AccessMaskAce>()
        {
            continue;
        }
        let ace = unsafe { &*(ace_ptr as *const AccessMaskAce) };
        let sid_ptr = (&ace.sid_start as *const u32).cast::<c_void>();
        let is_world = unsafe { EqualSid(sid_ptr, world_sid.0) } != 0;
        let is_users = unsafe { EqualSid(sid_ptr, users_sid.0) } != 0;
        if header.ace_type == ACCESS_DENIED_ACE_TYPE {
            if is_world {
                world_denied |= ace.mask;
            }
            if is_users {
                users_denied |= ace.mask;
            }
        } else if header.ace_type == ACCESS_ALLOWED_ACE_TYPE {
            if is_world && ((ace.mask & !world_denied) & WORLD_WRITE_MASK) != 0 {
                return Ok(true);
            }
            if is_users && ((ace.mask & !users_denied) & WORLD_WRITE_MASK) != 0 {
                return Ok(true);
            }
        }
    }
    Ok(false)
}
