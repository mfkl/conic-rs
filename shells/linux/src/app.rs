//! The player window: libadwaita's toolbar view over the video. Its top bar
//! (back, title, overflow menu) and bottom bar (seek bar, transport, tracks,
//! volume, full screen) are the chrome; they reveal and hide as the core's
//! chrome rule says. The video fills the window behind them.
//!
//! The presenter calls back on the player thread; the state goes to the
//! main loop with `MainContext::invoke` and is drawn as it is. Every string
//! and every decision (what is enabled, when the chrome shows, what a key
//! does) comes from the core; this file maps GTK input to intents.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use gtk::{gdk, gio, glib};
use player::Clock;
use player::gl::GlSurface;
use player::vlc::{VideoOutput, VlcClock, VlcEngine, VlcOptions};
use presenters::desktop::{Key, KeyAction, KeyContext, Modifiers, Navigator, key_action, labels};
use presenters::format::format_time;
use presenters::labels as names;
use presenters::{
    ChromeInput, ChromeVisibility, PlaybackStatus, PlayerIntent, PlayerPresenter,
    PlayerScreenState, TrackOption, VolumeIcon,
};

use crate::icon::{self as icon, IconView};
use crate::seekbar::SeekBar;
use crate::shots::Shots;
use crate::video::{AreaGl, GlVideo};

/// How often the chrome rule is asked.
const CHROME_PERIOD_MS: u64 = 100;

pub(crate) type UiRef = Ui;

pub struct Options {
    pub files: Vec<PathBuf>,
    pub vlc_args: Vec<String>,
    /// `--shots DIR`: walk through the screen's states, save a PNG of each.
    pub shots: Option<PathBuf>,
}

thread_local! {
    static UI: RefCell<Option<Rc<Ui>>> = const { RefCell::new(None) };
}

fn the_ui() -> Option<Rc<Ui>> {
    UI.with(|u| u.borrow().clone())
}

pub fn now_us() -> i64 {
    VlcClock.now_us()
}

pub fn run(options: Options) -> i32 {
    let app = adw::Application::builder()
        .application_id("org.videolan.Conic")
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    let options = RefCell::new(Some(options));
    let code = Rc::new(Cell::new(0));
    let exit = code.clone();
    app.connect_activate(move |app| {
        if let Some(options) = options.borrow_mut().take() {
            build(app, options, exit.clone());
        }
    });
    // Arguments are ours, already parsed: GApplication gets none.
    let status = app.run_with_args::<&str>(&[]);
    UI.with(|u| u.borrow_mut().take());
    if status != glib::ExitCode::SUCCESS {
        return 1;
    }
    code.get()
}

/// The widgets the state is drawn into.
struct Widgets {
    window: adw::ApplicationWindow,
    toolbar: adw::ToolbarView,
    header: adw::HeaderBar,
    bottom: gtk::Box,
    title: adw::WindowTitle,
    back: gtk::Button,
    more: gtk::MenuButton,
    full_screen_item: gtk::Label,
    full_screen_key: gtk::Label,
    area: gtk::GLArea,
    spinner: gtk::Spinner,
    placeholder: gtk::Label,
    open: gtk::Button,
    elapsed: gtk::Label,
    length: gtk::Label,
    seek: SeekBar,
    skip_back: gtk::Button,
    previous: gtk::Button,
    play: gtk::Button,
    play_icon: IconView,
    next: gtk::Button,
    skip_forward: gtk::Button,
    tracks: gtk::MenuButton,
    mute: gtk::Button,
    mute_icon: IconView,
    volume: gtk::Scale,
    full_screen: gtk::Button,
    full_screen_icon: IconView,
}

pub(crate) struct Ui {
    w: Widgets,
    video: Arc<GlVideo>,
    area_gl: RefCell<Option<AreaGl>>,
    area_size: Cell<(i32, i32)>,
    presenter: RefCell<Option<PlayerPresenter>>,
    state: RefCell<PlayerScreenState>,
    chrome: RefCell<ChromeVisibility>,
    nav: RefCell<Navigator>,
    /// The tracks the menu was built for.
    track_menu: RefCell<(Vec<TrackOption>, Vec<TrackOption>)>,
    over_top: Cell<bool>,
    over_bottom: Cell<bool>,
    pointer: Cell<Option<(f64, f64)>>,
    /// The elapsed text and seek bar drawn last, to redraw on change only.
    drawn: RefCell<(String, i32)>,
    pub(crate) shots: RefCell<Option<Shots>>,
    exit: Rc<Cell<i32>>,
}

/// The size of the bars' icons, and of the play button's.
const ICON: i32 = 22;
const PLAY_ICON: i32 = 26;

/// A flat round button with one of Conic's icons, named by the core.
fn icon_button(icon: &'static icons::Icon, name: &str) -> (gtk::Button, IconView) {
    let (b, view) = icon::button(icon, ICON);
    name_widget(&b, name);
    (b, view)
}

/// A control's name: its tooltip and its accessible name.
fn name_widget(w: &(impl IsA<gtk::Widget> + IsA<gtk::Accessible>), name: &str) {
    w.set_tooltip_text(Some(name));
    w.update_property(&[gtk::accessible::Property::Label(name)]);
}

/// A desktop menu item: the core's label, its shortcut (after a tab) dimmed
/// on the right.
fn menu_item(label: &str) -> (gtk::Button, gtk::Label, gtk::Label) {
    let (text, key) = label.split_once('\t').unwrap_or((label, ""));
    let text = gtk::Label::new(Some(text));
    text.set_xalign(0.0);
    text.set_hexpand(true);
    let key = gtk::Label::new(Some(key));
    key.add_css_class("dim-label");
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 24);
    row.append(&text);
    row.append(&key);
    let b = gtk::Button::new();
    b.set_child(Some(&row));
    b.add_css_class("flat");
    (b, text, key)
}

fn set_menu_item(text: &gtk::Label, key: &gtk::Label, label: &str) {
    let (t, k) = label.split_once('\t').unwrap_or((label, ""));
    text.set_label(t);
    key.set_label(k);
}

const CSS: &str = "
.conic-top, .conic-bottom { color: white; box-shadow: none; }
.conic-top { background: linear-gradient(to bottom, rgba(0,0,0,0.75), rgba(0,0,0,0)); }
.conic-bottom { background: linear-gradient(to top, rgba(0,0,0,0.8), rgba(0,0,0,0)); padding: 28px 16px 10px 16px; }
.conic-video { background: black; }
.conic-over-video { color: white; }
.conic-placeholder { font-size: 13pt; }
.conic-time { font-feature-settings: 'tnum'; font-size: 10pt; }
.conic-bar button.circular { min-width: 40px; min-height: 40px; padding: 0; }
.conic-bar button.conic-play { min-width: 52px; min-height: 52px; background: white; color: black;
  box-shadow: inset 0 0 0 3px #ff8800; }
.conic-bar popover > contents { background: rgba(28,28,28,0.96); }
.conic-bar button.conic-play:hover { background: #e6e6e6; }
.conic-bar button.conic-play:active { background: #cccccc; }
.conic-bar button.conic-play:disabled { box-shadow: inset 0 0 0 3px rgba(255,255,255,0.38); }
";

fn build(app: &adw::Application, options: Options, exit: Rc<Cell<i32>>) {
    let display = gdk::Display::default().expect("GTK has a display");
    let css = gtk::CssProvider::new();
    css.load_from_string(CSS);
    gtk::style_context_add_provider_for_display(
        &display,
        &css,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );

    // Top bar: back, title, overflow menu.
    let (back, _) = icon_button(&icons::ARROW_LEFT, names::BACK);
    let title = adw::WindowTitle::new(labels::APP_NAME, "");
    let header = adw::HeaderBar::new();
    header.pack_start(&back);
    header.set_title_widget(Some(&title));
    let (open_item, _, _) = menu_item(labels::OPEN_FILES);
    let (full_screen_button, full_screen_item, full_screen_key) = menu_item(labels::FULL_SCREEN);
    let menu = gtk::Box::new(gtk::Orientation::Vertical, 0);
    menu.append(&open_item);
    menu.append(&full_screen_button);
    let more_popover = gtk::Popover::new();
    more_popover.add_css_class("menu");
    more_popover.set_child(Some(&menu));
    let more = gtk::MenuButton::new();
    more.set_child(Some(IconView::new(&icons::MORE, ICON).widget()));
    more.set_popover(Some(&more_popover));
    name_widget(&more, names::MORE);
    header.pack_end(&more);

    // The video, and what shows over it when there is none.
    let area = gtk::GLArea::new();
    area.set_hexpand(true);
    area.set_vexpand(true);
    area.add_css_class("conic-video");
    let spinner = gtk::Spinner::new();
    spinner.set_size_request(48, 48);
    let placeholder = gtk::Label::new(None);
    placeholder.set_wrap(true);
    placeholder.set_justify(gtk::Justification::Center);
    placeholder.add_css_class("conic-placeholder");
    let open = gtk::Button::with_label(labels::OPEN_BUTTON);
    open.add_css_class("pill");
    open.add_css_class("suggested-action");
    open.set_halign(gtk::Align::Center);
    let center = gtk::Box::new(gtk::Orientation::Vertical, 18);
    center.set_halign(gtk::Align::Center);
    center.set_valign(gtk::Align::Center);
    center.add_css_class("conic-over-video");
    center.set_margin_start(24);
    center.set_margin_end(24);
    center.append(&spinner);
    center.append(&placeholder);
    center.append(&open);
    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(&area));
    overlay.add_overlay(&center);

    // Bottom bar: times over the seek bar, then the three groups.
    let elapsed = gtk::Label::new(None);
    elapsed.add_css_class("conic-time");
    let length = gtk::Label::new(None);
    length.add_css_class("conic-time");
    let times = gtk::CenterBox::new();
    times.set_start_widget(Some(&elapsed));
    times.set_end_widget(Some(&length));
    let seek = SeekBar::new(names::SEEK);

    let (skip_back, _) = icon_button(&icons::BACKWARD_10_SEC, names::BACK_10);
    let (previous, _) = icon_button(&icons::PREVIOUS, names::PREVIOUS);
    let (play, play_icon) = icon::button(&icons::PLAY, PLAY_ICON);
    name_widget(&play, presenters::format::PLAY);
    play.remove_css_class("flat");
    play.add_css_class("conic-play");
    let (next, _) = icon_button(&icons::NEXT, names::NEXT);
    let (skip_forward, _) = icon_button(&icons::FORWARD_10_SEC, names::FORWARD_10);
    let transport = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    for b in [&skip_back, &previous, &play, &next, &skip_forward] {
        b.set_valign(gtk::Align::Center);
        transport.append(b);
    }

    let tracks = gtk::MenuButton::new();
    tracks.set_child(Some(IconView::new(&icons::SUBTITLES, ICON).widget()));
    tracks.add_css_class("flat");
    tracks.add_css_class("circular");
    tracks.set_popover(Some(&gtk::Popover::new()));
    tracks.set_direction(gtk::ArrowType::Up);
    tracks.set_valign(gtk::Align::Center);
    name_widget(&tracks, names::TRACKS);

    let (mute, mute_icon) = icon_button(&icons::VOLUME_HIGH, names::MUTE);
    mute.set_valign(gtk::Align::Center);
    let volume = gtk::Scale::with_range(
        gtk::Orientation::Horizontal,
        0.0,
        player::MAX_VOLUME as f64,
        player::VOLUME_STEP as f64,
    );
    volume.set_width_request(110);
    volume.set_valign(gtk::Align::Center);
    volume.update_property(&[gtk::accessible::Property::Label(names::VOLUME)]);
    let (full_screen, full_screen_icon) = icon_button(&icons::FULLSCREEN, names::FULL_SCREEN);
    full_screen.set_valign(gtk::Align::Center);
    let right = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    right.append(&mute);
    right.append(&volume);
    right.append(&full_screen);

    let row = gtk::CenterBox::new();
    row.set_start_widget(Some(&tracks));
    row.set_center_widget(Some(&transport));
    row.set_end_widget(Some(&right));

    let bottom = gtk::Box::new(gtk::Orientation::Vertical, 2);
    bottom.append(&times);
    bottom.append(seek.widget());
    bottom.append(&row);

    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.add_bottom_bar(&bottom);
    toolbar.set_content(Some(&overlay));
    toolbar.set_extend_content_to_top_edge(true);
    toolbar.set_extend_content_to_bottom_edge(true);
    toolbar.set_top_bar_style(adw::ToolbarStyle::Flat);
    toolbar.set_bottom_bar_style(adw::ToolbarStyle::Flat);
    // The bars sit over the video: libadwaita's on-screen display look,
    // over a dark scrim.
    header.add_css_class("osd");
    header.add_css_class("conic-top");
    bottom.add_css_class("osd");
    bottom.add_css_class("conic-bottom");
    bottom.add_css_class("conic-bar");

    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title(labels::APP_NAME)
        .default_width(960)
        .default_height(600)
        .content(&toolbar)
        .build();

    let video = GlVideo::new(&display);
    let ui = Rc::new(Ui {
        w: Widgets {
            window,
            toolbar,
            header,
            bottom,
            title,
            back,
            more,
            full_screen_item,
            full_screen_key,
            area,
            spinner,
            placeholder,
            open,
            elapsed,
            length,
            seek,
            skip_back,
            previous,
            play,
            play_icon,
            next,
            skip_forward,
            tracks,
            mute,
            mute_icon,
            volume,
            full_screen,
            full_screen_icon,
        },
        video,
        area_gl: RefCell::new(None),
        area_size: Cell::new((0, 0)),
        presenter: RefCell::new(None),
        state: RefCell::new(presenters::present(&player::Player::new().model().clone())),
        chrome: RefCell::new(ChromeVisibility::new()),
        nav: RefCell::new(Navigator::default()),
        track_menu: RefCell::new((Vec::new(), Vec::new())),
        over_top: Cell::new(false),
        over_bottom: Cell::new(false),
        pointer: Cell::new(None),
        drawn: RefCell::new((String::new(), -1)),
        shots: RefCell::new(None),
        exit,
    });
    UI.with(|u| *u.borrow_mut() = Some(ui.clone()));
    connect(&ui, &open_item, &full_screen_button);

    ui.w.window.present();
    ui.render();

    let mut args = vec!["--no-video-title-show".to_owned()];
    args.extend(options.vlc_args);
    let surface: Arc<dyn GlSurface> = ui.video.clone();
    let presenter = PlayerPresenter::start(
        move |sink| {
            VlcEngine::new(
                sink,
                VlcOptions {
                    args,
                    video: VideoOutput::OpenGl(surface),
                },
            )
        },
        VlcClock,
        None,
        |state| {
            glib::MainContext::default().invoke(move || {
                if let Some(ui) = the_ui() {
                    ui.on_state(state);
                }
            });
        },
        // No store, so nothing is restored and no request is made.
        |_| {},
    );
    match presenter {
        Ok(p) => *ui.presenter.borrow_mut() = Some(p),
        Err(e) => {
            ui.w.placeholder.set_label(&e.0);
            ui.exit.set(1);
        }
    }

    if let Some(dir) = options.shots {
        *ui.shots.borrow_mut() = Some(Shots::new(dir, options.files));
    } else if !options.files.is_empty() {
        ui.open_files(options.files);
    }
}

fn connect(ui: &Rc<Ui>, open_item: &gtk::Button, full_screen_item: &gtk::Button) {
    let w = &ui.w;
    let send = |intent: PlayerIntent| {
        move |_: &gtk::Button| {
            if let Some(ui) = the_ui() {
                ui.send(intent.clone());
            }
        }
    };
    w.skip_back
        .connect_clicked(send(PlayerIntent::Skip { forward: false }));
    w.previous.connect_clicked(send(PlayerIntent::Previous));
    w.play.connect_clicked(send(PlayerIntent::PlayPause));
    w.next.connect_clicked(send(PlayerIntent::Next));
    w.skip_forward
        .connect_clicked(send(PlayerIntent::Skip { forward: true }));
    w.mute.connect_clicked(send(PlayerIntent::ToggleMute));
    w.volume.connect_change_value(|_, _, value| {
        if let Some(ui) = the_ui() {
            let percent = value.round().clamp(0.0, player::MAX_VOLUME as f64) as u32;
            ui.send(PlayerIntent::SetVolume { percent });
        }
        glib::Propagation::Proceed
    });
    w.full_screen.connect_clicked(|_| {
        if let Some(ui) = the_ui() {
            ui.toggle_full_screen();
        }
    });
    w.back.connect_clicked(|_| {
        if let Some(ui) = the_ui() {
            ui.back();
        }
    });
    w.open.connect_clicked(|_| {
        if let Some(ui) = the_ui() {
            ui.open_dialog();
        }
    });
    let more = w.more.clone();
    open_item.connect_clicked(move |_| {
        more.popdown();
        if let Some(ui) = the_ui() {
            ui.open_dialog();
        }
    });
    let more = w.more.clone();
    full_screen_item.connect_clicked(move |_| {
        more.popdown();
        if let Some(ui) = the_ui() {
            ui.toggle_full_screen();
        }
    });
    w.seek.connect_commit(|position| {
        if let Some(ui) = the_ui() {
            let length = ui.state.borrow().timepoint.map_or(0, |t| t.length_us);
            if length > 0 {
                ui.send(PlayerIntent::SeekTo {
                    time_us: (position * length as f64) as i64,
                });
            }
        }
    });
    w.window.connect_fullscreened_notify(|_| {
        if let Some(ui) = the_ui() {
            ui.render();
        }
    });

    // The video area: GL, size for libvlc, double-click for full screen.
    w.area.connect_realize(|area| {
        area.make_current();
        if area.error().is_none()
            && let Some(ui) = the_ui()
        {
            *ui.area_gl.borrow_mut() = Some(AreaGl::new());
        }
    });
    w.area.connect_unrealize(|area| {
        area.make_current();
        if let Some(ui) = the_ui()
            && let Some(mut gl) = ui.area_gl.borrow_mut().take()
        {
            gl.delete();
        }
    });
    w.area.connect_resize(|_, width, height| {
        if let Some(ui) = the_ui() {
            ui.area_size.set((width, height));
            ui.video.set_size(width.max(0) as u32, height.max(0) as u32);
        }
    });
    w.area.connect_render(|_, _| {
        if let Some(ui) = the_ui()
            && let Some(gl) = ui.area_gl.borrow().as_ref()
        {
            let (width, height) = ui.area_size.get();
            ui.video.draw(gl, width, height);
        }
        glib::Propagation::Stop
    });
    let double = gtk::GestureClick::new();
    double.connect_pressed(|_, n, _, _| {
        if n == 2
            && let Some(ui) = the_ui()
        {
            ui.toggle_full_screen();
        }
    });
    w.area.add_controller(double);

    // Pointer and keys: activity for the chrome, the core's key table.
    let motion = gtk::EventControllerMotion::new();
    motion.connect_motion(|_, x, y| {
        if let Some(ui) = the_ui() {
            // GTK repeats a motion when widgets move under a still pointer.
            if ui.pointer.replace(Some((x, y))) != Some((x, y)) {
                ui.chrome.borrow_mut().activity(now_us());
                ui.update_chrome();
            }
        }
    });
    w.window.add_controller(motion);
    for (bar, top) in [
        (w.header.clone().upcast::<gtk::Widget>(), true),
        (w.bottom.clone().upcast(), false),
    ] {
        let hover = gtk::EventControllerMotion::new();
        hover.connect_enter(move |_, _, _| {
            if let Some(ui) = the_ui() {
                if top { &ui.over_top } else { &ui.over_bottom }.set(true);
            }
        });
        hover.connect_leave(move |_| {
            if let Some(ui) = the_ui() {
                if top { &ui.over_top } else { &ui.over_bottom }.set(false);
            }
        });
        bar.add_controller(hover);
    }
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(|_, key, _, state| {
        let handled = the_ui().is_some_and(|ui| ui.on_key(key, state));
        if handled {
            glib::Propagation::Stop
        } else {
            glib::Propagation::Proceed
        }
    });
    w.window.add_controller(keys);

    // Files dropped on the window.
    let drop = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
    drop.connect_drop(|_, value, _, _| {
        let Ok(files) = value.get::<gdk::FileList>() else {
            return false;
        };
        let paths: Vec<PathBuf> = files.files().iter().filter_map(|f| f.path()).collect();
        match the_ui() {
            Some(ui) if !paths.is_empty() => {
                ui.open_files(paths);
                true
            }
            _ => false,
        }
    });
    w.window.add_controller(drop);

    // Frames: new video, the seek bar's animation, the shots' steps.
    w.window.add_tick_callback(|_, _| {
        if let Some(ui) = the_ui() {
            ui.tick();
        }
        glib::ControlFlow::Continue
    });
    glib::timeout_add_local(std::time::Duration::from_millis(CHROME_PERIOD_MS), || {
        if let Some(ui) = the_ui() {
            ui.update_chrome();
            Shots::step(&ui);
        }
        glib::ControlFlow::Continue
    });
    w.window.connect_close_request(|_| {
        // Stop the player, and libvlc's video output, while GL still works.
        if let Some(ui) = the_ui() {
            ui.presenter.borrow_mut().take();
        }
        glib::Propagation::Proceed
    });
}

impl Ui {
    pub fn send(&self, intent: PlayerIntent) {
        if let Some(p) = self.presenter.borrow().as_ref() {
            p.send(intent);
        }
    }

    pub fn state(&self) -> PlayerScreenState {
        self.state.borrow().clone()
    }

    pub fn window(&self) -> &adw::ApplicationWindow {
        &self.w.window
    }

    pub fn video(&self) -> &GlVideo {
        &self.video
    }

    pub fn tracks_menu(&self) -> gtk::Popover {
        self.w.tracks.popover().and_downcast().unwrap_or_default()
    }

    pub fn show_tracks_menu(&self, open: bool) {
        if open {
            self.w.tracks.popup();
        } else {
            self.w.tracks.popdown();
        }
    }

    pub fn set_exit_code(&self, code: i32) {
        self.exit.set(code);
    }

    pub fn open_files(&self, paths: Vec<PathBuf>) {
        self.nav.borrow_mut().media_opened();
        self.send(PlayerIntent::OpenFiles { paths, start: 0 });
    }

    fn on_state(&self, state: PlayerScreenState) {
        *self.state.borrow_mut() = state;
        self.render();
        self.update_chrome();
    }

    fn is_full_screen(&self) -> bool {
        self.w.window.is_fullscreen()
    }

    fn toggle_full_screen(&self) {
        let w = &self.w.window;
        if w.is_fullscreen() {
            w.unfullscreen();
        } else {
            w.fullscreen();
        }
    }

    fn back(&self) {
        let status = self.state.borrow().status;
        let (_, intent) = self.nav.borrow_mut().back(status);
        if let Some(intent) = intent {
            self.send(intent);
        }
        self.render();
    }

    fn open_dialog(&self) {
        let media = gtk::FileFilter::new();
        media.set_name(Some(labels::MEDIA_FILES));
        for pattern in labels::MEDIA_FILE_PATTERN.split(';') {
            media.add_pattern(pattern);
        }
        let all = gtk::FileFilter::new();
        all.set_name(Some(labels::ALL_FILES));
        all.add_pattern("*");
        let filters = gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&media);
        filters.append(&all);
        let title = labels::OPEN_FILES.split('\t').next().unwrap_or_default();
        let dialog = gtk::FileDialog::builder()
            .title(title)
            .modal(true)
            .filters(&filters)
            .default_filter(&media)
            .build();
        dialog.open_multiple(Some(&self.w.window), gio::Cancellable::NONE, |result| {
            let Ok(files) = result else {
                return;
            };
            let paths: Vec<PathBuf> = (0..files.n_items())
                .filter_map(|i| files.item(i).and_downcast::<gio::File>())
                .filter_map(|f| f.path())
                .collect();
            if let Some(ui) = the_ui()
                && !paths.is_empty()
            {
                ui.open_files(paths);
            }
        });
    }

    /// A key pressed anywhere in the window. Whether the core's key table
    /// took it.
    fn on_key(&self, keyval: gdk::Key, state: gdk::ModifierType) -> bool {
        self.chrome.borrow_mut().activity(now_us());
        let key = match keyval {
            gdk::Key::space => Key::Space,
            gdk::Key::Left => Key::Left,
            gdk::Key::Right => Key::Right,
            gdk::Key::Up => Key::Up,
            gdk::Key::Down => Key::Down,
            gdk::Key::Escape => Key::Escape,
            gdk::Key::BackSpace => Key::Backspace,
            k => match k.to_upper().to_unicode() {
                Some(c) if c.is_ascii_uppercase() => Key::Letter(c),
                _ => return false,
            },
        };
        let mods = Modifiers {
            ctrl: state.contains(gdk::ModifierType::CONTROL_MASK),
            shift: state.contains(gdk::ModifierType::SHIFT_MASK),
            alt: state.contains(gdk::ModifierType::ALT_MASK),
        };
        let ctx = KeyContext {
            screen: self.nav.borrow().screen(),
            full_screen: self.is_full_screen(),
        };
        let Some(action) = key_action(key, mods, ctx) else {
            return false;
        };
        match action {
            KeyAction::Player(intent) => self.send(intent),
            KeyAction::ToggleFullScreen | KeyAction::ExitFullScreen => self.toggle_full_screen(),
            KeyAction::Back => self.back(),
            KeyAction::OpenFiles => self.open_dialog(),
            // No folder screen on Linux yet.
            KeyAction::OpenFolder => return false,
        }
        self.update_chrome();
        true
    }

    /// Draw the latest state.
    fn render(&self) {
        let s = self.state.borrow();
        let w = &self.w;
        w.window.set_title(Some(&labels::window_title(&s)));
        w.title.set_title(if s.title.is_empty() {
            labels::APP_NAME
        } else {
            &s.title
        });
        w.title.set_subtitle(&s.queue_text);
        w.back.set_visible(self.nav.borrow().can_go_back());

        let placeholder = labels::video_placeholder(&s);
        w.placeholder.set_label(placeholder.unwrap_or_default());
        w.placeholder.set_visible(placeholder.is_some());
        let open = labels::open_action(&s);
        w.open.set_label(open.unwrap_or_default());
        w.open.set_visible(open.is_some());
        let loading = s.status == PlaybackStatus::Loading;
        w.spinner.set_visible(loading);
        w.spinner.set_spinning(loading);

        w.length.set_label(&s.length_text);
        w.seek.set_sensitive(s.can_seek);
        w.skip_back.set_sensitive(s.can_seek);
        w.skip_forward.set_sensitive(s.can_seek);
        w.previous.set_sensitive(s.can_previous);
        w.next.set_sensitive(s.can_next);
        w.play.set_sensitive(s.play_pause.enabled);
        w.play_icon.set(if s.play_pause.shows_pause {
            &icons::PAUSE
        } else {
            &icons::PLAY
        });
        name_widget(&w.play, &s.play_pause.label);

        let v = &s.volume;
        w.mute_icon.set(match v.icon {
            VolumeIcon::Muted => &icons::VOLUME_MUTE,
            VolumeIcon::Low => &icons::VOLUME_LOW,
            VolumeIcon::Medium => &icons::VOLUME_MEDIUM,
            VolumeIcon::High => &icons::VOLUME_HIGH,
        });
        name_widget(&w.mute, &v.mute_label);
        w.volume.set_value(v.percent as f64);
        w.volume
            .update_property(&[gtk::accessible::Property::ValueText(&v.label)]);

        let full = self.is_full_screen();
        let name = names::full_screen(full);
        w.full_screen_icon.set(if full {
            &icons::FULLSCREEN_EXIT
        } else {
            &icons::FULLSCREEN
        });
        name_widget(&w.full_screen, name);
        set_menu_item(
            &w.full_screen_item,
            &w.full_screen_key,
            if full {
                labels::EXIT_FULL_SCREEN
            } else {
                labels::FULL_SCREEN
            },
        );

        w.tracks
            .set_sensitive(!s.audio_tracks.is_empty() || !s.subtitle_tracks.is_empty());
        let wanted = (s.audio_tracks.clone(), s.subtitle_tracks.clone());
        if *self.track_menu.borrow() != wanted {
            w.tracks
                .set_popover(Some(&track_popover(&wanted.0, &wanted.1)));
            *self.track_menu.borrow_mut() = wanted;
        }
        drop(s);
        self.draw_time(true);
    }

    /// The elapsed time and the seek bar, at this instant; redrawn only
    /// when the second shown or the knob's pixel changes.
    fn draw_time(&self, force: bool) {
        let s = self.state.borrow();
        let now = now_us();
        let seek = &self.w.seek;
        let position = seek
            .drag()
            .or_else(|| s.timepoint.and_then(|t| t.position_at(now)));
        let elapsed_us = s.timepoint.map(|t| match seek.drag() {
            Some(drag) if t.length_us > 0 => (drag * t.length_us as f64) as i64,
            _ => t.time_at(now),
        });
        let text = elapsed_us.map(format_time).unwrap_or_default();
        let pixel = (position.unwrap_or(0.0) * seek.widget().width() as f64).round() as i32;
        let mut drawn = self.drawn.borrow_mut();
        if force || drawn.0 != text || drawn.1 != pixel {
            self.w.elapsed.set_label(&text);
            seek.set_position(position.unwrap_or(0.0), &text);
            *drawn = (text, pixel);
        }
    }

    fn tick(&self) {
        if self.video.tick() {
            self.w.area.queue_render();
        }
        let animate = self.chrome.borrow().is_visible()
            && (self.state.borrow().status == PlaybackStatus::Playing
                || self.w.seek.drag().is_some());
        if animate {
            self.draw_time(false);
        }
    }

    /// Ask the core's chrome rule, and show or hide the bars and pointer.
    fn update_chrome(&self) {
        let w = &self.w;
        let popover_open = w.more.is_active() || w.tracks.is_active();
        let input = ChromeInput {
            status: self.state.borrow().status,
            pointer_over_chrome: self.over_top.get() || self.over_bottom.get(),
            interacting: w.seek.drag().is_some() || popover_open,
        };
        let (visible, hide_pointer) = {
            let mut chrome = self.chrome.borrow_mut();
            let visible = chrome.update(now_us(), input);
            (visible, chrome.hides_pointer())
        };
        if w.toolbar.reveals_top_bars() != visible {
            w.toolbar.set_reveal_top_bars(visible);
            w.toolbar.set_reveal_bottom_bars(visible);
            if visible {
                self.draw_time(true);
            }
        }
        w.window
            .set_cursor_from_name(if hide_pointer { Some("none") } else { None });
    }
}

/// The tracks menu: audio, then subtitles, each a group of radio items.
fn track_popover(audio: &[TrackOption], subtitles: &[TrackOption]) -> gtk::Popover {
    let content = gtk::Box::new(gtk::Orientation::Vertical, 4);
    content.set_margin_start(6);
    content.set_margin_end(6);
    content.set_margin_top(6);
    content.set_margin_bottom(6);
    let section = |heading: &str, options: &[TrackOption], audio: bool| {
        if options.is_empty() {
            return;
        }
        let label = gtk::Label::new(Some(heading));
        label.set_xalign(0.0);
        label.add_css_class("heading");
        label.set_margin_top(4);
        content.append(&label);
        let mut group: Option<gtk::CheckButton> = None;
        for option in options {
            let check = gtk::CheckButton::with_label(&option.label);
            check.set_group(group.as_ref());
            check.set_active(option.selected);
            let id = option.id.clone();
            check.connect_toggled(move |check| {
                if !check.is_active() {
                    return;
                }
                if let Some(ui) = the_ui() {
                    let intent = if audio {
                        id.clone().map(|id| PlayerIntent::SelectAudio { id })
                    } else {
                        Some(PlayerIntent::SelectSubtitle { id: id.clone() })
                    };
                    if let Some(intent) = intent {
                        ui.send(intent);
                    }
                }
            });
            content.append(&check);
            group.get_or_insert(check);
        }
    };
    section(names::AUDIO, audio, true);
    section(names::SUBTITLES, subtitles, false);
    let popover = gtk::Popover::new();
    popover.set_child(Some(&content));
    popover
}
