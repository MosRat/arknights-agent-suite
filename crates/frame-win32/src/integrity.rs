use std::{
    io,
    mem::size_of_val,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
};
use windows_sys::Win32::{
    Foundation::ERROR_INSUFFICIENT_BUFFER, Security::*, System::Threading::*,
};

/// Mandatory integrity RID (normally 8192 for medium, 12288 for high).
/// AccessDenied means the target token could not be inspected.
pub fn process_integrity(pid: u32) -> io::Result<u32> {
    let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if raw.is_null() {
        return Err(io::Error::last_os_error());
    }
    let process = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut raw = std::ptr::null_mut();
    if unsafe { OpenProcessToken(process.as_raw_handle(), TOKEN_QUERY, &mut raw) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let token = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut size = 0;
    unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            TokenIntegrityLevel,
            std::ptr::null_mut(),
            0,
            &mut size,
        )
    };
    let err = io::Error::last_os_error();
    if err.raw_os_error() != Some(ERROR_INSUFFICIENT_BUFFER as i32) {
        return Err(err);
    }
    // GetTokenInformation returns a TOKEN_MANDATORY_LABEL followed by its SID.
    let mut storage = vec![0usize; (size as usize).div_ceil(size_of::<usize>())];
    if unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            TokenIntegrityLevel,
            storage.as_mut_ptr().cast(),
            size_of_val(storage.as_slice()) as u32,
            &mut size,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    let sid = unsafe {
        (*storage.as_ptr().cast::<TOKEN_MANDATORY_LABEL>())
            .Label
            .Sid
    };
    let count = unsafe { *GetSidSubAuthorityCount(sid) };
    if count == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "empty integrity SID",
        ));
    }
    Ok(unsafe { *GetSidSubAuthority(sid, u32::from(count) - 1) })
}

#[cfg(test)]
mod tests {
    #[test]
    fn can_read_own_integrity_and_reject_invalid_pid() {
        super::process_integrity(std::process::id()).unwrap();
        assert!(super::process_integrity(0).is_err());
    }
}
