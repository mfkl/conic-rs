//! The player window: a main window with the standard frame, a black child
//! window libvlc renders into, and the control bar as an owned layered
//! popup over the bottom of the video. Opening a folder shows its media in
//! a list view instead ([`crate::list`]); Esc goes back to it.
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
};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BLACK_BRUSH, BeginPaint, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, ClientToScreen, CreateFontW,
    DEFAULT_CHARSET, DT_CENTER, DT_SINGLELINE, DT_VCENTER, DeleteObject, DrawTextW, EndPaint,
    FF_SWISS, FW_NORMAL, FillRect, GetMonitorInfoW, GetStockObject, HBRUSH, InvalidateRect,
    MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow, OUT_DEFAULT_PRECIS, PAINTSTRUCT,
    PtInRect, SelectObject, SetBkMode, SetTextColor, TRANSPARENT, VARIABLE_PITCH,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{
    LVN_GETDISPINFOW, LVN_GETEMPTYMARKUP, LVN_ITEMACTIVATE, LVN_KEYDOWN, NMHDR, NMITEMACTIVATE,
    NMLVDISPINFOW, NMLVEMPTYMARKUP, NMLVKEYDOWN,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, SetFocus, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
    VK_BACK, VK_CONTROL, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_MENU, VK_RIGHT, VK_SHIFT, VK_SPACE, VK_UP,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    DragAcceptFiles, DragFinish, DragQueryFileW, FOS_ALLOWMULTISELECT, FOS_FILEMUSTEXIST,
    FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, HDROP, IFileOpenDialog,
    SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, Result, w};

use crate::bar::{self, Part, View};
use crate::gfx::Graphics;
use crate::layered::LayeredSurface;
use crate::list::FolderList;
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

#[derive(Default)]
struct BarUi {
    hover: Option<Part>,
    pressed: Option<Part>,
    drag: Option<f32>,
    tracking_leave: bool,
    shown: bool,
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
    bar: HWND,
    gfx: Graphics,
    surface: RefCell<LayeredSurface>,
    presenter: RefCell<Option<PlayerPresenter>>,
    inbox: Arc<Mutex<Option<PlayerScreenState>>>,
    state: RefCell<Option<PlayerScreenState>>,
    chrome: RefCell<ChromeVisibility>,
    ui: RefCell<BarUi>,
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
        register(instance, w!("ConicBar"), bar_proc, WNDCLASS_STYLES(0))?;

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
        let bar = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("ConicBar"),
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

        let list = FolderList::new(main, instance, win::dpi_of(main))?;
        let app = Rc::new(App {
            main,
            video,
            bar,
            gfx: Graphics::new()?,
            surface: RefCell::default(),
            presenter: RefCell::new(None),
            inbox: Arc::default(),
            state: RefCell::new(None),
            chrome: RefCell::default(),
            ui: RefCell::default(),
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

unsafe extern "system" fn bar_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if let Some(app) = app()
        && hwnd == app.bar
    {
        let (x, y) = (win::x_of(lparam), win::y_of(lparam));
        match msg {
            WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
            WM_MOUSEMOVE => {
                app.bar_move(x, y);
                return LRESULT(0);
            }
            WM_LBUTTONDOWN => {
                app.bar_down(x, y);
                return LRESULT(0);
            }
            WM_LBUTTONUP => {
                app.bar_up(x, y);
                return LRESULT(0);
            }
            WM_MOUSELEAVE => {
                app.bar_leave();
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
            WM_MOVE => self.place_bar(),
            WM_ERASEBKGND => return Some(LRESULT(1)),
            WM_PLAYER_STATE => {
                let state = self.inbox.lock().unwrap().take();
                if let Some(state) = state {
                    self.on_state(state);
                }
            }
            WM_THUMBNAILS => self.on_thumbnails(),
            WM_NOTIFY => return self.on_notify(lparam),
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
            }
            WM_DESTROY => {
                // Stop the player (and libvlc's video output) while the
                // video window still exists, and the thumbnailer's threads.
                self.presenter.borrow_mut().take();
                self.folder.borrow_mut().take();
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
        let now = now_us();
        self.update_chrome(now);
        self.render_bar();
        self.smoke_tick(now);
    }

    /// The video, or the list, fills the client area; the bar follows its
    /// bottom.
    fn layout(&self) {
        let mut rc = RECT::default();
        // SAFETY: our own windows.
        unsafe {
            let _ = GetClientRect(self.main, &mut rc);
            let _ = MoveWindow(self.video, 0, 0, rc.right, rc.bottom, true);
            let _ = MoveWindow(self.list.hwnd, 0, 0, rc.right, rc.bottom, true);
        }
        self.list.fit_columns();
        self.place_bar();
    }

    fn place_bar(&self) {
        // SAFETY: our own windows.
        unsafe {
            if IsIconic(self.main).as_bool() || !IsWindowVisible(self.main).as_bool() {
                let _ = ShowWindow(self.bar, SW_HIDE);
                return;
            }
            let mut rc = RECT::default();
            let _ = GetClientRect(self.main, &mut rc);
            let mut origin = POINT::default();
            let _ = ClientToScreen(self.main, &mut origin);
            let h = (bar::HEIGHT * self.dpi() / 96.0).round() as i32;
            let bounds = RECT {
                left: origin.x,
                top: origin.y + rc.bottom - h.min(rc.bottom),
                right: origin.x + rc.right,
                bottom: origin.y + rc.bottom,
            };
            let shown = {
                let mut ui = self.ui.borrow_mut();
                ui.bounds = bounds;
                ui.drawn = None;
                ui.shown
            };
            if shown {
                self.render_bar();
                let _ = ShowWindow(self.bar, SW_SHOWNOACTIVATE);
            }
        }
    }

    fn view_parts(&self) -> (RECT, Option<f32>, Option<Part>, Option<Part>, bool) {
        let ui = self.ui.borrow();
        (ui.bounds, ui.drag, ui.hover, ui.pressed, ui.shown)
    }

    fn render_bar(&self) {
        let (bounds, drag, hover, pressed, shown) = self.view_parts();
        if !shown {
            return;
        }
        let state = self.state.borrow();
        let Some(state) = state.as_ref() else {
            return;
        };
        let dpi = self.dpi();
        let width = (bounds.right - bounds.left) as f32 * 96.0 / dpi;
        let view = View {
            state,
            now_us: now_us(),
            drag,
            hover,
            pressed,
            full_screen: self.full_screen.get(),
        };
        let key = view.redraw_key(bounds.right - bounds.left);
        let _ = self
            .surface
            .borrow_mut()
            .present(&self.gfx.d2d, self.bar, bounds, dpi, |rt| {
                bar::draw(rt, &self.gfx, width, &view)
            });
        self.ui.borrow_mut().drawn = Some(key);
    }

    fn show_bar(&self, visible: bool) {
        {
            let mut ui = self.ui.borrow_mut();
            if ui.shown == visible {
                return;
            }
            ui.shown = visible;
            if !visible {
                ui.hover = None;
                ui.pressed = None;
            }
        }
        if visible {
            self.place_bar();
        } else {
            // SAFETY: our own window.
            unsafe {
                let _ = ShowWindow(self.bar, SW_HIDE);
            }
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
            w == self.main || w == self.bar || GetAncestor(w, GA_ROOT) == self.main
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
            self.show_bar(false);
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
        let (over_bar, dragging) = {
            let ui = self.ui.borrow();
            // SAFETY: plain query.
            (
                ui.shown && unsafe { PtInRect(&ui.bounds, p) }.as_bool(),
                ui.drag.is_some(),
            )
        };
        let input = ChromeInput {
            status,
            pointer_over_chrome: over_bar,
            interacting: dragging || self.menu_open.get(),
        };
        let (visible, hide_pointer) = {
            let mut chrome = self.chrome.borrow_mut();
            let visible = chrome.update(now, input);
            (visible, chrome.hides_pointer())
        };
        self.show_bar(visible);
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

    /// Redraw only when the knob's pixel or the second shown changes.
    fn tick_animate(&self) {
        let (bounds, drag, _, _, shown) = self.view_parts();
        if !shown {
            return;
        }
        let key = {
            let state = self.state.borrow();
            let Some(state) = state.as_ref() else {
                return;
            };
            View {
                state,
                now_us: now_us(),
                drag,
                hover: None,
                pressed: None,
                full_screen: false,
            }
            .redraw_key(bounds.right - bounds.left)
        };
        if self.ui.borrow().drawn != Some(key) {
            self.render_bar();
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

    fn act(&self, part: Part) {
        let state = self.state.borrow().clone();
        let Some(state) = state else {
            return;
        };
        match part {
            Part::Back if state.can_seek => self.send(PlayerIntent::Skip { forward: false }),
            Part::Forward if state.can_seek => self.send(PlayerIntent::Skip { forward: true }),
            Part::Previous if state.can_previous => self.send(PlayerIntent::Previous),
            Part::Next if state.can_next => self.send(PlayerIntent::Next),
            Part::PlayPause if state.play_pause.enabled => self.send(PlayerIntent::PlayPause),
            Part::FullScreen => self.toggle_full_screen(),
            _ => {}
        }
    }

    fn bar_scale(&self) -> (f32, f32) {
        let s = self.dpi() / 96.0;
        let bounds = self.ui.borrow().bounds;
        (s, (bounds.right - bounds.left) as f32 / s)
    }

    fn bar_move(&self, x: i32, y: i32) {
        self.chrome.borrow_mut().activity(now_us());
        let (s, width) = self.bar_scale();
        let (x, y) = (x as f32 / s, y as f32 / s);
        let track = {
            let mut ui = self.ui.borrow_mut();
            if ui.drag.is_some() {
                ui.drag = Some(bar::seek_position(width, x));
            }
            ui.hover = bar::hit(width, x, y);
            !std::mem::replace(&mut ui.tracking_leave, true)
        };
        if track {
            let mut tme = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: self.bar,
                dwHoverTime: 0,
            };
            // SAFETY: valid struct for our own window.
            unsafe {
                let _ = TrackMouseEvent(&mut tme);
            }
        }
        self.render_bar();
    }

    fn bar_down(&self, x: i32, y: i32) {
        let (s, width) = self.bar_scale();
        let (x, y) = (x as f32 / s, y as f32 / s);
        let can_seek = self.state.borrow().as_ref().is_some_and(|s| s.can_seek);
        // SAFETY: our own window.
        unsafe { SetCapture(self.bar) };
        {
            let mut ui = self.ui.borrow_mut();
            match bar::hit(width, x, y) {
                Some(Part::Seek) if can_seek => ui.drag = Some(bar::seek_position(width, x)),
                part => ui.pressed = part,
            }
        }
        self.update_chrome(now_us());
        self.render_bar();
    }

    fn bar_up(&self, x: i32, y: i32) {
        let (s, width) = self.bar_scale();
        let (x, y) = (x as f32 / s, y as f32 / s);
        // SAFETY: no preconditions.
        unsafe {
            let _ = ReleaseCapture();
        }
        let (drag, pressed) = {
            let mut ui = self.ui.borrow_mut();
            (ui.drag.take(), ui.pressed.take())
        };
        if let Some(position) = drag {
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
            && bar::hit(width, x, y) == Some(part)
        {
            self.act(part);
        }
        self.render_bar();
    }

    fn bar_leave(&self) {
        {
            let mut ui = self.ui.borrow_mut();
            ui.tracking_leave = false;
            ui.hover = None;
        }
        self.render_bar();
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

    fn show_menu(&self, lparam: LPARAM) {
        let (x, y) = if lparam.0 == -1 {
            let p = self.cursor();
            (p.x, p.y)
        } else {
            (win::x_of(lparam), win::y_of(lparam))
        };
        let on_player = self.on_player();
        let can_go_back = self.nav.borrow().can_go_back();
        let state = self.state.borrow().clone();
        let audio = state
            .as_ref()
            .map(|s| s.audio_tracks.clone())
            .unwrap_or_default();
        let subtitles = state
            .as_ref()
            .map(|s| s.subtitle_tracks.clone())
            .unwrap_or_default();
        // SAFETY: a menu we build, show and destroy here.
        let command = unsafe {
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
            self.menu_open.set(true);
            let command = TrackPopupMenuEx(
                menu,
                (TPM_RETURNCMD | TPM_RIGHTBUTTON).0,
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
        self.chrome.borrow_mut().activity(now_us());
        self.update_chrome(now_us());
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
