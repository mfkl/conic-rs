//! The player window: a main window with the standard frame, a black child
//! window libvlc renders into, and two overlays as owned layered popups over
//! the video: the title, back and overflow menu at the top ([`crate::top`]),
//! the control bar at the bottom ([`crate::bar`]). Opening a folder shows
//! its media in a list view instead ([`crate::list`]); Esc goes back to it.
//!
//! The presenter's callback runs on the player thread: it stores the latest
//! screen state and posts a message, so this thread only ever reads the
//! latest state. Every decision (what the state means, when the bar shows)
//! comes from the core; this file maps Win32 input to intents and draws.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use player::Clock;
use player::thumbnails::Thumbnailer;
use player::vlc::{VideoOutput, VlcClock, VlcEngine, VlcOptions};
use presenters::desktop::{
    Key, KeyAction, KeyContext, Modifiers, Navigator, Screen, key_action, labels,
};
use presenters::{ChromeInput, ChromeVisibility};
use presenters::{
    FolderPresenter, PlaybackStatus, PlayerIntent, PlayerPresenter, PlayerScreenState, TrackOption,
    volume_percent,
};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BLACK_BRUSH, BeginPaint, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, ClientToScreen, CreateFontW,
    DEFAULT_CHARSET, DT_CENTER, DT_SINGLELINE, DT_VCENTER, DeleteObject, DrawTextW, EndPaint,
    FF_SWISS, FW_NORMAL, FillRect, GetMonitorInfoW, GetStockObject, HBRUSH, HFONT, InvalidateRect,
    MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow, OUT_DEFAULT_PRECIS, PAINTSTRUCT,
    PtInRect, SelectObject, SetBkMode, SetTextColor, TRANSPARENT, VARIABLE_PITCH,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{
    LVN_GETDISPINFOW, LVN_GETEMPTYMARKUP, LVN_ITEMACTIVATE, LVN_KEYDOWN, NMHDR, NMITEMACTIVATE,
    NMLVDISPINFOW, NMLVEMPTYMARKUP, NMLVKEYDOWN, WC_BUTTON,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetFocus, GetKeyState, ReleaseCapture, SetCapture, SetFocus, TME_LEAVE, TRACKMOUSEEVENT,
    TrackMouseEvent, VK_BACK, VK_CONTROL, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_MENU, VK_RIGHT, VK_SHIFT,
    VK_SPACE, VK_UP,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    DragAcceptFiles, DragFinish, DragQueryFileW, FOS_ALLOWMULTISELECT, FOS_FILEMUSTEXIST,
    FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, HDROP, IFileOpenDialog,
    SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, Result, w};

use crate::bar;
use crate::gfx::Graphics;
use crate::layered::LayeredSurface;
use crate::list::FolderList;
use crate::overlay::{self, Drag, Hit, Part, View};
use crate::top;
use crate::win;

const WM_PLAYER_STATE: u32 = WM_APP + 1;
const WM_THUMBNAILS: u32 = WM_APP + 2;
const WM_DPICHANGED: u32 = 0x02E0;
const WM_MOUSELEAVE: u32 = 0x02A3;
const TIMER_CHROME: usize = 1;
const CHROME_PERIOD_MS: u32 = 100;
const TIMER_ANIMATE: usize = 2;
const ANIMATE_PERIOD_MS: u32 = 16;
const ID_OPEN: usize = 100;
const ID_FULL_SCREEN: usize = 101;
const ID_OPEN_FOLDER: usize = 102;
const ID_BACK: usize = 103;
/// The open button in the empty video area.
const ID_OPEN_BUTTON: usize = 104;
const BN_CLICKED: u32 = 0;
/// Thumbnails are made this big and scaled to the list's size.
const THUMBNAIL_SIZE: (u32, u32) = (256, 144);
const ID_AUDIO: usize = 1000;
const ID_SUBTITLE: usize = 2000;
const SMOKE_STEP_US: i64 = 20_000_000;

thread_local! {
    static APP: RefCell<Option<Rc<App>>> = const { RefCell::new(None) };
}

fn app() -> Option<Rc<App>> {
    APP.with(|a| a.borrow().clone())
}

/// A thumbnailer answer: the request's key and the file, if any.
type ThumbnailReady = (u64, Option<PathBuf>);

pub struct Options {
    /// Files to play, or one folder to list.
    pub files: Vec<PathBuf>,
    pub smoke: bool,
    pub vlc_args: Vec<String>,
}

/// Which overlay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    Top,
    Bottom,
}

/// An overlay's window and what its pointer is doing.
struct Overlay {
    hwnd: HWND,
    surface: RefCell<LayeredSurface>,
    ui: RefCell<OverlayUi>,
}

#[derive(Default)]
struct OverlayUi {
    hover: Option<Part>,
    pressed: Option<Part>,
    tracking_leave: bool,
    /// In screen pixels.
    bounds: RECT,
    drawn: Option<(i32, i64)>,
}

/// `--smoke`: play, pause, seek to the middle, resume; fail on a timeout.
struct Smoke {
    step: u8,
    deadline_us: i64,
    target_us: i64,
}

struct App {
    main: HWND,
    video: HWND,
    open_button: HWND,
    top: Overlay,
    bar: Overlay,
    gfx: Graphics,
    presenter: RefCell<Option<PlayerPresenter>>,
    inbox: Arc<Mutex<Option<PlayerScreenState>>>,
    state: RefCell<Option<PlayerScreenState>>,
    chrome: RefCell<ChromeVisibility>,
    /// Both overlays show and hide together.
    chrome_shown: Cell<bool>,
    /// A slider drag on the control bar.
    drag: Cell<Option<Drag>>,
    open_font: Cell<HFONT>,
    restore: RefCell<Option<(isize, WINDOWPLACEMENT)>>,
    full_screen: Cell<bool>,
    last_cursor: Cell<POINT>,
    menu_open: Cell<bool>,
    animating: Cell<bool>,
    smoke: RefCell<Option<Smoke>>,
    exit_code: Cell<i32>,
    list: FolderList,
    /// Made when the first folder opens, with its thumbnailer.
    folder: RefCell<Option<FolderPresenter<Thumbnailer>>>,
    /// Thumbnails from libvlc's threads, until the UI thread takes them.
    thumbnails: Arc<Mutex<Vec<ThumbnailReady>>>,
    nav: RefCell<Navigator>,
}

fn now_us() -> i64 {
    VlcClock.now_us()
}

/// Create the windows, start the player and run the message loop. Returns
/// the process exit code.
pub fn run(options: Options) -> Result<i32> {
    // SAFETY: Win32 window creation and message loop on this thread.
    unsafe {
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        register(instance, w!("ConicMain"), main_proc, CS_DBLCLKS)?;
        register(instance, w!("ConicVideo"), video_proc, WNDCLASS_STYLES(0))?;
        register(
            instance,
            w!("ConicOverlay"),
            overlay_proc,
            WNDCLASS_STYLES(0),
        )?;

        let px = |dip: i32| dip * win::system_dpi() as i32 / 96;
        let main = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("ConicMain"),
            &HSTRING::from(labels::APP_NAME),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            px(1024),
            px(640),
            None,
            None,
            Some(instance),
            None,
        )?;
        // Disabled, so the mouse over the video goes to the main window
        // (libvlc's own window inside it takes no input either).
        let video = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("ConicVideo"),
            PCWSTR::null(),
            WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS | WS_CLIPCHILDREN | WS_DISABLED,
            0,
            0,
            0,
            0,
            Some(main),
            None,
            Some(instance),
            None,
        )?;
        let overlay = || -> Result<Overlay> {
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("ConicOverlay"),
                PCWSTR::null(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                Some(main),
                None,
                Some(instance),
                None,
            )?;
            Ok(Overlay {
                hwnd,
                surface: RefCell::default(),
                ui: RefCell::default(),
            })
        };
        let (top, bar) = (overlay()?, overlay()?);
        // Above the video (a sibling that clips it), shown while nothing is
        // loaded.
        let open_button = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            WC_BUTTON,
            &HSTRING::from(labels::OPEN_BUTTON),
            WS_CHILD | WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
            0,
            0,
            0,
            0,
            Some(main),
            Some(HMENU(ID_OPEN_BUTTON as _)),
            Some(instance),
            None,
        )?;
        let _ = SetWindowPos(
            open_button,
            Some(HWND_TOP),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE,
        );

        let list = FolderList::new(main, instance, win::dpi_of(main))?;
        let app = Rc::new(App {
            main,
            video,
            open_button,
            top,
            bar,
            gfx: Graphics::new()?,
            presenter: RefCell::new(None),
            inbox: Arc::default(),
            state: RefCell::new(None),
            chrome: RefCell::default(),
            chrome_shown: Cell::new(false),
            drag: Cell::new(None),
            open_font: Cell::new(HFONT::default()),
            restore: RefCell::new(None),
            full_screen: Cell::new(false),
            last_cursor: Cell::new(POINT::default()),
            menu_open: Cell::new(false),
            animating: Cell::new(false),
            smoke: RefCell::new(None),
            exit_code: Cell::new(0),
            list,
            folder: RefCell::new(None),
            thumbnails: Arc::default(),
            nav: RefCell::default(),
        });
        APP.with(|a| *a.borrow_mut() = Some(app.clone()));

        let inbox = app.inbox.clone();
        let target = main.0 as isize;
        let video_handle = video.0 as isize;
        let mut args = vec!["--no-video-title-show".to_owned()];
        args.extend(options.vlc_args);
        let presenter = PlayerPresenter::start(
            move |sink| {
                VlcEngine::new(
                    sink,
                    VlcOptions {
                        args,
                        video: VideoOutput::Hwnd(video_handle),
                    },
                )
            },
            VlcClock,
            None,
            move |state| {
                *inbox.lock().unwrap() = Some(state);
                notify(target);
            },
            // No store, so nothing is restored and no request is made.
            |_| {},
        );
        match presenter {
            Ok(p) => *app.presenter.borrow_mut() = Some(p),
            Err(e) => {
                MessageBoxW(
                    Some(main),
                    &HSTRING::from(e.0),
                    &HSTRING::from(labels::APP_NAME),
                    MB_ICONERROR,
                );
                return Ok(1);
            }
        }

        DragAcceptFiles(main, true);
        app.set_open_font();
        app.layout();
        let _ = ShowWindow(main, SW_SHOW);
        SetTimer(Some(main), TIMER_CHROME, CHROME_PERIOD_MS, None);
        if options.smoke {
            *app.smoke.borrow_mut() = Some(Smoke {
                step: 0,
                deadline_us: now_us() + SMOKE_STEP_US,
                target_us: 0,
            });
        }
        app.open_paths(options.files);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        let code = app.exit_code.get();
        APP.with(|a| a.borrow_mut().take());
        Ok(code)
    }
}

/// From the player thread: tell the window a new state is waiting.
fn notify(main: isize) {
    // SAFETY: posting to a window of this process; if it is gone, the post
    // fails harmlessly.
    let _ = unsafe { PostMessageW(Some(HWND(main as _)), WM_PLAYER_STATE, WPARAM(0), LPARAM(0)) };
}

/// From a thumbnailer thread: tell the window thumbnails are waiting.
fn notify_thumbnails(main: isize) {
    // SAFETY: as in notify.
    let _ = unsafe { PostMessageW(Some(HWND(main as _)), WM_THUMBNAILS, WPARAM(0), LPARAM(0)) };
}

/// Where thumbnails are kept between runs.
fn thumbnail_cache() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map_or_else(std::env::temp_dir, PathBuf::from)
        .join("Conic")
        .join("thumbnails")
}

unsafe fn register(
    instance: HINSTANCE,
    name: PCWSTR,
    proc: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
    style: WNDCLASS_STYLES,
) -> Result<()> {
    // SAFETY: a valid class description with a static name.
    unsafe {
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style,
            lpfnWndProc: Some(proc),
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
            lpszClassName: name,
            ..Default::default()
        };
        if RegisterClassExW(&class) == 0 {
            return Err(windows::core::Error::from_thread());
        }
    }
    Ok(())
}

unsafe extern "system" fn main_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if let Some(app) = app()
        && hwnd == app.main
        && let Some(result) = app.on_main(msg, wparam, lparam)
    {
        return result;
    }
    // SAFETY: default handling.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

unsafe extern "system" fn video_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_PAINT {
        // SAFETY: painting our own window between BeginPaint and EndPaint.
        unsafe { paint_video(hwnd) };
        return LRESULT(0);
    }
    // SAFETY: default handling.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

unsafe extern "system" fn overlay_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if let Some(app) = app()
        && let Some(side) = app.side_of(hwnd)
    {
        let (x, y) = (win::x_of(lparam), win::y_of(lparam));
        match msg {
            WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
            WM_MOUSEMOVE => {
                app.overlay_move(side, x, y);
                return LRESULT(0);
            }
            WM_LBUTTONDOWN => {
                app.overlay_down(side, x, y);
                return LRESULT(0);
            }
            WM_LBUTTONUP => {
                app.overlay_up(side, x, y);
                return LRESULT(0);
            }
            WM_MOUSELEAVE => {
                app.overlay_leave(side);
                return LRESULT(0);
            }
            WM_CONTEXTMENU => {
                app.show_menu(lparam);
                return LRESULT(0);
            }
            _ => {}
        }
    }
    // SAFETY: default handling.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// Black, with the core's hint or error while there is no video.
unsafe fn paint_video(hwnd: HWND) {
    // SAFETY: see video_proc.
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let hdc = BeginPaint(hwnd, &mut ps);
        let mut rc = RECT::default();
        let _ = GetClientRect(hwnd, &mut rc);
        FillRect(hdc, &rc, HBRUSH(GetStockObject(BLACK_BRUSH).0));
        let text = app().and_then(|app| {
            let state = app.state.borrow();
            labels::video_placeholder(state.as_ref()?).map(str::to_owned)
        });
        if let Some(text) = text {
            let size = 18 * win::dpi_of(hwnd) as i32 / 96;
            let font = CreateFontW(
                -size,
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
            let old = SelectObject(hdc, font.into());
            SetBkMode(hdc, TRANSPARENT);
            SetTextColor(hdc, COLORREF(0x00B0B0B0));
            let mut wide: Vec<u16> = text.encode_utf16().collect();
            DrawTextW(
                hdc,
                &mut wide,
                &mut rc,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
            SelectObject(hdc, old);
            let _ = DeleteObject(font.into());
        }
        let _ = EndPaint(hwnd, &ps);
    }
}

impl App {
    fn send(&self, intent: PlayerIntent) {
        if let Some(p) = self.presenter.borrow().as_ref() {
            p.send(intent);
        }
    }

    fn status(&self) -> PlaybackStatus {
        self.state
            .borrow()
            .as_ref()
            .map_or(PlaybackStatus::Idle, |s| s.status)
    }

    fn dpi(&self) -> f32 {
        win::dpi_of(self.main) as f32
    }

    fn on_main(&self, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        match msg {
            WM_SIZE => self.layout(),
            WM_MOVE => self.place_overlays(),
            WM_ERASEBKGND => return Some(LRESULT(1)),
            WM_PLAYER_STATE => {
                let state = self.inbox.lock().unwrap().take();
                if let Some(state) = state {
                    self.on_state(state);
                }
            }
            WM_THUMBNAILS => self.on_thumbnails(),
            WM_NOTIFY => return self.on_notify(lparam),
            WM_COMMAND
                if wparam.0 & 0xffff == ID_OPEN_BUTTON && (wparam.0 >> 16) as u32 == BN_CLICKED =>
            {
                self.open_dialog();
            }
            WM_SETFOCUS if self.nav.borrow().screen() == Screen::Folder => {
                // SAFETY: our own window.
                unsafe {
                    let _ = SetFocus(Some(self.list.hwnd));
                }
            }
            WM_TIMER if wparam.0 == TIMER_CHROME => self.tick_chrome(),
            WM_TIMER if wparam.0 == TIMER_ANIMATE => self.tick_animate(),
            WM_KEYDOWN => {
                if !self.on_key(wparam.0 as u16) {
                    return None;
                }
            }
            WM_LBUTTONDBLCLK if self.on_player() => self.toggle_full_screen(),
            WM_MOUSEMOVE => self.chrome.borrow_mut().activity(now_us()),
            WM_CONTEXTMENU => self.show_menu(lparam),
            WM_DROPFILES => self.drop_files(HDROP(wparam.0 as _)),
            WM_DPICHANGED => {
                // SAFETY: lParam points to the suggested window rectangle.
                unsafe {
                    let r = *(lparam.0 as *const RECT);
                    let _ = SetWindowPos(
                        self.main,
                        None,
                        r.left,
                        r.top,
                        r.right - r.left,
                        r.bottom - r.top,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
                let folder = self.folder.borrow();
                let state = folder
                    .as_ref()
                    .map(|f| f.state().clone())
                    .unwrap_or_default();
                self.list.set_dpi(win::dpi_of(self.main), &state);
                self.set_open_font();
                self.layout();
            }
            WM_DESTROY => {
                // Stop the player (and libvlc's video output) while the
                // video window still exists, and the thumbnailer's threads.
                self.presenter.borrow_mut().take();
                self.folder.borrow_mut().take();
                let font = self.open_font.take();
                if !font.is_invalid() {
                    // SAFETY: the font is ours; its button is being destroyed.
                    unsafe {
                        let _ = DeleteObject(font.into());
                    }
                }
                // SAFETY: no preconditions.
                unsafe { PostQuitMessage(0) };
            }
            _ => return None,
        }
        Some(LRESULT(0))
    }

    fn on_state(&self, state: PlayerScreenState) {
        let placeholder = |s: Option<&PlayerScreenState>| {
            s.and_then(labels::video_placeholder).map(str::to_owned)
        };
        let repaint = placeholder(self.state.borrow().as_ref()) != placeholder(Some(&state));
        let title = labels::window_title(&state);
        *self.state.borrow_mut() = Some(state);
        // SAFETY: our own windows.
        unsafe {
            if self.on_player() {
                let _ = SetWindowTextW(self.main, &HSTRING::from(title));
            }
            if repaint {
                let _ = InvalidateRect(Some(self.video), None, true);
            }
        }
        self.show_open_button();
        let now = now_us();
        self.update_chrome(now);
        self.render(Side::Top);
        self.render(Side::Bottom);
        self.smoke_tick(now);
    }

    /// The video, or the list, fills the client area; the overlays follow
    /// its top and bottom, the open button its middle.
    fn layout(&self) {
        let mut rc = RECT::default();
        // SAFETY: our own windows.
        unsafe {
            let _ = GetClientRect(self.main, &mut rc);
            let _ = MoveWindow(self.video, 0, 0, rc.right, rc.bottom, true);
            let _ = MoveWindow(self.list.hwnd, 0, 0, rc.right, rc.bottom, true);
            let px = |dip: f32| (dip * self.dpi() / 96.0).round() as i32;
            let (w, h) = (px(160.0), px(32.0));
            let _ = MoveWindow(
                self.open_button,
                (rc.right - w) / 2,
                rc.bottom / 2 + px(28.0),
                w,
                h,
                true,
            );
        }
        self.list.fit_columns();
        self.place_overlays();
    }

    /// The open button's font: the system's message font at our DPI.
    fn set_open_font(&self) {
        // SAFETY: our own button; the old font is no longer used once the
        // new one is set.
        unsafe {
            let font = CreateFontW(
                -(9 * win::dpi_of(self.main) as i32 / 72),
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
                self.open_button,
                WM_SETFONT,
                Some(WPARAM(font.0 as usize)),
                Some(LPARAM(1)),
            );
            let old = self.open_font.replace(font);
            if !old.is_invalid() {
                let _ = DeleteObject(old.into());
            }
        }
    }

    /// The core says when the empty video area offers to open a file.
    fn show_open_button(&self) {
        let shown = self.on_player()
            && self
                .state
                .borrow()
                .as_ref()
                .is_some_and(|s| labels::open_action(s).is_some());
        // SAFETY: our own window.
        unsafe {
            let was = IsWindowVisible(self.open_button).as_bool();
            if shown != was {
                let _ = ShowWindow(self.open_button, if shown { SW_SHOW } else { SW_HIDE });
                if !shown && GetFocus() == self.open_button {
                    let _ = SetFocus(Some(self.main));
                }
            }
        }
    }

    fn overlay(&self, side: Side) -> &Overlay {
        match side {
            Side::Top => &self.top,
            Side::Bottom => &self.bar,
        }
    }

    fn side_of(&self, hwnd: HWND) -> Option<Side> {
        [Side::Top, Side::Bottom]
            .into_iter()
            .find(|&side| self.overlay(side).hwnd == hwnd)
    }

    /// The overlays over the top and bottom of the client area, in screen
    /// pixels.
    fn place_overlays(&self) {
        // SAFETY: our own windows.
        unsafe {
            if IsIconic(self.main).as_bool() || !IsWindowVisible(self.main).as_bool() {
                self.hide_overlays();
                return;
            }
            let mut rc = RECT::default();
            let _ = GetClientRect(self.main, &mut rc);
            let mut origin = POINT::default();
            let _ = ClientToScreen(self.main, &mut origin);
            let px = |dip: f32| ((dip * self.dpi() / 96.0).round() as i32).min(rc.bottom);
            let (top_h, bar_h) = (px(top::HEIGHT), px(bar::HEIGHT));
            let place = |side: Side, top: i32, bottom: i32| {
                let mut ui = self.overlay(side).ui.borrow_mut();
                ui.bounds = RECT {
                    left: origin.x,
                    top: origin.y + top,
                    right: origin.x + rc.right,
                    bottom: origin.y + bottom,
                };
                ui.drawn = None;
            };
            place(Side::Top, 0, top_h);
            place(Side::Bottom, rc.bottom - bar_h, rc.bottom);
            if self.chrome_shown.get() {
                for side in [Side::Top, Side::Bottom] {
                    self.render(side);
                    let _ = ShowWindow(self.overlay(side).hwnd, SW_SHOWNOACTIVATE);
                }
            }
        }
    }

    fn hide_overlays(&self) {
        for side in [Side::Top, Side::Bottom] {
            // SAFETY: our own window.
            unsafe {
                let _ = ShowWindow(self.overlay(side).hwnd, SW_HIDE);
            }
        }
    }

    /// An overlay's width in DIPs, and the DIPs per pixel scale.
    fn overlay_width(&self, side: Side) -> (f32, f32) {
        let s = self.dpi() / 96.0;
        let bounds = self.overlay(side).ui.borrow().bounds;
        ((bounds.right - bounds.left) as f32 / s, s)
    }

    /// An overlay's parts where they are now.
    fn hits(&self, side: Side) -> Vec<Hit> {
        let (width, _) = self.overlay_width(side);
        match side {
            Side::Top => top::hits(width, self.nav.borrow().can_go_back()),
            Side::Bottom => bar::hits(width),
        }
    }

    /// Run `f` with what an overlay draws from, if there is a state.
    fn with_view<R>(&self, side: Side, f: impl FnOnce(&View) -> R) -> Option<R> {
        let (hover, pressed) = {
            let ui = self.overlay(side).ui.borrow();
            (ui.hover, ui.pressed)
        };
        let state = self.state.borrow();
        let view = View {
            state: state.as_ref()?,
            now_us: now_us(),
            drag: self.drag.get(),
            hover,
            pressed,
            full_screen: self.full_screen.get(),
            can_go_back: self.nav.borrow().can_go_back(),
        };
        Some(f(&view))
    }

    fn render(&self, side: Side) {
        if !self.chrome_shown.get() {
            return;
        }
        let o = self.overlay(side);
        let bounds = o.ui.borrow().bounds;
        let dpi = self.dpi();
        let (width, _) = self.overlay_width(side);
        let key = self.with_view(side, |view| {
            let _ = o
                .surface
                .borrow_mut()
                .present(&self.gfx.d2d, o.hwnd, bounds, dpi, |rt| match side {
                    Side::Top => top::draw(rt, &self.gfx, width, view),
                    Side::Bottom => bar::draw(rt, &self.gfx, width, view),
                });
            view.redraw_key(bounds.right - bounds.left)
        });
        if key.is_some() {
            o.ui.borrow_mut().drawn = key;
        }
    }

    fn show_chrome(&self, visible: bool) {
        if self.chrome_shown.replace(visible) == visible {
            return;
        }
        if visible {
            self.place_overlays();
        } else {
            for side in [Side::Top, Side::Bottom] {
                let mut ui = self.overlay(side).ui.borrow_mut();
                ui.hover = None;
                ui.pressed = None;
            }
            self.hide_overlays();
        }
    }

    fn cursor(&self) -> POINT {
        let mut p = POINT::default();
        // SAFETY: valid out pointer.
        unsafe {
            let _ = GetCursorPos(&mut p);
        }
        p
    }

    fn cursor_over_window(&self, p: POINT) -> bool {
        // SAFETY: plain queries.
        unsafe {
            let w = WindowFromPoint(p);
            w == self.main || self.side_of(w).is_some() || GetAncestor(w, GA_ROOT) == self.main
        }
    }

    /// Every 100 ms: pointer activity, the chrome's visibility, the smoke
    /// test's deadline.
    fn tick_chrome(&self) {
        let now = now_us();
        let p = self.cursor();
        let moved = self.last_cursor.replace(p) != p;
        if moved && self.cursor_over_window(p) {
            self.chrome.borrow_mut().activity(now);
        }
        self.update_chrome(now);
        self.smoke_tick(now);
    }

    fn update_chrome(&self, now: i64) {
        if !self.on_player() {
            self.show_chrome(false);
            if self.animating.replace(false) {
                // SAFETY: our own window's timer.
                unsafe {
                    let _ = KillTimer(Some(self.main), TIMER_ANIMATE);
                }
            }
            return;
        }
        let p = self.cursor();
        let status = self.status();
        let dragging = self.drag.get().is_some();
        let over_chrome = self.chrome_shown.get()
            && [Side::Top, Side::Bottom].into_iter().any(|side| {
                // SAFETY: plain query.
                unsafe { PtInRect(&self.overlay(side).ui.borrow().bounds, p) }.as_bool()
            });
        let input = ChromeInput {
            status,
            pointer_over_chrome: over_chrome,
            interacting: dragging || self.menu_open.get(),
        };
        let (visible, hide_pointer) = {
            let mut chrome = self.chrome.borrow_mut();
            let visible = chrome.update(now, input);
            (visible, chrome.hides_pointer())
        };
        self.show_chrome(visible);
        if hide_pointer && self.cursor_over_window(p) {
            // SAFETY: no preconditions; the pointer comes back on the next
            // move, which also shows the chrome.
            unsafe { SetCursor(None) };
        }
        let animate = visible && (status == PlaybackStatus::Playing || dragging);
        if animate != self.animating.replace(animate) {
            // SAFETY: our own window's timer.
            unsafe {
                if animate {
                    SetTimer(Some(self.main), TIMER_ANIMATE, ANIMATE_PERIOD_MS, None);
                } else {
                    let _ = KillTimer(Some(self.main), TIMER_ANIMATE);
                }
            }
        }
    }

    /// Redraw the bar only when the knob's pixel or the second shown
    /// changes.
    fn tick_animate(&self) {
        if !self.chrome_shown.get() {
            return;
        }
        let width_px = {
            let b = self.bar.ui.borrow().bounds;
            b.right - b.left
        };
        let key = self.with_view(Side::Bottom, |view| view.redraw_key(width_px));
        if key.is_some() && self.bar.ui.borrow().drawn != key {
            self.render(Side::Bottom);
        }
    }

    /// A key pressed in the main window or the list. Returns whether the
    /// core's key table took it.
    fn on_key(&self, vk: u16) -> bool {
        let now = now_us();
        self.chrome.borrow_mut().activity(now);
        let key = match vk {
            v if v == VK_SPACE.0 => Key::Space,
            v if v == VK_LEFT.0 => Key::Left,
            v if v == VK_RIGHT.0 => Key::Right,
            v if v == VK_UP.0 => Key::Up,
            v if v == VK_DOWN.0 => Key::Down,
            v if v == VK_ESCAPE.0 => Key::Escape,
            v if v == VK_BACK.0 => Key::Backspace,
            v if (u16::from(b'A')..=u16::from(b'Z')).contains(&v) => Key::Letter(v as u8 as char),
            _ => return false,
        };
        // SAFETY: no preconditions.
        let mods = unsafe {
            Modifiers {
                ctrl: GetKeyState(VK_CONTROL.0 as i32) < 0,
                shift: GetKeyState(VK_SHIFT.0 as i32) < 0,
                alt: GetKeyState(VK_MENU.0 as i32) < 0,
            }
        };
        let ctx = KeyContext {
            screen: self.nav.borrow().screen(),
            full_screen: self.full_screen.get(),
        };
        let Some(action) = key_action(key, mods, ctx) else {
            return false;
        };
        match action {
            KeyAction::Player(intent) => self.send(intent),
            KeyAction::ToggleFullScreen | KeyAction::ExitFullScreen => self.toggle_full_screen(),
            KeyAction::Back => self.back(),
            KeyAction::OpenFiles => self.open_dialog(),
            KeyAction::OpenFolder => self.open_folder_dialog(),
        }
        self.update_chrome(now);
        true
    }

    /// A click on an overlay's button.
    fn act(&self, side: Side, part: Part) {
        if self.with_view(side, |view| view.enabled(part)) != Some(true) {
            return;
        }
        match part {
            Part::Back => self.back(),
            Part::More => {
                let r = self.part_on_screen(side, part);
                self.menu_at(r.right, r.bottom, TPM_RIGHTALIGN | TPM_TOPALIGN);
            }
            Part::Tracks => {
                let r = self.part_on_screen(side, part);
                self.tracks_menu(r.left, r.top);
            }
            Part::SkipBack => self.send(PlayerIntent::Skip { forward: false }),
            Part::SkipForward => self.send(PlayerIntent::Skip { forward: true }),
            Part::Previous => self.send(PlayerIntent::Previous),
            Part::Next => self.send(PlayerIntent::Next),
            Part::PlayPause => self.send(PlayerIntent::PlayPause),
            Part::Mute => self.send(PlayerIntent::ToggleMute),
            Part::FullScreen => self.toggle_full_screen(),
            Part::Seek | Part::Volume => {}
        }
    }

    /// Where a part is drawn, in screen pixels.
    fn part_on_screen(&self, side: Side, part: Part) -> RECT {
        let (_, s) = self.overlay_width(side);
        let bounds = self.overlay(side).ui.borrow().bounds;
        let Some(hit) = self.hits(side).into_iter().find(|h| h.part == part) else {
            return bounds;
        };
        let px = |dip: f32| (dip * s).round() as i32;
        RECT {
            left: bounds.left + px(hit.rect.left),
            top: bounds.top + px(hit.rect.top),
            right: bounds.left + px(hit.rect.right),
            bottom: bounds.top + px(hit.rect.bottom),
        }
    }

    /// Follow a slider drag to `x` (DIPs); the volume changes as it goes,
    /// the seek waits for the release.
    fn drag_to(&self, hits: &[Hit], x: f32) {
        let drag = match self.drag.get() {
            Some(Drag::Seek(_)) => Drag::Seek(overlay::slider_value(hits, Part::Seek, x)),
            Some(Drag::Volume(_)) => {
                let level = overlay::slider_value(hits, Part::Volume, x);
                self.send(PlayerIntent::SetVolume {
                    percent: volume_percent(level),
                });
                Drag::Volume(level)
            }
            None => return,
        };
        self.drag.set(Some(drag));
    }

    fn overlay_move(&self, side: Side, x: i32, y: i32) {
        self.chrome.borrow_mut().activity(now_us());
        let (_, s) = self.overlay_width(side);
        let (x, y) = (x as f32 / s, y as f32 / s);
        let hits = self.hits(side);
        self.drag_to(&hits, x);
        let track = {
            let mut ui = self.overlay(side).ui.borrow_mut();
            ui.hover = overlay::hit_at(&hits, x, y);
            !std::mem::replace(&mut ui.tracking_leave, true)
        };
        if track {
            let mut tme = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: self.overlay(side).hwnd,
                dwHoverTime: 0,
            };
            // SAFETY: valid struct for our own window.
            unsafe {
                let _ = TrackMouseEvent(&mut tme);
            }
        }
        self.render(side);
    }

    fn overlay_down(&self, side: Side, x: i32, y: i32) {
        let (_, s) = self.overlay_width(side);
        let (x, y) = (x as f32 / s, y as f32 / s);
        let hits = self.hits(side);
        let part = overlay::hit_at(&hits, x, y);
        let enabled = part.is_some_and(|p| self.with_view(side, |v| v.enabled(p)) == Some(true));
        // SAFETY: our own window.
        unsafe { SetCapture(self.overlay(side).hwnd) };
        match part {
            Some(Part::Seek) if enabled => {
                self.drag.set(Some(Drag::Seek(0.0)));
                self.drag_to(&hits, x);
            }
            Some(Part::Volume) if enabled => {
                self.drag.set(Some(Drag::Volume(0.0)));
                self.drag_to(&hits, x);
            }
            part => self.overlay(side).ui.borrow_mut().pressed = part,
        }
        self.update_chrome(now_us());
        self.render(side);
    }

    fn overlay_up(&self, side: Side, x: i32, y: i32) {
        let (_, s) = self.overlay_width(side);
        let (x, y) = (x as f32 / s, y as f32 / s);
        // SAFETY: no preconditions.
        unsafe {
            let _ = ReleaseCapture();
        }
        let drag = self.drag.take();
        let pressed = self.overlay(side).ui.borrow_mut().pressed.take();
        if let Some(Drag::Seek(position)) = drag {
            let length = self
                .state
                .borrow()
                .as_ref()
                .and_then(|s| s.timepoint)
                .map_or(0, |t| t.length_us);
            if length > 0 {
                self.send(PlayerIntent::SeekTo {
                    time_us: (position as f64 * length as f64) as i64,
                });
            }
        } else if let Some(part) = pressed
            && overlay::hit_at(&self.hits(side), x, y) == Some(part)
        {
            self.act(side, part);
        }
        self.render(side);
    }

    fn overlay_leave(&self, side: Side) {
        {
            let mut ui = self.overlay(side).ui.borrow_mut();
            ui.tracking_leave = false;
            ui.hover = None;
        }
        self.render(side);
    }

    fn toggle_full_screen(&self) {
        // SAFETY: our own window's style and placement.
        unsafe {
            let saved = self.restore.borrow_mut().take();
            if let Some((style, placement)) = saved {
                self.full_screen.set(false);
                SetWindowLongPtrW(self.main, GWL_STYLE, style);
                let _ = SetWindowPlacement(self.main, &placement);
                let _ = SetWindowPos(
                    self.main,
                    None,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_FRAMECHANGED,
                );
            } else {
                let style = GetWindowLongPtrW(self.main, GWL_STYLE);
                let mut placement = WINDOWPLACEMENT {
                    length: size_of::<WINDOWPLACEMENT>() as u32,
                    ..Default::default()
                };
                let _ = GetWindowPlacement(self.main, &mut placement);
                let mut info = MONITORINFO {
                    cbSize: size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                let _ = GetMonitorInfoW(
                    MonitorFromWindow(self.main, MONITOR_DEFAULTTONEAREST),
                    &mut info,
                );
                *self.restore.borrow_mut() = Some((style, placement));
                self.full_screen.set(true);
                SetWindowLongPtrW(
                    self.main,
                    GWL_STYLE,
                    style & !(WS_OVERLAPPEDWINDOW.0 as isize),
                );
                let r = info.rcMonitor;
                let _ = SetWindowPos(
                    self.main,
                    Some(HWND_TOP),
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOOWNERZORDER | SWP_FRAMECHANGED,
                );
            }
        }
        self.layout();
    }

    /// The context menu (right click, the menu key).
    fn show_menu(&self, lparam: LPARAM) {
        let (x, y) = if lparam.0 == -1 {
            let p = self.cursor();
            (p.x, p.y)
        } else {
            (win::x_of(lparam), win::y_of(lparam))
        };
        self.menu_at(x, y, TPM_LEFTALIGN | TPM_TOPALIGN);
    }

    fn tracks(&self) -> (Vec<TrackOption>, Vec<TrackOption>) {
        self.state
            .borrow()
            .as_ref()
            .map_or_else(Default::default, |s| {
                (s.audio_tracks.clone(), s.subtitle_tracks.clone())
            })
    }

    /// The window's menu, as the context menu or from the top overlay's
    /// More button: open, back, the tracks and full screen.
    fn menu_at(&self, x: i32, y: i32, align: TRACK_POPUP_MENU_FLAGS) {
        let on_player = self.on_player();
        let can_go_back = self.nav.borrow().can_go_back();
        let (audio, subtitles) = self.tracks();
        // SAFETY: a menu we build here; run_menu shows and destroys it.
        unsafe {
            let Ok(menu) = CreatePopupMenu() else {
                return;
            };
            let _ = AppendMenuW(menu, MF_STRING, ID_OPEN, &HSTRING::from(labels::OPEN_FILES));
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                ID_OPEN_FOLDER,
                &HSTRING::from(labels::OPEN_FOLDER),
            );
            if can_go_back {
                let _ = AppendMenuW(
                    menu,
                    MF_STRING,
                    ID_BACK,
                    &HSTRING::from(labels::BACK_TO_FOLDER),
                );
            }
            if on_player {
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
                add_tracks(menu, presenters::labels::AUDIO, &audio, ID_AUDIO);
                add_tracks(menu, presenters::labels::SUBTITLES, &subtitles, ID_SUBTITLE);
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
                let fs = if self.full_screen.get() {
                    labels::EXIT_FULL_SCREEN
                } else {
                    labels::FULL_SCREEN
                };
                let _ = AppendMenuW(menu, MF_STRING, ID_FULL_SCREEN, &HSTRING::from(fs));
            }
            self.run_menu(menu, x, y, align, &audio, &subtitles);
        }
    }

    /// The control bar's tracks button: audio and subtitles, over the
    /// button at `x`, `y` (its top left corner).
    fn tracks_menu(&self, x: i32, y: i32) {
        let (audio, subtitles) = self.tracks();
        // SAFETY: a menu we build here; run_menu shows and destroys it.
        unsafe {
            let Ok(menu) = CreatePopupMenu() else {
                return;
            };
            add_tracks(menu, presenters::labels::AUDIO, &audio, ID_AUDIO);
            add_tracks(menu, presenters::labels::SUBTITLES, &subtitles, ID_SUBTITLE);
            self.run_menu(
                menu,
                x,
                y,
                TPM_LEFTALIGN | TPM_BOTTOMALIGN,
                &audio,
                &subtitles,
            );
        }
    }

    /// Show `menu`, keeping the chrome up while it is open, destroy it and
    /// run the command picked.
    unsafe fn run_menu(
        &self,
        menu: HMENU,
        x: i32,
        y: i32,
        align: TRACK_POPUP_MENU_FLAGS,
        audio: &[TrackOption],
        subtitles: &[TrackOption],
    ) {
        // SAFETY: a menu the caller built; destroyed here.
        let command = unsafe {
            self.menu_open.set(true);
            let command = TrackPopupMenuEx(
                menu,
                (TPM_RETURNCMD | TPM_RIGHTBUTTON | align).0,
                x,
                y,
                self.main,
                None,
            );
            self.menu_open.set(false);
            let _ = DestroyMenu(menu);
            command.0 as usize
        };
        match command {
            ID_OPEN => self.open_dialog(),
            ID_OPEN_FOLDER => self.open_folder_dialog(),
            ID_BACK => self.back(),
            ID_FULL_SCREEN => self.toggle_full_screen(),
            c if (ID_AUDIO..ID_AUDIO + audio.len()).contains(&c) => {
                if let Some(id) = audio[c - ID_AUDIO].id.clone() {
                    self.send(PlayerIntent::SelectAudio { id });
                }
            }
            c if (ID_SUBTITLE..ID_SUBTITLE + subtitles.len()).contains(&c) => {
                self.send(PlayerIntent::SelectSubtitle {
                    id: subtitles[c - ID_SUBTITLE].id.clone(),
                });
            }
            _ => {}
        }
        self.update_chrome(now_us());
    }

    fn open_dialog(&self) {
        // SAFETY: the dialog is modal on our window; the strings outlive it.
        let paths = unsafe { pick_files(self.main) }.unwrap_or_default();
        self.play(paths);
    }

    fn open_folder_dialog(&self) {
        // SAFETY: the dialog is modal on our window.
        if let Ok(Some(dir)) = unsafe { pick_folder(self.main) } {
            self.open_folder(&dir);
        }
    }

    /// From the command line or a drop: one folder lists it, files play.
    fn open_paths(&self, paths: Vec<PathBuf>) {
        match paths.as_slice() {
            [dir] if dir.is_dir() => self.open_folder(dir),
            _ => self.play(paths),
        }
    }

    fn play(&self, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        self.send(PlayerIntent::OpenFiles { paths, start: 0 });
        self.nav.borrow_mut().media_opened();
        self.show_screen();
    }

    fn on_player(&self) -> bool {
        self.nav.borrow().screen() == Screen::Player
    }

    fn open_folder(&self, dir: &std::path::Path) {
        {
            let mut folder = self.folder.borrow_mut();
            let folder = folder.get_or_insert_with(|| {
                let inbox = self.thumbnails.clone();
                let target = self.main.0 as isize;
                let (w, h) = THUMBNAIL_SIZE;
                // Without a thumbnailer the list still works, with no
                // pictures.
                let thumbnailer =
                    Thumbnailer::new(&[], thumbnail_cache(), w, h, move |key, file| {
                        inbox.lock().unwrap().push((key, file));
                        notify_thumbnails(target);
                    })
                    .ok();
                FolderPresenter::new(thumbnailer)
            });
            folder.open(dir);
        }
        // Shared from here: the list view asks for its rows' text while it
        // shows them.
        if let Some(folder) = self.folder.borrow().as_ref() {
            self.list.show(folder.state());
        }
        self.nav.borrow_mut().folder_opened();
        self.show_screen();
    }

    /// Show the navigator's screen: the list, or the video and its bar.
    fn show_screen(&self) {
        let on_player = self.on_player();
        let title = if on_player {
            self.state
                .borrow()
                .as_ref()
                .map_or_else(|| labels::titled(""), labels::window_title)
        } else {
            let folder = self.folder.borrow();
            labels::titled(folder.as_ref().map_or("", |f| f.state().title.as_str()))
        };
        // SAFETY: our own windows.
        unsafe {
            let (show, hide) = if on_player {
                (self.video, self.list.hwnd)
            } else {
                (self.list.hwnd, self.video)
            };
            let _ = ShowWindow(show, SW_SHOW);
            let _ = ShowWindow(hide, SW_HIDE);
            let _ = SetFocus(Some(if on_player { self.main } else { self.list.hwnd }));
            let _ = SetWindowTextW(self.main, &HSTRING::from(title));
        }
        self.show_open_button();
        self.chrome.borrow_mut().activity(now_us());
        self.update_chrome(now_us());
        // Back may lead somewhere now.
        self.render(Side::Top);
    }

    /// Esc or Backspace on the player: back to the folder, if one is open.
    fn back(&self) {
        let (changed, intent) = self.nav.borrow_mut().back(self.status());
        if let Some(intent) = intent {
            self.send(intent);
        }
        if changed {
            self.show_screen();
        }
    }

    fn on_thumbnails(&self) {
        let ready = std::mem::take(&mut *self.thumbnails.lock().unwrap());
        let changed: Vec<(usize, PathBuf)> = {
            let mut folder = self.folder.borrow_mut();
            let Some(folder) = folder.as_mut() else {
                return;
            };
            ready
                .into_iter()
                .filter_map(|(key, file)| {
                    let row = folder.thumbnail_ready(key, file)?;
                    Some((row, folder.state().rows[row].thumbnail.clone()?))
                })
                .collect()
        };
        for (row, file) in changed {
            self.list.thumbnail_changed(row, &file);
        }
    }

    /// The list view's notifications.
    fn on_notify(&self, lparam: LPARAM) -> Option<LRESULT> {
        // SAFETY: WM_NOTIFY's lParam points to an NMHDR, and to the larger
        // struct its code names.
        let header = unsafe { &*(lparam.0 as *const NMHDR) };
        if header.hwndFrom != self.list.hwnd {
            return None;
        }
        match header.code {
            LVN_GETDISPINFOW => {
                // SAFETY: see above.
                let info = unsafe { &mut *(lparam.0 as *mut NMLVDISPINFOW) };
                if let Some(folder) = self.folder.borrow().as_ref() {
                    self.list.display_info(info, folder.state());
                }
            }
            LVN_GETEMPTYMARKUP => {
                // SAFETY: see above.
                let markup = unsafe { &mut *(lparam.0 as *mut NMLVEMPTYMARKUP) };
                let shown = self
                    .folder
                    .borrow()
                    .as_ref()
                    .is_some_and(|f| FolderList::empty_markup(markup, f.state()));
                return Some(LRESULT(shown as isize));
            }
            LVN_ITEMACTIVATE => {
                // SAFETY: see above.
                let item = unsafe { &*(lparam.0 as *const NMITEMACTIVATE) };
                let intent = self
                    .folder
                    .borrow()
                    .as_ref()
                    .and_then(|f| f.activate(usize::try_from(item.iItem).ok()?));
                if let Some(intent) = intent {
                    self.send(intent);
                    self.nav.borrow_mut().media_opened();
                    self.show_screen();
                }
            }
            LVN_KEYDOWN => {
                // SAFETY: see above.
                let key = unsafe { &*(lparam.0 as *const NMLVKEYDOWN) };
                self.on_key(key.wVKey);
            }
            _ => return None,
        }
        Some(LRESULT(0))
    }

    fn drop_files(&self, drop: HDROP) {
        let mut paths = Vec::new();
        // SAFETY: the HDROP from WM_DROPFILES, finished below.
        unsafe {
            let count = DragQueryFileW(drop, u32::MAX, None);
            for i in 0..count {
                let len = DragQueryFileW(drop, i, None) as usize;
                let mut buf = vec![0u16; len + 1];
                DragQueryFileW(drop, i, Some(&mut buf));
                paths.push(PathBuf::from(String::from_utf16_lossy(&buf[..len])));
            }
            DragFinish(drop);
        }
        self.open_paths(paths);
    }

    fn smoke_tick(&self, now: i64) {
        let mut guard = self.smoke.borrow_mut();
        let Some(smoke) = guard.as_mut() else {
            return;
        };
        let state = self.state.borrow();
        let (status, time, length) = match state.as_ref() {
            Some(s) => (
                s.status,
                s.timepoint.map(|t| t.time_at(now)),
                s.timepoint.map_or(0, |t| t.length_us),
            ),
            None => (PlaybackStatus::Idle, None, 0),
        };
        drop(state);
        let mut finish = None;
        if status == PlaybackStatus::Error {
            finish = Some((1, "playback error".to_owned()));
        } else {
            let advance = |smoke: &mut Smoke, what: &str| {
                eprintln!("smoke: {what}");
                smoke.step += 1;
                smoke.deadline_us = now + SMOKE_STEP_US;
            };
            match smoke.step {
                0 if status == PlaybackStatus::Playing && time.unwrap_or(0) > 500_000 => {
                    advance(smoke, "playing");
                    self.send(PlayerIntent::PlayPause);
                }
                1 if status == PlaybackStatus::Paused && length > 0 => {
                    advance(smoke, "paused");
                    smoke.target_us = length / 2;
                    self.send(PlayerIntent::SeekTo {
                        time_us: smoke.target_us,
                    });
                }
                2 if time.is_some_and(|t| (t - smoke.target_us).abs() < 1_000_000) => {
                    advance(smoke, "seeked");
                    self.send(PlayerIntent::PlayPause);
                }
                3 if status == PlaybackStatus::Playing
                    && time.is_some_and(|t| t > smoke.target_us + 500_000) =>
                {
                    eprintln!("smoke: resumed after the seek");
                    finish = Some((0, "passed".to_owned()));
                }
                _ if now > smoke.deadline_us => {
                    finish = Some((1, format!("timed out at step {} ({status:?})", smoke.step)));
                }
                _ => {}
            }
        }
        if let Some((code, what)) = finish {
            eprintln!("smoke: {what}");
            *guard = None;
            self.exit_code.set(code);
            // SAFETY: our own window; closing is handled on a later message.
            unsafe {
                let _ = PostMessageW(Some(self.main), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
    }
}

unsafe fn add_tracks(menu: HMENU, label: &str, tracks: &[TrackOption], first_id: usize) {
    // SAFETY: menus we own.
    unsafe {
        let Ok(sub) = CreatePopupMenu() else {
            return;
        };
        for (i, t) in tracks.iter().enumerate() {
            let flags = if t.selected {
                MF_STRING | MF_CHECKED
            } else {
                MF_STRING
            };
            let _ = AppendMenuW(sub, flags, first_id + i, &HSTRING::from(t.label.as_str()));
        }
        let flags = if tracks.is_empty() {
            MF_POPUP | MF_GRAYED
        } else {
            MF_POPUP
        };
        let _ = AppendMenuW(menu, flags, sub.0 as usize, &HSTRING::from(label));
    }
}

unsafe fn pick_folder(owner: HWND) -> Result<Option<PathBuf>> {
    // SAFETY: COM calls on an STA thread.
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        let options = dialog.GetOptions()?;
        dialog.SetOptions(options | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)?;
        if dialog.Show(Some(owner)).is_err() {
            return Ok(None);
        }
        let name = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let path = name.to_string().ok().map(PathBuf::from);
        win::free_co_task_mem(name.0 as _);
        Ok(path)
    }
}

unsafe fn pick_files(owner: HWND) -> Result<Vec<PathBuf>> {
    // SAFETY: COM calls on an STA thread; the filter strings outlive Show.
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        let options = dialog.GetOptions()?;
        dialog
            .SetOptions(options | FOS_ALLOWMULTISELECT | FOS_FILEMUSTEXIST | FOS_FORCEFILESYSTEM)?;
        let (media, pattern, all, any) = (
            HSTRING::from(labels::MEDIA_FILES),
            HSTRING::from(labels::MEDIA_FILE_PATTERN),
            HSTRING::from(labels::ALL_FILES),
            HSTRING::from("*.*"),
        );
        dialog.SetFileTypes(&[
            COMDLG_FILTERSPEC {
                pszName: PCWSTR(media.as_ptr()),
                pszSpec: PCWSTR(pattern.as_ptr()),
            },
            COMDLG_FILTERSPEC {
                pszName: PCWSTR(all.as_ptr()),
                pszSpec: PCWSTR(any.as_ptr()),
            },
        ])?;
        if dialog.Show(Some(owner)).is_err() {
            return Ok(Vec::new());
        }
        let items = dialog.GetResults()?;
        let mut paths = Vec::new();
        for i in 0..items.GetCount()? {
            let name = items.GetItemAt(i)?.GetDisplayName(SIGDN_FILESYSPATH)?;
            if let Ok(s) = name.to_string() {
                paths.push(PathBuf::from(s));
            }
            win::free_co_task_mem(name.0 as _);
        }
        Ok(paths)
    }
}
