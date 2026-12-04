//! The folder screen: a standard virtual list view (report view, one row per
//! media file) with a thumbnail image list, as in conic's `Controls.cs` and
//! `IconList.cs`. The rows' text and thumbnail files come from the core's
//! [`FolderScreenState`]; this file only puts them on screen. Screen readers
//! read the list view as is.

use std::cell::{Cell, RefCell};
use std::path::Path;

use presenters::FolderScreenState;
use windows::Win32::Foundation::{GENERIC_READ, HINSTANCE, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateDIBSection,
    CreateFontW, DEFAULT_CHARSET, DIB_RGB_COLORS, DeleteObject, FF_SWISS, FW_NORMAL, HBITMAP,
    HFONT, OUT_DEFAULT_PRECIS, VARIABLE_PITCH,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppBGRA, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
    WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Accessibility::{CLSID_AccPropServices, IAccPropServices, PROPID_ACC_NAME};
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::WindowsAndMessaging::{
    CHILDID_SELF, CreateWindowExW, GetClientRect, GetSystemMetrics, OBJID_CLIENT, SM_CXVSCROLL,
    SendMessageW, WINDOW_STYLE, WM_SETFONT, WS_CHILD, WS_CLIPSIBLINGS, WS_EX_CLIENTEDGE,
    WS_TABSTOP,
};
use windows::core::{HSTRING, PWSTR, Result, w};

/// Thumbnail size in the list, in DIPs. Rows are as tall.
const THUMB_W: i32 = 80;
const THUMB_H: i32 = 45;
/// The Type and Size columns, in DIPs; Name takes the rest.
const TYPE_W: i32 = 70;
const SIZE_W: i32 = 90;
/// Shown until a row's thumbnail is ready (BGRA).
const PLACEHOLDER: u32 = 0xFF30_3030;

pub struct FolderList {
    pub hwnd: HWND,
    wic: IWICImagingFactory,
    images: Cell<HIMAGELIST>,
    /// Each row's index in the image list; 0 is the placeholder.
    image_of: RefCell<Vec<i32>>,
    font: Cell<HFONT>,
    dpi: Cell<u32>,
    has_columns: Cell<bool>,
}

impl FolderList {
    /// A hidden list view, child of `parent`.
    ///
    /// # Safety
    /// On the UI thread, with COM initialized.
    pub unsafe fn new(parent: HWND, instance: HINSTANCE, dpi: u32) -> Result<Self> {
        // SAFETY: per the contract.
        unsafe {
            let _ = InitCommonControlsEx(&INITCOMMONCONTROLSEX {
                dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
                dwICC: ICC_LISTVIEW_CLASSES,
            });
            let hwnd = CreateWindowExW(
                WS_EX_CLIENTEDGE,
                WC_LISTVIEWW,
                None,
                WS_CHILD
                    | WS_CLIPSIBLINGS
                    | WS_TABSTOP
                    | WINDOW_STYLE(LVS_REPORT | LVS_OWNERDATA | LVS_SINGLESEL | LVS_SHOWSELALWAYS),
                0,
                0,
                0,
                0,
                Some(parent),
                None,
                Some(instance),
                None,
            )?;
            // The Explorer look: full-row hover and selection.
            let _ = SetWindowTheme(hwnd, w!("Explorer"), None);
            let ex = LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER;
            SendMessageW(
                hwnd,
                LVM_SETEXTENDEDLISTVIEWSTYLE,
                Some(WPARAM(ex as usize)),
                Some(LPARAM(ex as isize)),
            );
            let list = FolderList {
                hwnd,
                wic: CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?,
                images: Cell::new(HIMAGELIST::default()),
                image_of: RefCell::default(),
                font: Cell::new(HFONT::default()),
                dpi: Cell::new(0),
                has_columns: Cell::new(false),
            };
            list.set_dpi(dpi, &FolderScreenState::default());
            Ok(list)
        }
    }

    fn px(&self, dip: i32) -> i32 {
        dip * self.dpi.get() as i32 / 96
    }

    /// Font, thumbnail size and columns for `dpi`; thumbnails reload from
    /// `state`.
    pub fn set_dpi(&self, dpi: u32, state: &FolderScreenState) {
        if self.dpi.replace(dpi) == dpi {
            return;
        }
        // SAFETY: our own window; the old font is no longer selected once
        // the new one is set.
        unsafe {
            let font = CreateFontW(
                -(9 * dpi as i32 / 72),
                0,
                0,
                0,
                FW_NORMAL.0 as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                (VARIABLE_PITCH.0 | FF_SWISS.0) as u32,
                w!("Segoe UI"),
            );
            SendMessageW(
                self.hwnd,
                WM_SETFONT,
                Some(WPARAM(font.0 as usize)),
                Some(LPARAM(1)),
            );
            let old = self.font.replace(font);
            if !old.is_invalid() {
                let _ = DeleteObject(old.into());
            }
        }
        self.reload_images(state);
        self.fit_columns();
    }

    /// Show a newly opened folder: its rows, from the top, the first
    /// selected. The folder's name is the list's accessible name.
    pub fn show(&self, state: &FolderScreenState) {
        self.set_accessible_name(&state.title);
        if !self.has_columns.replace(true) {
            for (i, title) in state.columns.iter().enumerate() {
                let text = HSTRING::from(title.as_str());
                let column = LVCOLUMNW {
                    mask: LVCF_TEXT | LVCF_FMT,
                    fmt: if i == 2 { LVCFMT_RIGHT } else { LVCFMT_LEFT },
                    pszText: PWSTR(text.as_ptr() as *mut u16),
                    ..Default::default()
                };
                // SAFETY: the column struct and its text outlive the call.
                unsafe {
                    SendMessageW(
                        self.hwnd,
                        LVM_INSERTCOLUMNW,
                        Some(WPARAM(i)),
                        Some(LPARAM(&column as *const _ as isize)),
                    );
                }
            }
            self.fit_columns();
        }
        self.reload_images(state);
        // SAFETY: our own window.
        unsafe {
            SendMessageW(
                self.hwnd,
                LVM_SETITEMCOUNT,
                Some(WPARAM(state.rows.len())),
                Some(LPARAM(0)),
            );
        }
        if !state.rows.is_empty() {
            self.select(0);
        }
    }

    /// What screen readers call the list. A list view takes no name of its
    /// own, so it is annotated (MSAA dynamic annotation, Windows 7 on).
    fn set_accessible_name(&self, name: &str) {
        // SAFETY: COM on the UI thread; the annotation goes with the window.
        unsafe {
            let Ok(services) = CoCreateInstance::<_, IAccPropServices>(
                &CLSID_AccPropServices,
                None,
                CLSCTX_INPROC_SERVER,
            ) else {
                return;
            };
            let _ = services.SetHwndPropStr(
                self.hwnd,
                OBJID_CLIENT.0 as u32,
                CHILDID_SELF,
                PROPID_ACC_NAME,
                &HSTRING::from(name),
            );
        }
    }

    fn select(&self, row: usize) {
        let item = LVITEMW {
            stateMask: LIST_VIEW_ITEM_STATE_FLAGS(LVIS_SELECTED.0 | LVIS_FOCUSED.0),
            state: LIST_VIEW_ITEM_STATE_FLAGS(LVIS_SELECTED.0 | LVIS_FOCUSED.0),
            ..Default::default()
        };
        // SAFETY: our own window; the struct outlives the calls.
        unsafe {
            SendMessageW(
                self.hwnd,
                LVM_SETITEMSTATE,
                Some(WPARAM(row)),
                Some(LPARAM(&item as *const _ as isize)),
            );
            SendMessageW(
                self.hwnd,
                LVM_ENSUREVISIBLE,
                Some(WPARAM(row)),
                Some(LPARAM(0)),
            );
        }
    }

    /// A row's thumbnail is ready.
    pub fn thumbnail_changed(&self, row: usize, file: &Path) {
        let (w, h) = (self.px(THUMB_W), self.px(THUMB_H));
        let Some(bitmap) = self.load(file, w, h) else {
            return;
        };
        // SAFETY: our image list; it copies the bitmap, which goes after.
        let index = unsafe {
            let index = ImageList_Add(self.images.get(), bitmap, None);
            let _ = DeleteObject(bitmap.into());
            index
        };
        if index < 0 {
            return;
        }
        if let Some(slot) = self.image_of.borrow_mut().get_mut(row) {
            *slot = index;
        }
        // SAFETY: our own window.
        unsafe {
            SendMessageW(
                self.hwnd,
                LVM_REDRAWITEMS,
                Some(WPARAM(row)),
                Some(LPARAM(row as isize)),
            );
        }
    }

    /// A new image list at the current size: the placeholder, then every
    /// thumbnail `state` has.
    fn reload_images(&self, state: &FolderScreenState) {
        let (w, h) = (self.px(THUMB_W), self.px(THUMB_H));
        // SAFETY: an image list we own; the old one goes once the list view
        // has the new one.
        unsafe {
            let images = ImageList_Create(w, h, ILC_COLOR32, 16, 16);
            if let Some(placeholder) = solid_bitmap(w, h, PLACEHOLDER) {
                ImageList_Add(images, placeholder, None);
                let _ = DeleteObject(placeholder.into());
            }
            SendMessageW(
                self.hwnd,
                LVM_SETIMAGELIST,
                Some(WPARAM(LVSIL_SMALL as usize)),
                Some(LPARAM(images.0)),
            );
            let old = self.images.replace(images);
            if !old.is_invalid() {
                let _ = ImageList_Destroy(Some(old));
            }
        }
        *self.image_of.borrow_mut() = vec![0; state.rows.len()];
        for (row, r) in state.rows.iter().enumerate() {
            if let Some(file) = &r.thumbnail {
                self.thumbnail_changed(row, file);
            }
        }
    }

    /// Name takes what Type and Size leave.
    pub fn fit_columns(&self) {
        if !self.has_columns.get() {
            return;
        }
        let mut rc = RECT::default();
        // SAFETY: our own window.
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut rc);
            let scroll = GetSystemMetrics(SM_CXVSCROLL);
            let (t, s) = (self.px(TYPE_W), self.px(SIZE_W));
            let name = (rc.right - t - s - scroll).max(self.px(120));
            for (i, width) in [name, t, s].into_iter().enumerate() {
                SendMessageW(
                    self.hwnd,
                    LVM_SETCOLUMNWIDTH,
                    Some(WPARAM(i)),
                    Some(LPARAM(width as isize)),
                );
            }
        }
    }

    /// `LVN_GETDISPINFOW`: a cell's text and the row's thumbnail.
    pub fn display_info(&self, info: &mut NMLVDISPINFOW, state: &FolderScreenState) {
        let item = &mut info.item;
        let Some(row) = usize::try_from(item.iItem)
            .ok()
            .and_then(|i| state.rows.get(i))
        else {
            return;
        };
        if item.mask.contains(LVIF_TEXT) && !item.pszText.is_null() && item.cchTextMax > 0 {
            let text = match item.iSubItem {
                0 => &row.name,
                1 => &row.kind,
                _ => &row.size,
            };
            let max = item.cchTextMax as usize - 1;
            let wide: Vec<u16> = text.encode_utf16().take(max).collect();
            // SAFETY: the list view's buffer holds cchTextMax characters.
            unsafe {
                std::ptr::copy_nonoverlapping(wide.as_ptr(), item.pszText.0, wide.len());
                *item.pszText.0.add(wide.len()) = 0;
            }
        }
        if item.mask.contains(LVIF_IMAGE) && item.iSubItem == 0 {
            item.iImage = self
                .image_of
                .borrow()
                .get(item.iItem as usize)
                .copied()
                .unwrap_or(0);
        }
    }

    /// `LVN_GETEMPTYMARKUP`: why there are no rows. Returns whether there
    /// is text.
    pub fn empty_markup(markup: &mut NMLVEMPTYMARKUP, state: &FolderScreenState) -> bool {
        let Some(text) = &state.empty_text else {
            return false;
        };
        markup.dwFlags = EMF_CENTERED;
        let max = markup.szMarkup.len() - 1;
        let wide: Vec<u16> = text.encode_utf16().take(max).collect();
        markup.szMarkup[..wide.len()].copy_from_slice(&wide);
        markup.szMarkup[wide.len()] = 0;
        true
    }

    /// Decode a PNG into a 32-bit bitmap of `w` x `h`.
    fn load(&self, file: &Path, w: i32, h: i32) -> Option<HBITMAP> {
        // SAFETY: WIC calls on the UI thread; the DIB's bits are written
        // within its size.
        unsafe {
            let decoder = self
                .wic
                .CreateDecoderFromFilename(
                    &HSTRING::from(file.as_os_str()),
                    None,
                    GENERIC_READ,
                    WICDecodeMetadataCacheOnDemand,
                )
                .ok()?;
            let frame = decoder.GetFrame(0).ok()?;
            let scaler = self.wic.CreateBitmapScaler().ok()?;
            scaler
                .Initialize(&frame, w as u32, h as u32, WICBitmapInterpolationModeFant)
                .ok()?;
            let converter = self.wic.CreateFormatConverter().ok()?;
            converter
                .Initialize(
                    &scaler,
                    &GUID_WICPixelFormat32bppBGRA,
                    WICBitmapDitherTypeNone,
                    None,
                    0.0,
                    WICBitmapPaletteTypeCustom,
                )
                .ok()?;
            let (bitmap, bits) = dib(w, h)?;
            let pixels = std::slice::from_raw_parts_mut(bits, (w * h * 4) as usize);
            if converter
                .CopyPixels(std::ptr::null(), (w * 4) as u32, pixels)
                .is_err()
            {
                let _ = DeleteObject(bitmap.into());
                return None;
            }
            Some(bitmap)
        }
    }
}

impl Drop for FolderList {
    fn drop(&mut self) {
        // SAFETY: ours; the list view is destroyed with its parent before
        // this runs, or no longer draws.
        unsafe {
            let _ = ImageList_Destroy(Some(self.images.get()));
            let _ = DeleteObject(self.font.get().into());
        }
    }
}

/// A top-down 32-bit DIB and its bits.
unsafe fn dib(w: i32, h: i32) -> Option<(HBITMAP, *mut u8)> {
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits = std::ptr::null_mut();
    // SAFETY: a valid header; bits receives the DIB's memory.
    let bitmap =
        unsafe { CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0) }.ok()?;
    (!bits.is_null()).then_some((bitmap, bits as *mut u8))
}

fn solid_bitmap(w: i32, h: i32, bgra: u32) -> Option<HBITMAP> {
    // SAFETY: the DIB holds w * h pixels.
    unsafe {
        let (bitmap, bits) = dib(w, h)?;
        std::slice::from_raw_parts_mut(bits as *mut u32, (w * h) as usize).fill(bgra);
        Some(bitmap)
    }
}
