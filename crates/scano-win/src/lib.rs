//! Native Windows capture and zero-flicker Win32 selection overlay.
//!
//! Capture and DPI/monitor logic adapted from `just4pepsi/RustPin` (MIT).
//! All Win32 `unsafe` code is isolated inside this crate so `scano-app` and
//! `scano-platform` remain `#![forbid(unsafe_code)]`.

pub mod color;
pub mod geometry;

#[cfg(windows)]
pub mod capture;
#[cfg(windows)]
pub mod overlay_host;
#[cfg(windows)]
pub mod selector;

/// Returns `true` on Windows 11 (OS build >= 22000), `false` on Windows 10 and earlier.
///
/// Uses `ntdll!RtlGetVersion` directly so it is unaffected by manifest compatibility shims.
#[cfg(windows)]
pub fn is_windows_11() -> bool {
    use std::sync::OnceLock;
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use windows::core::{s, w};

    #[repr(C)]
    struct RtlOsVersionInfoW {
        dw_os_version_info_size: u32,
        dw_major_version: u32,
        dw_minor_version: u32,
        dw_build_number: u32,
        dw_platform_id: u32,
        sz_csd_version: [u16; 128],
    }

    static IS_WIN11: OnceLock<bool> = OnceLock::new();
    *IS_WIN11.get_or_init(|| unsafe {
        let Ok(ntdll) = GetModuleHandleW(w!("ntdll.dll")) else {
            return false;
        };
        let Some(proc) = GetProcAddress(ntdll, s!("RtlGetVersion")) else {
            return false;
        };
        let rtl_get_version: unsafe extern "system" fn(*mut RtlOsVersionInfoW) -> i32 =
            std::mem::transmute(proc);
        let mut info = RtlOsVersionInfoW {
            dw_os_version_info_size: std::mem::size_of::<RtlOsVersionInfoW>() as u32,
            dw_major_version: 0,
            dw_minor_version: 0,
            dw_build_number: 0,
            dw_platform_id: 0,
            sz_csd_version: [0; 128],
        };
        if rtl_get_version(&mut info) == 0 {
            info.dw_major_version > 10
                || (info.dw_major_version == 10 && info.dw_build_number >= 22000)
        } else {
            false
        }
    })
}
