//! Small Win32 helpers. Every API newer than Windows 7 is loaded with
//! GetProcAddress, so the exe still starts there.

use std::sync::OnceLock;

use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::Graphics::Gdi::{GetDC, GetDeviceCaps, LOGPIXELSX, ReleaseDC};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::UI::WindowsAndMessaging::SetProcessDPIAware;
use windows::core::{PCSTR, s, w};

// The windows crate links CoTaskMemFree from combase.dll, which Windows 7
// does not have; ole32.dll exports it on every version.
#[link(name = "ole32")]
unsafe extern "system" {
    #[link_name = "CoTaskMemFree"]
    fn co_task_mem_free(pv: *const std::ffi::c_void);
}

/// Free memory COM handed over, such as a file dialog's path.
///
/// # Safety
/// `pv` is null or was allocated by the COM task allocator, and is not used
/// after.
pub unsafe fn free_co_task_mem(pv: *const std::ffi::c_void) {
    // SAFETY: per the contract.
    unsafe { co_task_mem_free(pv) }
}

fn user32(name: PCSTR) -> Option<usize> {
    // SAFETY: user32 is always loaded in a GUI process; the name is a valid
    // C string.
    unsafe {
        let module = LoadLibraryW(w!("user32.dll")).ok()?;
        GetProcAddress(module, name).map(|f| f as usize)
    }
}

/// Per-monitor DPI awareness v2 on Windows 10 1703 and later, system DPI
/// awareness before.
pub fn enable_dpi_awareness() {
    const PER_MONITOR_AWARE_V2: isize = -4;
    if let Some(f) = user32(s!("SetProcessDpiAwarenessContext")) {
        // SAFETY: the documented signature of SetProcessDpiAwarenessContext.
        let f: unsafe extern "system" fn(isize) -> i32 = unsafe { std::mem::transmute(f) };
        // SAFETY: a valid DPI_AWARENESS_CONTEXT value.
        if unsafe { f(PER_MONITOR_AWARE_V2) } != 0 {
            return;
        }
    }
    // SAFETY: no preconditions.
    let _ = unsafe { SetProcessDPIAware() };
}

/// The DPI of the screen, as Windows 7 reports it.
pub fn system_dpi() -> u32 {
    // SAFETY: the screen DC is released.
    unsafe {
        let dc = GetDC(None);
        let dpi = GetDeviceCaps(Some(dc), LOGPIXELSX);
        ReleaseDC(None, dc);
        dpi.max(96) as u32
    }
}

/// The DPI of the monitor `hwnd` is on (Windows 10 1607 and later), else
/// the system DPI.
pub fn dpi_of(hwnd: HWND) -> u32 {
    static GET_DPI_FOR_WINDOW: OnceLock<Option<usize>> = OnceLock::new();
    match *GET_DPI_FOR_WINDOW.get_or_init(|| user32(s!("GetDpiForWindow"))) {
        Some(f) => {
            // SAFETY: the documented signature of GetDpiForWindow.
            let f: unsafe extern "system" fn(HWND) -> u32 = unsafe { std::mem::transmute(f) };
            // SAFETY: any window handle is accepted; 0 means invalid.
            match unsafe { f(hwnd) } {
                0 => system_dpi(),
                dpi => dpi,
            }
        }
        None => system_dpi(),
    }
}

pub fn x_of(lparam: LPARAM) -> i32 {
    (lparam.0 & 0xffff) as u16 as i16 as i32
}

pub fn y_of(lparam: LPARAM) -> i32 {
    ((lparam.0 >> 16) & 0xffff) as u16 as i16 as i32
}
