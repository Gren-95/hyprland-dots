//! The window: the sidebar (sidebar.rs) and the open panel: settings read
//! from and written to the Quickshell settings store, or the Network and
//! Bluetooth pages (network.rs, bluetooth.rs).

use std::collections::HashMap;
use std::time::{Duration, Instant};

use iced::keyboard as keys;
use iced::widget::{Column, Space, column, container, responsive, row, scrollable, text};
use iced::{Element, Length, Subscription, Task, Theme};

use crate::about;
use crate::appearance;
use crate::args::OpenAt;
use crate::audio;
use crate::backup;
use crate::bluetooth;
use crate::calendar;
use crate::camera;
use crate::controls;
use crate::defaultapps;
use crate::displays;
use crate::firmware;
use crate::flatpak;
use crate::gaming;
use crate::hiddenapps;
use crate::hyprpage;
use crate::idle;
use crate::keyboard;
use crate::keymapview;
use crate::locktab;
use crate::mouse;
use crate::network;
use crate::notifapps;
use crate::ocr;
use crate::onedrive;
use crate::optional;
use crate::palette;
use crate::placement;
use crate::power;
use crate::powertab::PowerTab;
use crate::privacy;
use crate::proton;
use crate::region;
use crate::reveal;
use crate::schema::{PANELS, Page, Panel, Section, all_settings};
use crate::services;
use crate::sharing;
use crate::shortcuts;
use crate::sidebar;
use crate::snapshots;
use crate::startup;
use crate::store::{Store, Value};
use crate::style;
use crate::sync;
use crate::sysunits;
use crate::themes;
use crate::thunderbolt;
use crate::ui;
use crate::units;
use crate::updates;
use crate::users;
use crate::windowrules;
use crate::windows;

/// How often the files are read again, so changes made in the shell show up.
const RELOAD_EVERY: Duration = Duration::from_secs(1);
/// Up to this many changed settings show at once on About; more start
/// collapsed (UI.md: lists stay short).
const CHANGED_SHOWN_UP_TO: usize = 3;
/// How often the open Network or Bluetooth page asks the system again.
/// How far Page Up / Page Down scroll a panel.
const PAGE_SCROLL: f32 = 400.0;
const SYSTEM_REFRESH_EVERY: Duration = Duration::from_secs(3);
pub const SEARCH_ID: &str = "search";
/// How long a revealed setting stays outlined (cleared on the next reload
/// tick after it).
const HIGHLIGHT_FOR: Duration = Duration::from_secs(4);
const SIDEBAR_WIDTH: f32 = 230.0;
/// Widest a panel's content gets; it is centred in wider windows.
const PAGE_WIDTH: f32 = 760.0;
const SIDEBAR_COMPACT_WIDTH: f32 = 64.0;
/// Below this window width the sidebar shows only icons.
const COMPACT_SIDEBAR_BELOW: f32 = 820.0;
/// Below this panel width controls go under their labels.
const STACK_BELOW: f32 = 640.0;

/// The Services panel's tabs, one per group of services.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServicesTab {
    Login,
    DefaultApps,
    Background,
    OnDemand,
    Sync,
    Optional,
    System,
}

impl ServicesTab {
    const ALL: [ServicesTab; 7] = [
        ServicesTab::Login,
        ServicesTab::DefaultApps,
        ServicesTab::Background,
        ServicesTab::OnDemand,
        ServicesTab::Sync,
        ServicesTab::Optional,
        ServicesTab::System,
    ];

    /// The tab `-p` opens: `-p sync` and `-p apps` were panels of their own.
    /// A section opened from the command line (`--section`, the launcher)
    /// is on its tab; the panel's settings sections and settings are all on
    /// the Sync tab (Message::Reveal).
    fn opened_at(at: OpenAt, page: Page) -> ServicesTab {
        let services = matches!(page, Page::Services);
        match at {
            OpenAt::Sync => ServicesTab::Sync,
            OpenAt::DefaultApps => ServicesTab::DefaultApps,
            OpenAt::Section(title) => match ServicesTab::ALL.into_iter().find(|t| t.section() == title) {
                Some(tab) => tab,
                None if services => ServicesTab::Sync,
                None => ServicesTab::Login,
            },
            OpenAt::Setting(_) if services => ServicesTab::Sync,
            _ => ServicesTab::Login,
        }
    }

    fn label(self) -> &'static str {
        match self {
            ServicesTab::Login => "At login",
            ServicesTab::DefaultApps => "Default apps",
            ServicesTab::Background => "Background",
            ServicesTab::OnDemand => "On demand",
            ServicesTab::Sync => "Sync",
            ServicesTab::Optional => "Optional",
            ServicesTab::System => "System",
        }
    }

    /// The section title, as search names it (schema.rs).
    fn section(self) -> &'static str {
        match self {
            ServicesTab::Login => "Apps at login",
            ServicesTab::DefaultApps => "Default apps",
            ServicesTab::Background => "Background services",
            ServicesTab::OnDemand => "On demand",
            ServicesTab::Sync => "Syncs",
            ServicesTab::Optional => "Optional services",
            ServicesTab::System => "System services",
        }
    }
}

/// How the window adapts to its width.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layout {
    /// The window is narrow: the sidebar shows icons only unless opened.
    pub narrow: bool,
    pub compact_sidebar: bool,
    pub sidebar_width: f32,
    pub stacked: bool,
    /// The width the page gets: the window beside the sidebar, at most PAGE_WIDTH, less its padding.
    pub page_width: f32,
}

impl Layout {
    /// `open` keeps the full sidebar (for the search field, or opened with
    /// its button), however
    /// narrow the window.
    pub fn for_width(width: f32, open: bool) -> Self {
        let narrow = width < COMPACT_SIDEBAR_BELOW;
        let compact_sidebar = narrow && !open;
        let sidebar_width = if compact_sidebar {
            SIDEBAR_COMPACT_WIDTH
        } else {
            SIDEBAR_WIDTH
        };
        let stacked = width - sidebar_width - 1.0 < STACK_BELOW;
        let padding = if stacked { 16.0 } else { 28.0 };
        Layout {
            narrow,
            compact_sidebar,
            sidebar_width,
            stacked,
            page_width: (width - sidebar_width - 1.0).min(PAGE_WIDTH) - 2.0 * padding,
        }
    }
}

pub struct App {
    panel: usize,
    store: Store,
    values: HashMap<&'static str, Value>,
    /// Text being typed into an entry, applied on Enter.
    drafts: HashMap<&'static str, String>,
    /// Slider being dragged: shown live, written once on release, and not
    /// reloaded from its file meanwhile.
    dragging: Option<&'static str>,
    /// Text in the sidebar search field.
    query: String,
    /// The full sidebar shows in a narrow window: the search field is in
    /// use, or the sidebar was opened with its button.
    sidebar_open: bool,
    /// The quick jump box, while open.
    palette: Option<palette::Palette>,
    /// The sidebar entry with the keyboard focus, while the sidebar has it.
    nav_focus: Option<usize>,
    /// The switch tree that is open, by setting file.
    open_list: Option<&'static str>,
    /// Setting a search result pointed at, outlined until the time passes.
    highlight: Option<(&'static str, Instant)>,
    /// The section a search result opened, outlined for HIGHLIGHT_FOR.
    highlight_section: Option<(&'static str, Instant)>,
    network: network::State,
    bluetooth: bluetooth::State,
    audio: audio::State,
    calendar: calendar::State,
    keyboard: keyboard::State,
    mouse: hyprpage::State,
    placement: placement::State,
    idle: idle::State,
    themes: themes::State,
    shortcuts: shortcuts::State,
    /// Keyboard shows its key binds page instead of its settings.
    shortcuts_open: bool,
    keymap: keymapview::State,
    /// Keyboard shows its keyboard map page instead of its settings.
    keymap_open: bool,
    /// The Services panel's open tab.
    services_tab: ServicesTab,
    /// The Power & lock panel's open tab.
    power_tab: PowerTab,
    lock: locktab::State,
    /// The changed settings list on About is open, and its search text.
    changed_open: bool,
    changed_query: String,
    /// The panel whose Reset asks for confirmation.
    confirm_reset: Option<usize>,
    /// A timed refresh is still running: the next tick waits for it, so a
    /// slow or hung tool cannot pile up reads.
    polling: bool,
    default_apps: defaultapps::State,
    windows: hyprpage::State,
    about: about::State,
    power: power::State,
    notif_apps: notifapps::State,
    ocr: ocr::State,
    region: region::State,
    sync: sync::State,
    window_rules: windowrules::State,
    appearance: appearance::State,
    backup: backup::State,
    sharing: sharing::State,
    flatpak: flatpak::State,
    snapshots: snapshots::State,
    firmware: firmware::State,
    thunderbolt: thunderbolt::State,
    privacy: privacy::State,
    users: users::State,
    displays: displays::State,
    camera: camera::State,
    updates: updates::State,
    hidden_apps: hiddenapps::State,
    gaming: gaming::State,
    gaming_display: hyprpage::State,
    proton: proton::State,
    services: services::State,
    startup: startup::State,
    units: units::State,
    sysunits: sysunits::State,
    optional: optional::State,
    onedrive: onedrive::State,
    /// Installed font families, loaded once at start for the Font picker.
    fonts: Vec<&'static str>,
    error: Option<String>,
}

#[derive(Debug, Clone)]
pub enum Message {
    SelectPanel(usize),
    Set(&'static str, Value),
    /// A slider moved: show the value, write it on Commit.
    Preview(&'static str, Value),
    Commit(&'static str),
    Draft(&'static str, String),
    Submit(&'static str),
    Search(String),
    /// Ctrl+F or the search glyph: put the cursor in the search field.
    FocusSearch,
    /// Open or fold the full sidebar in a narrow window.
    ShowSidebar(bool),
    /// Quick jump (palette.rs): open or close it, its typed text, go to
    /// result n.
    Palette(bool),
    PaletteQuery(String),
    PaletteGo(usize),
    /// Escape: empty the search field.
    ClearSearch,
    /// Tab: the next control in the panel. Shift+Tab: back to the sidebar.
    FocusNext,
    FocusPrevious,
    /// Up / Down: along the sidebar while it has the focus, else between the
    /// open panel's controls.
    NavStep(i32),
    /// Alt+Left: back from a page inside a panel (Key binds), else to the
    /// sidebar.
    FocusSidebar,
    /// Alt+Right: into the open panel, on its first control.
    FocusPanel,
    /// Enter on a sidebar entry: open the panel, focus its first control.
    EnterPanel(usize),
    /// Open or close a switch tree, by setting file.
    ToggleList(&'static str),
    /// A pick from a search picker that opened under its row: set it and
    /// close the picker.
    Pick(&'static str, Value),
    /// Every few seconds on a page that polls (`Page::polls`).
    Tick,
    /// Alt+Down / Alt+Up: the next or previous panel.
    PanelStep(i32),
    /// Page Down / Page Up (pages) and Home / End (true: the top).
    ScrollPage(f32),
    ScrollEdge(bool),
    /// Open or close the changed settings list on About.
    ChangedToggle,
    ChangedQuery(String),
    /// Add the typed text to a list setting (pills).
    AddPill(&'static str),
    /// Remove one item of a list setting.
    RemovePill(&'static str, usize),
    /// Open a folder chooser for a folder setting.
    Browse(&'static str),
    /// The chooser's answer; None when it was cancelled.
    Browsed(&'static str, Result<Option<String>, String>),
    /// Put a setting (every file of it) back to its default.
    Reset(&'static str),
    /// A search result: open the panel, scroll to the setting, outline it.
    Reveal(usize, &'static str),
    /// A search result: open the panel at this section.
    RevealSection(usize, &'static str),
    Reload,
    Network(network::Msg),
    Bluetooth(bluetooth::Msg),
    Audio(audio::Msg),
    Calendar(calendar::Msg),
    Keyboard(keyboard::Msg),
    Mouse(hyprpage::Msg),
    Placement(placement::Msg),
    Idle(idle::Msg),
    Themes(themes::Msg),
    Shortcuts(shortcuts::Msg),
    Keymap(keymapview::Msg),
    /// Open (true) or leave (false) Keyboard's keyboard map page.
    ShowKeymap(bool),
    /// Open (true) or leave (false) Keyboard's key binds page.
    ShowShortcuts(bool),
    ServicesTab(ServicesTab),
    PowerTab(PowerTab),
    Lock(locktab::Msg),
    /// A timed refresh finished.
    Polled,
    /// Reset every setting of a panel: the first press asks, the second
    /// does it.
    ResetPanel(usize),
    /// A saved setting was applied outside the shell, or why not.
    Applied(&'static str, Result<(), String>),
    DefaultApps(defaultapps::Msg),
    Windows(hyprpage::Msg),
    About(about::Msg),
    Power(power::Msg),
    NotifApps(notifapps::Msg),
    HiddenApps(hiddenapps::Msg),
    Ocr(ocr::Msg),
    Region(region::Msg),
    Sync(sync::Msg),
    WindowRules(windowrules::Msg),
    Appearance(appearance::Msg),
    Backup(backup::Msg),
    Sharing(sharing::Msg),
    Flatpak(flatpak::Msg),
    Snapshots(snapshots::Msg),
    Firmware(firmware::Msg),
    Thunderbolt(thunderbolt::Msg),
    Privacy(privacy::Msg),
    Users(users::Msg),
    Displays(displays::Msg),
    Camera(camera::Msg),
    Updates(updates::Msg),
    Gaming(gaming::Msg),
    GamingDisplay(hyprpage::Msg),
    Proton(proton::Msg),
    Services(services::Msg),
    Startup(startup::Msg),
    Units(units::Msg),
    SysUnits(sysunits::Msg),
    Optional(optional::Msg),
    OneDrive(onedrive::Msg),
    Fonts(Vec<&'static str>),
}

impl App {
    /// The app, and the first refresh of its panel when that shows system
    /// state.
    pub fn new(panel: usize, query: String, at: OpenAt, store: Store) -> (Self, Task<Message>) {
        let searching = !query.is_empty();
        let mut app = App {
            panel,
            store,
            values: HashMap::new(),
            drafts: HashMap::new(),
            dragging: None,
            query,
            sidebar_open: searching,
            palette: None,
            nav_focus: None,
            open_list: None,
            highlight: None,
            highlight_section: None,
            network: network::State::default(),
            bluetooth: bluetooth::State::default(),
            audio: audio::State::default(),
            calendar: calendar::State::default(),
            keyboard: keyboard::State::default(),
            mouse: hyprpage::State::default(),
            placement: placement::State::default(),
            idle: idle::State::default(),
            themes: themes::State::default(),
            shortcuts: shortcuts::State::default(),
            shortcuts_open: at == OpenAt::KeyBinds,
            keymap: keymapview::State::default(),
            keymap_open: at == OpenAt::Keymap,
            services_tab: ServicesTab::opened_at(at, PANELS[panel].page),
            power_tab: PowerTab::opened_at(at),
            lock: locktab::State::default(),
            changed_open: at == OpenAt::Changed,
            changed_query: String::new(),
            polling: false,
            confirm_reset: None,
            default_apps: defaultapps::State::default(),
            windows: hyprpage::State::default(),
            about: about::State::default(),
            power: power::State::default(),
            notif_apps: notifapps::State::default(),
            ocr: ocr::State::default(),
            region: region::State::default(),
            sync: sync::State::default(),
            window_rules: windowrules::State::default(),
            appearance: appearance::State::default(),
            backup: backup::State::default(),
            sharing: sharing::State::default(),
            flatpak: flatpak::State::default(),
            snapshots: snapshots::State::default(),
            firmware: firmware::State::default(),
            thunderbolt: thunderbolt::State::default(),
            privacy: privacy::State::default(),
            users: users::State::default(),
            displays: displays::State::default(),
            camera: camera::State::default(),
            updates: updates::State::default(),
            hidden_apps: hiddenapps::State::default(),
            gaming: gaming::State::default(),
            gaming_display: hyprpage::State::default(),
            proton: proton::State::default(),
            services: services::State::default(),
            startup: startup::State::default(),
            units: units::State::default(),
            sysunits: sysunits::State::default(),
            optional: optional::State::default(),
            onedrive: onedrive::State::default(),
            fonts: Vec::new(),
            error: None,
        };
        app.reload();
        let fonts = Task::perform(crate::system::spawn(crate::fonts::load), |f| {
            Message::Fonts(f.unwrap_or_default())
        });
        let mut tasks = vec![app.refresh_page(), fonts, reveal::show_in_sidebar(PANELS[panel].id)];
        // The changed settings close the About page.
        if at == OpenAt::Changed {
            tasks.push(Task::done(Message::ScrollEdge(false)));
        }
        // A section or setting from the command line (the launcher) is
        // scrolled to and outlined like a search result. iced runs these
        // tasks once the window is open, so the page is there to scroll.
        match at {
            OpenAt::Section(title) => tasks.push(Task::done(Message::RevealSection(panel, title))),
            OpenAt::Setting(file) => tasks.push(Task::done(Message::Reveal(panel, file))),
            _ => {}
        }
        (app, Task::batch(tasks))
    }

    /// The timed refresh of a polling page: only the parts that change on
    /// their own. A part being edited (an idle time slider, the time zone
    /// picker) would be reset by a read.
    fn poll_page(&mut self) -> Task<Message> {
        match PANELS[self.panel].page {
            Page::Power => self.power.update(power::Msg::Refresh).map(Message::Power),
            Page::DateTime => {
                self.calendar.update(calendar::Msg::Refresh);
                Task::none()
            }
            _ => self.refresh_page(),
        }
    }

    /// The Services panel's Sync tab: the scheduled syncs, then Immich,
    /// Jellyfin and OneDrive, each with its settings and its own rows.
    fn sync_tab<'a>(
        &'a self,
        mut body: Column<'a, Message>,
        panel: &'static Panel,
        layout: Layout,
    ) -> Element<'a, Message> {
        body = ui::section(body, "Syncs", services_rows(self.services.scheduled_rows()));
        for section in panel.sections {
            let extra: Vec<Element<'_, Message>> = match section.title {
                "Immich" => self
                    .sync
                    .immich_rows()
                    .into_iter()
                    .map(|r| r.map(Message::Sync))
                    .collect(),
                "OneDrive" => self
                    .onedrive
                    .rows()
                    .into_iter()
                    .map(|r| r.map(Message::OneDrive))
                    .collect(),
                _ => self
                    .sync
                    .jellyfin_rows()
                    .into_iter()
                    .map(|r| r.map(Message::Sync))
                    .collect(),
            };
            body = self.section_with(body, section, layout, extra);
        }
        if let Some(error) = &self.error {
            body = body.push(text(error).color(style::RED));
        }
        body.into()
    }

    /// Going to panel `next` stops the tests of the panel left: the camera
    /// picture, the microphone level.
    fn leave_tests(&mut self, next: usize) -> Task<Message> {
        let mut stops = Vec::new();
        if !matches!(PANELS[next].page, Page::Camera) {
            stops.push(self.camera.leave().map(Message::Camera));
        }
        if !matches!(PANELS[next].page, Page::Sound) {
            stops.push(self.audio.leave().map(Message::Audio));
        }
        Task::batch(stops)
    }

    /// Ask the system again, when the open panel shows system state.
    fn refresh_page(&mut self) -> Task<Message> {
        match PANELS[self.panel].page {
            Page::Settings => Task::none(),
            Page::Users => self.users.update(users::Msg::Load).map(Message::Users),
            Page::Displays => self.displays.update(displays::Msg::Load).map(Message::Displays),
            Page::Camera => self.camera.update(camera::Msg::Load).map(Message::Camera),
            Page::Updates => Task::batch([
                self.updates.update(updates::Msg::Load).map(Message::Updates),
                self.snapshots.update(snapshots::Msg::Load).map(Message::Snapshots),
            ]),
            Page::Services => Task::batch([
                self.services.update(services::Msg::Refresh).map(Message::Services),
                self.sync.update(sync::Msg::Load).map(Message::Sync),
                self.onedrive.update(onedrive::Msg::Load).map(Message::OneDrive),
                self.default_apps
                    .update(defaultapps::Msg::Load)
                    .map(Message::DefaultApps),
                self.units.update(units::Msg::Load).map(Message::Units),
                self.startup.update(startup::Msg::Load).map(Message::Startup),
                self.sysunits.update(sysunits::Msg::Load).map(Message::SysUnits),
                self.optional.update(optional::Msg::Load).map(Message::Optional),
            ]),
            Page::Gaming => Task::batch([
                self.gaming.update(gaming::Msg::Refresh).map(Message::Gaming),
                self.gaming_display
                    .update(hyprpage::Msg::Load, gaming::DISPLAY)
                    .map(Message::GamingDisplay),
                self.proton.update(proton::Msg::Load).map(Message::Proton),
            ]),
            Page::Launcher => self.hidden_apps.update(hiddenapps::Msg::Load).map(Message::HiddenApps),
            Page::Recording => self.ocr.update(ocr::Msg::Load).map(Message::Ocr),
            Page::Sharing => self.sharing.update(sharing::Msg::Refresh).map(Message::Sharing),
            Page::Privacy => Task::batch([
                self.flatpak.update(flatpak::Msg::Load).map(Message::Flatpak),
                self.thunderbolt
                    .update(thunderbolt::Msg::Load)
                    .map(Message::Thunderbolt),
            ]),
            Page::Notifications => {
                self.notif_apps.update(notifapps::Msg::Load);
                Task::none()
            }
            Page::Network => self.network.update(network::Msg::Refresh).map(Message::Network),
            Page::Bluetooth => self.bluetooth.update(bluetooth::Msg::Refresh).map(Message::Bluetooth),
            Page::Sound => self.audio.update(audio::Msg::Refresh).map(Message::Audio),
            Page::DateTime => {
                self.calendar.update(calendar::Msg::Refresh);
                self.region.update(region::Msg::Load).map(Message::Region)
            }
            Page::Keyboard if self.shortcuts_open => {
                self.shortcuts.update(shortcuts::Msg::Load).map(Message::Shortcuts)
            }
            Page::Keyboard if self.keymap_open => self.keymap.update(keymapview::Msg::Load).map(Message::Keymap),
            Page::Keyboard => self.keyboard.update(keyboard::Msg::Load).map(Message::Keyboard),
            Page::Mouse => self
                .mouse
                .update(hyprpage::Msg::Load, mouse::SECTIONS)
                .map(Message::Mouse),
            Page::Bar => self.placement.update(placement::Msg::Refresh).map(Message::Placement),
            Page::Appearance => Task::batch([
                self.themes.update(themes::Msg::Load).map(Message::Themes),
                self.appearance.update(appearance::Msg::Load).map(Message::Appearance),
            ]),
            Page::Windows => Task::batch([
                self.windows
                    .update(hyprpage::Msg::Load, windows::SECTIONS)
                    .map(Message::Windows),
                self.window_rules
                    .update(windowrules::Msg::Load)
                    .map(Message::WindowRules),
            ]),
            Page::About => self.about.update(about::Msg::Load).map(Message::About),
            Page::Power => Task::batch([
                self.power.update(power::Msg::Refresh).map(Message::Power),
                self.idle.update(idle::Msg::Load).map(Message::Idle),
                self.firmware.update(firmware::Msg::Load).map(Message::Firmware),
                // The lock bind's keys, on the Lock screen tab.
                self.shortcuts.update(shortcuts::Msg::Load).map(Message::Shortcuts),
            ]),
        }
    }

    fn reload(&mut self) {
        for (file, kind, default) in all_settings().flat_map(|s| s.files()) {
            if self.dragging == Some(file) {
                continue;
            }
            let value = self.store.read(file, kind).unwrap_or(default);
            self.values.insert(file, value);
        }
    }

    fn text_of(&self, file: &'static str) -> String {
        match self.values.get(file) {
            Some(Value::Text(t)) => t.clone(),
            _ => String::new(),
        }
    }

    /// Save a setting; the returned task applies it outside the shell
    /// where needed (Hyprland, GTK, a script) and reports a failure.
    fn write(&mut self, file: &'static str, value: Value) -> Task<Message> {
        match self.store.write(file, &value) {
            Ok(()) => {
                self.values.insert(file, value);
                self.error = None;
                let work = crate::system::after_write(file);
                if work.is_empty() {
                    return Task::none();
                }
                Task::perform(
                    crate::system::spawn(move || crate::system::after_write_result(work)),
                    move |r| Message::Applied(file, r.unwrap_or_else(|| Err("stopped unexpectedly".into()))),
                )
            }
            Err(e) => {
                self.error = Some(format!("Could not save {file}: {e}"));
                Task::none()
            }
        }
    }

    pub fn title(&self) -> String {
        format!("Settings — {}", PANELS[self.panel].title)
    }

    pub fn theme(&self) -> Theme {
        style::theme(style::accent(
            &self.text_of("accent-primary"),
            &self.text_of("accent-auto-hex"),
        ))
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let keys = iced::event::listen_with(key_message);
        let mut subscriptions = vec![iced::time::every(RELOAD_EVERY).map(|_| Message::Reload), keys];
        // Keys light up on the keyboard map while it is open.
        if self.keymap_open {
            subscriptions.push(iced::event::listen_with(physical_key_message));
            // The keyboards too, so keys Hyprland takes (binds, media keys, Fn combinations) light up as well.
            subscriptions.push(
                iced::Subscription::run(crate::evdev::presses)
                    .map(|(code, down)| Message::Keymap(keymapview::Msg::Physical(code, down))),
            );
        }
        // A display change counts down to its undo, panel open or not.
        if self.displays.counting() {
            subscriptions
                .push(iced::time::every(Duration::from_secs(1)).map(|_| Message::Displays(displays::Msg::Second)));
        }
        if PANELS[self.panel].page.polls() {
            subscriptions.push(iced::time::every(SYSTEM_REFRESH_EVERY).map(|_| Message::Tick));
        }
        Subscription::batch(subscriptions)
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::SelectPanel(i) => {
                let leave = self.leave_tests(i);
                // Power & lock opens on its first tab.
                if i != self.panel {
                    self.power_tab = PowerTab::Battery;
                }
                self.panel = i;
                self.confirm_reset = None;
                self.shortcuts_open = false;
                self.keymap_open = false;
                self.nav_focus = None;
                self.open_list = None;
                // The results stay in a full sidebar; a compact one folds
                // back to give the panel its room.
                self.sidebar_open = false;
                let shown = reveal::show_in_sidebar(PANELS[i].id);
                return Task::batch([leave, self.refresh_page(), shown]);
            }
            Message::ServicesTab(tab) => self.services_tab = tab,
            Message::PowerTab(tab) => self.power_tab = tab,
            Message::Lock(locktab::Msg::ChangeShortcut) => {
                // Keyboard's key binds page, on the lock bind's editor.
                if let Some(i) = crate::schema::panel_index("keyboard") {
                    let open = self.update(Message::SelectPanel(i));
                    self.shortcuts.select_lock();
                    let binds = self.update(Message::ShowShortcuts(true));
                    return Task::batch([open, binds]);
                }
            }
            Message::Lock(msg) => return self.lock.update(msg).map(Message::Lock),
            Message::Network(msg) => return self.network.update(msg).map(Message::Network),
            Message::Bluetooth(msg) => return self.bluetooth.update(msg).map(Message::Bluetooth),
            Message::Audio(msg) => return self.audio.update(msg).map(Message::Audio),
            Message::Calendar(msg) => self.calendar.update(msg),
            Message::Keyboard(msg) => return self.keyboard.update(msg).map(Message::Keyboard),
            Message::Mouse(msg) => return self.mouse.update(msg, mouse::SECTIONS).map(Message::Mouse),
            Message::Placement(msg) => return self.placement.update(msg).map(Message::Placement),
            Message::Idle(msg) => return self.idle.update(msg).map(Message::Idle),
            Message::Themes(msg) => return self.themes.update(msg).map(Message::Themes),
            Message::Shortcuts(msg) => return self.shortcuts.update(msg).map(Message::Shortcuts),
            // A bind with modifiers opens in the key binds editor.
            Message::Keymap(keymapview::Msg::EditBind(combo)) => {
                self.keymap_open = false;
                self.shortcuts.select_combo(combo);
                return self.update(Message::ShowShortcuts(true));
            }
            Message::Keymap(msg) => return self.keymap.update(msg).map(Message::Keymap),
            Message::ShowKeymap(open) => {
                self.keymap_open = open;
                self.shortcuts_open = false;
                return self.refresh_page().chain(iced::widget::operation::snap_to(
                    PANELS[self.panel].id,
                    iced::widget::scrollable::RelativeOffset::START,
                ));
            }
            Message::ShowShortcuts(open) => {
                self.shortcuts_open = open;
                return self.refresh_page().chain(iced::widget::operation::snap_to(
                    PANELS[self.panel].id,
                    iced::widget::scrollable::RelativeOffset::START,
                ));
            }
            Message::DefaultApps(msg) => return self.default_apps.update(msg).map(Message::DefaultApps),
            Message::Windows(msg) => return self.windows.update(msg, windows::SECTIONS).map(Message::Windows),
            Message::About(msg) => return self.about.update(msg).map(Message::About),
            Message::Power(msg) => return self.power.update(msg).map(Message::Power),
            Message::NotifApps(msg) => self.notif_apps.update(msg),
            Message::HiddenApps(msg) => return self.hidden_apps.update(msg).map(Message::HiddenApps),
            Message::Ocr(msg) => return self.ocr.update(msg).map(Message::Ocr),
            Message::Region(msg) => return self.region.update(msg).map(Message::Region),
            Message::Sync(msg) => return self.sync.update(msg).map(Message::Sync),
            Message::WindowRules(msg) => return self.window_rules.update(msg).map(Message::WindowRules),
            Message::Appearance(msg) => return self.appearance.update(msg).map(Message::Appearance),
            Message::Backup(msg) => {
                // An import changed the store: show its values.
                if matches!(msg, backup::Msg::Applied(Ok(()))) {
                    self.reload();
                }
                return self.backup.update(msg).map(Message::Backup);
            }
            Message::Sharing(sharing::Msg::OpenNetwork) => {
                if let Some(i) = crate::schema::panel_index("network") {
                    return self.update(Message::SelectPanel(i));
                }
            }
            Message::Sharing(msg) => return self.sharing.update(msg).map(Message::Sharing),
            Message::Flatpak(msg) => return self.flatpak.update(msg).map(Message::Flatpak),
            Message::Snapshots(msg) => return self.snapshots.update(msg).map(Message::Snapshots),
            Message::Firmware(msg) => return self.firmware.update(msg).map(Message::Firmware),
            Message::Thunderbolt(msg) => return self.thunderbolt.update(msg).map(Message::Thunderbolt),
            Message::Privacy(msg) => return self.privacy.update(msg).map(Message::Privacy),
            Message::Users(msg) => return self.users.update(msg).map(Message::Users),
            Message::Displays(msg) => return self.displays.update(msg).map(Message::Displays),
            Message::Camera(msg) => return self.camera.update(msg).map(Message::Camera),
            Message::Updates(msg) => return self.updates.update(msg).map(Message::Updates),
            Message::Gaming(gaming::Msg::OpenBluetooth) => {
                if let Some(i) = crate::schema::panel_index("bluetooth") {
                    return self.update(Message::SelectPanel(i));
                }
            }
            Message::Gaming(msg) => return self.gaming.update(msg).map(Message::Gaming),
            Message::Services(msg) => return self.services.update(msg).map(Message::Services),
            Message::Startup(msg) => return self.startup.update(msg).map(Message::Startup),
            Message::Units(msg) => return self.units.update(msg).map(Message::Units),
            Message::SysUnits(msg) => return self.sysunits.update(msg).map(Message::SysUnits),
            Message::Optional(msg) => return self.optional.update(msg).map(Message::Optional),
            Message::OneDrive(msg) => return self.onedrive.update(msg).map(Message::OneDrive),
            Message::Proton(msg) => return self.proton.update(msg).map(Message::Proton),
            Message::GamingDisplay(msg) => {
                return self
                    .gaming_display
                    .update(msg, gaming::DISPLAY)
                    .map(Message::GamingDisplay);
            }
            Message::Search(query) => {
                self.query = query;
                self.sidebar_open = true;
            }
            Message::ShowSidebar(open) => self.sidebar_open = open,
            Message::Palette(true) => {
                self.palette = Some(palette::Palette::default());
                return iced::widget::operation::focus(palette::INPUT_ID);
            }
            Message::Palette(false) => self.palette = None,
            Message::PaletteQuery(query) => {
                self.palette = Some(palette::Palette { query, selected: 0 });
            }
            Message::PaletteGo(i) => {
                let target = self
                    .palette
                    .take()
                    .and_then(|p| palette::targets(&p.query).get(i).copied());
                if let Some(t) = target {
                    return self.update(t.message());
                }
            }
            Message::FocusSearch => {
                self.sidebar_open = true;
                return iced::widget::operation::focus(SEARCH_ID);
            }
            Message::FocusNext => {
                self.nav_focus = None;
                return crate::focus::next(PANELS[self.panel].id);
            }
            Message::FocusPrevious => {
                self.nav_focus = Some(self.panel);
                return crate::focus::focus_id(crate::focus::nav_id(PANELS[self.panel].id));
            }
            Message::NavStep(step) => {
                if let Some(p) = &mut self.palette {
                    p.step(step);
                    return Task::none();
                }
                if let Some(i) = self.nav_focus {
                    let next = (i as i32 + step).rem_euclid(PANELS.len() as i32) as usize;
                    self.nav_focus = Some(next);
                    return crate::focus::focus_id(crate::focus::nav_id(PANELS[next].id));
                }
                let panel = PANELS[self.panel].id;
                return if step > 0 {
                    crate::focus::next(panel)
                } else {
                    crate::focus::previous(panel)
                };
            }
            Message::FocusSidebar => {
                if self.shortcuts_open {
                    return self.update(Message::ShowShortcuts(false));
                }
                if self.keymap_open {
                    return self.update(Message::ShowKeymap(false));
                }
                return self.update(Message::FocusPrevious);
            }
            Message::FocusPanel => {
                self.nav_focus = None;
                return crate::focus::first(PANELS[self.panel].id);
            }
            Message::Tick if self.polling => {}
            Message::Tick => {
                self.polling = true;
                return self.poll_page().chain(Task::done(Message::Polled));
            }
            Message::Polled => self.polling = false,
            Message::ResetPanel(i) if self.confirm_reset != Some(i) => self.confirm_reset = Some(i),
            Message::ResetPanel(i) => {
                self.confirm_reset = None;
                let mut tasks = Vec::new();
                for setting in PANELS[i].sections.iter().flat_map(|s| s.settings.iter()) {
                    for (file, _, default) in setting.files() {
                        self.drafts.remove(file);
                        tasks.push(self.write(file, default));
                    }
                }
                return Task::batch(tasks);
            }
            Message::Pick(file, value) => {
                self.open_list = None;
                return self.update(Message::Set(file, value));
            }
            Message::ToggleList(file) => {
                self.open_list = if self.open_list == Some(file) { None } else { Some(file) };
            }
            Message::EnterPanel(i) => {
                let open = self.update(Message::SelectPanel(i));
                return open.chain(crate::focus::first(PANELS[i].id));
            }
            Message::PanelStep(step) => {
                let count = PANELS.len() as i32;
                let next = (self.panel as i32 + step).rem_euclid(count) as usize;
                return self.update(Message::SelectPanel(next));
            }
            Message::ScrollPage(pages) => {
                let offset = iced::widget::scrollable::AbsoluteOffset {
                    x: 0.0,
                    y: pages * PAGE_SCROLL,
                };
                return iced::widget::operation::scroll_by(PANELS[self.panel].id, offset);
            }
            Message::ChangedToggle => self.changed_open = !self.changed_open,
            Message::ChangedQuery(q) => self.changed_query = q,
            Message::ScrollEdge(top) => {
                let y = if top { 0.0 } else { 1.0 };
                return iced::widget::operation::snap_to(
                    PANELS[self.panel].id,
                    iced::widget::scrollable::RelativeOffset { x: None, y: Some(y) },
                );
            }
            Message::ClearSearch => {
                if self.palette.take().is_some() {
                    return Task::none();
                }
                if self.network.dialog().is_some() {
                    return self.update(Message::Network(network::Msg::HiddenDialog(false)));
                }
                self.query.clear();
                self.sidebar_open = false;
            }
            Message::Set(file, value) => {
                // A pick from a search picker ends its search.
                self.drafts.remove(file);
                return self.write(file, value);
            }
            Message::Applied(_, Ok(())) => {}
            Message::Applied(file, Err(e)) => {
                self.error = Some(format!("Saved {file}, but could not apply it now: {e}"));
            }
            Message::Fonts(fonts) => self.fonts = fonts,
            Message::Browse(file) => {
                let picture = all_settings().any(|s| {
                    s.file == file && matches!(s.control, crate::schema::Control::Folder { picture: true, .. })
                });
                let current = match self.values.get(file) {
                    Some(Value::Text(t)) => t.clone(),
                    _ => String::new(),
                };
                let args = if picture {
                    vec![
                        "--file-selection".into(),
                        "--title=Choose a picture".into(),
                        "--file-filter=Pictures | *.jpg *.jpeg *.png *.webp".into(),
                        format!("--filename={current}"),
                    ]
                } else {
                    vec![
                        "--file-selection".into(),
                        "--directory".into(),
                        "--title=Choose a folder".into(),
                        format!("--filename={}/", current.trim_end_matches('/')),
                    ]
                };
                return Task::perform(crate::system::pick(args), move |r| Message::Browsed(file, r));
            }
            Message::Browsed(file, Ok(Some(path))) => {
                self.drafts.remove(file);
                return self.write(file, Value::Text(path));
            }
            Message::Browsed(_, Ok(None)) => {}
            Message::Browsed(_, Err(e)) => self.error = Some(e),
            Message::AddPill(file) => {
                let typed = self.drafts.remove(file).unwrap_or_default();
                let item = typed.trim();
                if let (false, Some(Value::Json(list))) = (item.is_empty(), self.values.get(file)) {
                    let mut items = list.as_array().cloned().unwrap_or_default();
                    if !items.iter().any(|v| v.as_str() == Some(item)) {
                        items.push(serde_json::Value::String(item.to_string()));
                    }
                    return self.write(file, Value::Json(serde_json::Value::Array(items)));
                }
            }
            Message::RemovePill(file, index) => {
                if let Some(Value::Json(list)) = self.values.get(file) {
                    let mut items = list.as_array().cloned().unwrap_or_default();
                    if index < items.len() {
                        items.remove(index);
                    }
                    return self.write(file, Value::Json(serde_json::Value::Array(items)));
                }
            }
            Message::Reset(file) => {
                if let Some(setting) = all_settings().find(|s| s.file == file) {
                    let mut tasks = Vec::new();
                    for (file, _, default) in setting.files() {
                        self.drafts.remove(file);
                        tasks.push(self.write(file, default));
                    }
                    return Task::batch(tasks);
                }
            }
            Message::Preview(file, value) => {
                self.dragging = Some(file);
                self.values.insert(file, value);
            }
            Message::Commit(file) => {
                self.dragging = None;
                if let Some(value) = self.values.get(file).cloned() {
                    return self.write(file, value);
                }
            }
            Message::Draft(file, draft) => {
                self.drafts.insert(file, draft);
            }
            Message::Submit(file) => {
                if let Some(draft) = self.drafts.remove(file) {
                    return self.write(file, Value::Text(draft.trim().to_string()));
                }
            }
            Message::Reveal(panel, file) => {
                let leave = self.leave_tests(panel);
                let moved = panel != self.panel;
                self.panel = panel;
                // The Services panel's settings are all on its Sync tab.
                if matches!(PANELS[panel].page, Page::Services) {
                    self.services_tab = ServicesTab::Sync;
                }
                if matches!(PANELS[panel].page, Page::Power) {
                    self.power_tab = PowerTab::opened_at(OpenAt::Setting(file));
                }
                self.sidebar_open = false;
                self.highlight = Some((file, Instant::now()));
                // A page that shows system state reads it, as when opened
                // from the sidebar.
                let refresh = if moved { self.refresh_page() } else { Task::none() };
                return Task::batch([
                    leave,
                    refresh,
                    reveal::reveal(PANELS[panel].id, file),
                    reveal::show_in_sidebar(PANELS[panel].id),
                ]);
            }
            Message::RevealSection(panel, title) => {
                let open = self.update(Message::SelectPanel(panel));
                if matches!(PANELS[panel].page, Page::Services) {
                    self.services_tab = ServicesTab::opened_at(OpenAt::Section(title), Page::Services);
                }
                if matches!(PANELS[panel].page, Page::Power) {
                    self.power_tab = PowerTab::opened_at(OpenAt::Section(title));
                }
                self.highlight_section = Some((title, Instant::now()));
                return open.chain(reveal::reveal_section(PANELS[panel].id, title));
            }
            Message::Reload => {
                self.reload();
                if self
                    .highlight
                    .is_some_and(|(_, since)| since.elapsed() >= HIGHLIGHT_FOR)
                {
                    self.highlight = None;
                }
                if self
                    .highlight_section
                    .is_some_and(|(_, since)| since.elapsed() >= HIGHLIGHT_FOR)
                {
                    self.highlight_section = None;
                }
            }
        }
        Task::none()
    }

    pub fn view(&self) -> Element<'_, Message> {
        ui::outline_section(self.highlight_section.map(|(title, _)| title));
        responsive(move |size| {
            let layout = Layout::for_width(size.width, self.sidebar_open);
            let divider = container(Space::new())
                .width(1)
                .height(Length::Fill)
                .style(style::divider);
            let base: Element<'_, Message> = row![
                sidebar::view(self.panel, &self.query, layout),
                divider,
                self.panel_view(&PANELS[self.panel], layout)
            ]
            .into();
            // A panel's dialog covers the whole window.
            let base = match (PANELS[self.panel].page, self.network.dialog()) {
                (Page::Network, Some(dialog)) => ui::modal(
                    base,
                    dialog.map(Message::Network),
                    Message::Network(network::Msg::HiddenDialog(false)),
                ),
                _ => base,
            };
            // The quick jump box covers everything.
            match &self.palette {
                Some(p) => ui::modal(base, p.view(), Message::Palette(false)),
                None => base,
            }
        })
        .into()
    }

    fn panel_view(&self, panel: &'static Panel, layout: Layout) -> Element<'_, Message> {
        let content: Element<'_, Message> = match panel.page {
            Page::Settings => {
                let mut body = page_column(panel.title, layout);
                for section in panel.sections {
                    body = self.section(body, section, layout);
                }
                if let Some(error) = &self.error {
                    body = body.push(text(error).color(style::RED));
                }
                body.into()
            }
            Page::Services => {
                // Five groups would make one long page: tabs show one at a time.
                let optional = self.optional.rows();
                let tabs = ServicesTab::ALL
                    .iter()
                    .filter(|t| **t != ServicesTab::Optional || optional.is_some())
                    .map(|t| (t.label(), *t == self.services_tab, Message::ServicesTab(*t)))
                    .collect();
                let body = page_column(panel.title, layout).push(ui::tabs(tabs));
                let tab = match self.services_tab {
                    ServicesTab::Optional if optional.is_none() => ServicesTab::Login,
                    tab => tab,
                };
                match tab {
                    ServicesTab::DefaultApps => {
                        let apps = self.default_apps.view(Column::new().spacing(10));
                        body.push(Element::from(apps).map(Message::DefaultApps)).into()
                    }
                    ServicesTab::Sync => self.sync_tab(body, panel, layout),
                    _ => {
                        let rows: Vec<Element<'_, Message>> = match tab {
                            ServicesTab::Login => self
                                .startup
                                .rows()
                                .into_iter()
                                .map(|r| r.map(Message::Startup))
                                .collect(),
                            ServicesTab::Background => self
                                .units
                                .own_rows()
                                .into_iter()
                                .map(|r| r.map(Message::Units))
                                .collect(),
                            ServicesTab::OnDemand => services_rows(self.services.on_demand_rows()),
                            ServicesTab::Optional => optional
                                .unwrap_or_default()
                                .into_iter()
                                .map(|r| r.map(Message::Optional))
                                .collect(),
                            ServicesTab::System => {
                                let mut rows: Vec<Element<'_, Message>> = self
                                    .sysunits
                                    .rows()
                                    .into_iter()
                                    .map(|r| r.map(Message::SysUnits))
                                    .collect();
                                rows.extend(self.units.system_rows().into_iter().map(|r| r.map(Message::Units)));
                                rows
                            }
                            // The two above build their own page.
                            ServicesTab::DefaultApps | ServicesTab::Sync => Vec::new(),
                        };
                        ui::section(body, tab.section(), rows).into()
                    }
                }
            }
            Page::Gaming => {
                let mut body = page_column(panel.title, layout);
                let switch = self.gaming.rows().into_iter().map(|r| r.map(Message::Gaming)).collect();
                body = ui::section(body, "Game mode", switch);
                let pads = self
                    .gaming
                    .controller_rows()
                    .into_iter()
                    .map(|r| r.map(Message::Gaming))
                    .collect();
                body = ui::section(body, "Controllers", pads);
                // Not everyone has Steam: no section without it.
                if self.proton.has_steam() {
                    let proton = self.proton.rows().into_iter().map(|r| r.map(Message::Proton)).collect();
                    body = ui::section(body, "Steam", proton);
                }
                for section in panel.sections {
                    body = self.section(body, section, layout);
                }
                let display = Element::from(self.gaming_display.view(Column::new().spacing(10), gaming::DISPLAY))
                    .map(Message::GamingDisplay);
                body.push(display).into()
            }
            Page::Launcher => {
                let mut body = page_column(panel.title, layout);
                for section in panel.sections {
                    body = self.section(body, section, layout);
                }
                let hidden = self
                    .hidden_apps
                    .rows()
                    .into_iter()
                    .map(|r| r.map(Message::HiddenApps))
                    .collect();
                body = ui::section(body, "Hidden apps", hidden);
                if let Some(error) = &self.error {
                    body = body.push(text(error).color(style::RED));
                }
                body.into()
            }
            Page::DateTime => {
                let mut body = page_column(panel.title, layout);
                let time = self
                    .region
                    .time_rows()
                    .into_iter()
                    .map(|r| r.map(Message::Region))
                    .collect();
                body = ui::section(body, "Time", time);
                let current = match self.values.get("clock-date-format") {
                    Some(Value::Text(t)) => t.as_str(),
                    _ => "ddd, dd MMM",
                };
                for section in panel.sections {
                    let extra = match section.title {
                        "Date" => vec![self.region.date_row(current)],
                        // The feeds, then how often they download.
                        "Calendar" => self
                            .calendar
                            .rows()
                            .into_iter()
                            .map(|r| r.map(Message::Calendar))
                            .collect(),
                        _ => Vec::new(),
                    };
                    body = self.section_with(body, section, layout, extra);
                }
                if let Some(error) = &self.error {
                    body = body.push(text(error).color(style::RED));
                }
                body.into()
            }
            Page::Updates => {
                let mut body = page_column(panel.title, layout);
                let run = self
                    .updates
                    .update_rows()
                    .into_iter()
                    .map(|r| r.map(Message::Updates))
                    .collect();
                body = ui::section(body, "System", run);
                match self.snapshots.rows() {
                    Some(rows) => {
                        let rows = rows.into_iter().map(|r| r.map(Message::Snapshots)).collect();
                        ui::section(body, "Snapshots", rows).into()
                    }
                    None => body.into(),
                }
            }
            Page::Camera => {
                let rows = self.camera.rows().into_iter().map(|r| r.map(Message::Camera)).collect();
                ui::section(page_column(panel.title, layout), "Cameras", rows).into()
            }
            Page::Displays => {
                let mut body = page_column(panel.title, layout);
                let rows = self
                    .displays
                    .rows()
                    .into_iter()
                    .map(|r| r.map(Message::Displays))
                    .collect();
                body = ui::section(body, "Monitors", rows);
                for section in panel.sections {
                    let extra = if section.title == "Night light" {
                        self.displays
                            .night_rows()
                            .into_iter()
                            .map(|r| r.map(Message::Displays))
                            .collect()
                    } else {
                        Vec::new()
                    };
                    body = self.section_with(body, section, layout, extra);
                }
                if let Some(error) = &self.error {
                    body = body.push(text(error).color(style::RED));
                }
                body.into()
            }
            Page::Users => Element::from(self.users.view(page_column(panel.title, layout))).map(Message::Users),
            Page::Privacy => {
                let mut body = page_column(panel.title, layout);
                for section in panel.sections {
                    let extra = if section.title == "Clipboard" {
                        self.privacy
                            .rows()
                            .into_iter()
                            .map(|r| r.map(Message::Privacy))
                            .collect()
                    } else {
                        Vec::new()
                    };
                    body = self.section_with(body, section, layout, extra);
                }
                if let Some(error) = &self.error {
                    body = body.push(text(error).color(style::RED));
                }
                if let Some(error) = self.thunderbolt.error() {
                    body = body.push(ui::error(error));
                }
                if let Some(rows) = self.thunderbolt.rows() {
                    let rows = rows.into_iter().map(|r| r.map(Message::Thunderbolt)).collect();
                    body = ui::section(body, "Thunderbolt", rows);
                }
                let apps = self
                    .flatpak
                    .rows()
                    .into_iter()
                    .map(|r| r.map(Message::Flatpak))
                    .collect();
                ui::section(body, "App permissions", apps).into()
            }
            Page::Sharing => {
                let mut body = page_column(panel.title, layout);
                body = ui::section(body, "Screen", sharing_rows(self.sharing.screen_rows()));
                body = ui::section(body, "Remote login", sharing_rows(self.sharing.login_rows()));
                let tailnet = sharing_rows(self.sharing.tailnet_rows());
                if !tailnet.is_empty() {
                    body = ui::section(body, "Tailnet", tailnet);
                }
                body.into()
            }
            Page::Recording => {
                let mut body = page_column(panel.title, layout);
                for section in panel.sections {
                    body = self.section(body, section, layout);
                }
                let ocr = self.ocr.rows().into_iter().map(|r| r.map(Message::Ocr)).collect();
                body = ui::section(body, "Text recognition", ocr);
                if let Some(error) = &self.error {
                    body = body.push(text(error).color(style::RED));
                }
                body.into()
            }
            Page::Notifications => {
                let mut body = page_column(panel.title, layout);
                for section in panel.sections {
                    body = self.section(body, section, layout);
                }
                let apps = self
                    .notif_apps
                    .rows()
                    .into_iter()
                    .map(|r| r.map(Message::NotifApps))
                    .collect();
                body = ui::section(body, "Apps", apps);
                if let Some(error) = &self.error {
                    body = body.push(text(error).color(style::RED));
                }
                body.into()
            }
            Page::Network => Element::from(self.network.view(page_column(panel.title, layout))).map(Message::Network),
            Page::Bluetooth => {
                Element::from(self.bluetooth.view(page_column(panel.title, layout))).map(Message::Bluetooth)
            }
            Page::Sound => {
                let max_volume = match self.values.get("max-volume") {
                    Some(Value::Int(n)) => *n,
                    _ => 100,
                };
                let devices =
                    Element::from(self.audio.view(page_column(panel.title, layout), max_volume)).map(Message::Audio);
                self.with_settings(devices, panel, layout)
            }
            Page::Keyboard if self.shortcuts_open => {
                let pad = if layout.stacked { 16.0 } else { 28.0 };
                let back = ui::action("‹ Keyboard", Some(Message::ShowShortcuts(false)), style::Action::Normal);
                let binds = Element::from(self.shortcuts.view(page_column("Keyboard shortcuts", layout)))
                    .map(Message::Shortcuts);
                column![container(back).padding(iced::Padding::from([0.0, pad]).top(pad)), binds]
                    .width(Length::Fill)
                    .max_width(PAGE_WIDTH)
                    .into()
            }
            Page::Keyboard if self.keymap_open => {
                let pad = if layout.stacked { 16.0 } else { 28.0 };
                let back = ui::action("‹ Keyboard", Some(Message::ShowKeymap(false)), style::Action::Normal);
                let map = Element::from(self.keymap.view(page_column("Keyboard map", layout), layout.page_width))
                    .map(Message::Keymap);
                column![container(back).padding(iced::Padding::from([0.0, pad]).top(pad)), map]
                    .width(Length::Fill)
                    .max_width(PAGE_WIDTH)
                    .into()
            }
            Page::Keyboard => {
                let keys = Element::from(self.keyboard.view(page_column(panel.title, layout))).map(Message::Keyboard);
                let map = ui::item(
                    dots_icons::bytes::KEYBOARD,
                    "Keyboard map".into(),
                    "Your keyboard key by key: what each key types and what is bound to it".into(),
                    vec![ui::icon_action(
                        dots_icons::bytes::ARROW_UP_RIGHT,
                        "Open the keyboard map",
                        Some(Message::ShowKeymap(true)),
                        style::Action::Normal,
                    )],
                );
                let open = ui::item(
                    dots_icons::bytes::COMMAND,
                    "Keyboard shortcuts".into(),
                    "Search, run and change the key binds · Super+F1".into(),
                    vec![ui::icon_action(
                        dots_icons::bytes::ARROW_UP_RIGHT,
                        "Open keyboard shortcuts",
                        Some(Message::ShowShortcuts(true)),
                        style::Action::Normal,
                    )],
                );
                let rest = ui::section(tail_column(layout), "Shortcuts", vec![map, open]);
                column![keys, rest].width(Length::Fill).max_width(PAGE_WIDTH).into()
            }
            Page::Mouse => {
                Element::from(self.mouse.view(page_column(panel.title, layout), mouse::SECTIONS)).map(Message::Mouse)
            }
            Page::Bar => {
                let mut body = page_column(panel.title, layout);
                for section in panel.sections {
                    body = self.section(body, section, layout);
                }
                if let Some(error) = &self.error {
                    body = body.push(text(error).color(style::RED));
                }
                let items = Element::from(self.placement.view(tail_column(layout))).map(Message::Placement);
                column![body, items].width(Length::Fill).max_width(PAGE_WIDTH).into()
            }
            Page::Appearance => {
                let mut body = page_column(panel.title, layout);
                for section in panel.sections {
                    if section.title == "Wallpaper" {
                        let mut picker: Vec<Element<'_, Message>> = self
                            .appearance
                            .wallpaper_rows()
                            .into_iter()
                            .map(|r| r.map(Message::Appearance))
                            .collect();
                        picker.extend(lock_background_link());
                        body = self.section_with(body, section, layout, picker);
                        continue;
                    }
                    body = self.section(body, section, layout);
                    // The theme rows (not store settings) follow Colour.
                    if section.title == "Colour" {
                        let mut themes: Vec<Element<'_, Message>> = self
                            .appearance
                            .style_rows()
                            .into_iter()
                            .map(|r| r.map(Message::Appearance))
                            .collect();
                        themes.extend(self.themes.rows_all().into_iter().map(|r| r.map(Message::Themes)));
                        body = ui::section(body, "Themes", themes);
                    }
                }
                if let Some(error) = &self.error {
                    body = body.push(text(error).color(style::RED));
                }
                body.into()
            }
            Page::Windows => {
                let look = Element::from(self.windows.view(page_column(panel.title, layout), windows::SECTIONS))
                    .map(Message::Windows);
                let rules = self
                    .window_rules
                    .rows()
                    .into_iter()
                    .map(|r| r.map(Message::WindowRules))
                    .collect();
                let mut rest = tail_column(layout);
                for section in panel.sections {
                    rest = self.section(rest, section, layout);
                }
                if let Some(error) = &self.error {
                    rest = rest.push(text(error).color(style::RED));
                }
                let rest = ui::section(rest, "Window rules", rules);
                column![look, rest].width(Length::Fill).max_width(PAGE_WIDTH).into()
            }
            Page::Power => self.power_page(panel, layout),
            Page::About => {
                let about = Element::from(self.about.view(page_column(panel.title, layout))).map(Message::About);
                let rows = self.backup.rows().into_iter().map(|r| r.map(Message::Backup)).collect();
                let pad = if layout.stacked { 16.0 } else { 28.0 };
                let backup = Column::new()
                    .spacing(10)
                    .padding(iced::Padding {
                        top: 0.0,
                        right: pad,
                        bottom: pad,
                        left: pad,
                    })
                    .width(Length::Fill)
                    .max_width(PAGE_WIDTH);
                let backup = ui::section(backup, "Backup", rows);
                let backup = ui::section(backup, "Changed settings", self.changed_rows());
                column![about, backup].width(Length::Fill).max_width(PAGE_WIDTH).into()
            }
        };
        // Panels with store settings end with a reset for all of them.
        // On Services the settings, and so the reset, are the Sync tab's;
        // Power & lock's Firmware tab has none.
        let resettable = !panel.sections.is_empty()
            && !(matches!(panel.page, Page::Services) && self.services_tab != ServicesTab::Sync)
            && !(matches!(panel.page, Page::Power) && self.power_tab == PowerTab::Firmware);
        let content = if resettable && crate::changed::panel_changed(panel, &self.values) {
            let i = self.panel;
            let asking = self.confirm_reset == Some(i);
            let row = ui::item(
                dots_icons::bytes::ROTATE_CCW,
                "Reset this panel".into(),
                "All settings here back to default".into(),
                vec![ui::confirm_action(
                    dots_icons::bytes::ROTATE_CCW,
                    "Reset this panel",
                    asking,
                    Some(Message::ResetPanel(i)),
                )],
            );
            column![content, ui::section(tail_column(layout), "Defaults", vec![row])]
                .width(Length::Fill)
                .max_width(PAGE_WIDTH)
                .into()
        } else {
            content
        };
        // One scroll position per panel.
        scrollable(container(content).center_x(Length::Fill))
            .id(panel.id)
            .height(Length::Fill)
            .into()
    }

    /// Power & lock in tabs: the battery, idle and sleep, the lock screen,
    /// and the firmware settings when the machine has them.
    fn power_page(&self, panel: &'static Panel, layout: Layout) -> Element<'_, Message> {
        let firmware = self.firmware.rows();
        let has_firmware = firmware.is_some() || self.firmware.error().is_some();
        let tab = match self.power_tab {
            PowerTab::Firmware if !has_firmware => PowerTab::Battery,
            tab => tab,
        };
        let tabs = PowerTab::ALL
            .iter()
            .filter(|t| **t != PowerTab::Firmware || has_firmware)
            .map(|t| (t.label(), *t == tab, Message::PowerTab(*t)))
            .collect();
        let mut body = page_column(panel.title, layout).push(ui::tabs(tabs));
        match tab {
            PowerTab::Battery => {
                let battery = Element::from(self.power.view(Column::new().spacing(10))).map(Message::Power);
                body = body.push(battery);
            }
            PowerTab::Firmware => {
                if let Some(error) = self.firmware.error() {
                    body = body.push(ui::error(error));
                }
                if let Some(rows) = firmware {
                    let rows = rows.into_iter().map(|r| r.map(Message::Firmware)).collect();
                    body = ui::section(body, "Firmware", rows);
                }
            }
            PowerTab::Idle | PowerTab::Lock => {}
        }
        for section in panel
            .sections
            .iter()
            .filter(|s| PowerTab::of_section(s.title) == Some(tab))
        {
            body = self.section(body, section, layout);
            // The idle times follow the stay awake switches.
            if section.title == "Stay awake" {
                body = body.push(Element::from(self.idle.view(Column::new().spacing(10))).map(Message::Idle));
            }
        }
        if tab == PowerTab::Lock {
            let fingerprint = matches!(self.values.get("lock-fingerprint"), Some(Value::Bool(true)));
            let rows = self
                .lock
                .rows(self.shortcuts.lock(), self.shortcuts.loaded(), fingerprint)
                .into_iter()
                .map(|r| r.map(Message::Lock))
                .collect();
            body = ui::section(body, "Locking", rows);
        }
        if let Some(error) = &self.error {
            body = body.push(text(error).color(style::RED));
        }
        body.into()
    }

    /// Every setting not at its default, with Show and Reset: listed as is
    /// when short, else a collapsed list with a count and a search.
    fn changed_rows(&self) -> Vec<Element<'_, Message>> {
        let list = crate::changed::changed(&self.values);
        if list.is_empty() {
            return vec![ui::note("Every setting is at its default")];
        }
        let total = list.len();
        let entries: Vec<Element<'_, Message>> = list
            .into_iter()
            .filter(|(i, s)| {
                total <= CHANGED_SHOWN_UP_TO
                    || ui::matches_query(&format!("{} {}", s.label, PANELS[*i].title), &self.changed_query)
            })
            .map(|(i, s)| {
                ui::item(
                    PANELS[i].glyph,
                    s.label.into(),
                    format!("{} · {}", PANELS[i].title, crate::changed::shown(s, &self.values)),
                    vec![
                        ui::icon_action(
                            dots_icons::bytes::ARROW_UP_RIGHT,
                            "Show it",
                            Some(Message::Reveal(i, s.file)),
                            style::Action::Normal,
                        ),
                        ui::icon_action(
                            dots_icons::bytes::ROTATE_CCW,
                            "Reset to default",
                            Some(Message::Reset(s.file)),
                            style::Action::Normal,
                        ),
                    ],
                )
            })
            .collect();
        if total <= CHANGED_SHOWN_UP_TO {
            return entries;
        }
        ui::collapsed_list(
            dots_icons::bytes::LIST_CHECKS,
            "Not at their default",
            format!("{total} settings"),
            self.changed_open,
            Message::ChangedToggle,
            &self.changed_query,
            Message::ChangedQuery,
            entries,
            total,
        )
    }

    /// A page's own part (feeds, idle times) followed by the panel's ordinary
    /// settings sections, at the width of one page column.
    fn with_settings<'a>(
        &'a self,
        top: Element<'a, Message>,
        panel: &'static Panel,
        layout: Layout,
    ) -> Element<'a, Message> {
        let mut options = tail_column(layout);
        for section in panel.sections {
            options = self.section(options, section, layout);
        }
        column![top, options].width(Length::Fill).max_width(PAGE_WIDTH).into()
    }

    /// A section header and a card of setting rows.
    fn section<'a>(
        &'a self,
        body: Column<'a, Message>,
        section: &'static Section,
        layout: Layout,
    ) -> Column<'a, Message> {
        self.section_with(body, section, layout, Vec::new())
    }

    /// A section of store settings followed by `extra` rows that belong to
    /// it but are not store settings.
    fn section_with<'a>(
        &'a self,
        body: Column<'a, Message>,
        section: &'static Section,
        layout: Layout,
        extra: Vec<Element<'a, Message>>,
    ) -> Column<'a, Message> {
        let shown = |s: &&'static crate::schema::Setting| {
            let switch = crate::schema::SHOWN_WHEN
                .iter()
                .find(|(f, _)| *f == s.file)
                .map(|(_, w)| *w);
            // A search result still shows its row.
            let on = switch.is_none_or(|w| matches!(self.values.get(w), Some(Value::Bool(true))))
                || self.highlight.is_some_and(|(file, _)| file == s.file);
            on && crate::hardware::has(s.file)
        };
        let rows = section.settings.iter().filter(shown).map(|s| {
            let highlighted = self.highlight.is_some_and(|(file, _)| file == s.file);
            controls::setting_row(
                s,
                &self.values,
                self.drafts.get(s.file),
                &self.fonts,
                layout.stacked,
                highlighted,
                self.open_list,
            )
        });
        let rows: Vec<_> = rows.chain(extra).collect();
        // A section whose hardware is missing is left out, header and all.
        if rows.is_empty() {
            return body;
        }
        ui::section(body, section.title, rows)
    }
}

/// The window's keys. Alt with an arrow works wherever the focus is, even
/// when a text field or a dropdown took the key; the rest only when no
/// control used it (a text field keeps its arrows, an open dropdown its
/// Up and Down).
/// A physical key going down or up, for the keyboard map.
fn physical_key_message(event: iced::Event, _: iced::event::Status, _: iced::window::Id) -> Option<Message> {
    let (physical, down) = match event {
        iced::Event::Keyboard(keys::Event::KeyPressed { physical_key, .. }) => (physical_key, true),
        iced::Event::Keyboard(keys::Event::KeyReleased { physical_key, .. }) => (physical_key, false),
        _ => return None,
    };
    let keys::key::Physical::Code(code) = physical else {
        return None;
    };
    crate::keymap::code_of(code).map(|code| Message::Keymap(keymapview::Msg::Physical(code, down)))
}

fn key_message(event: iced::Event, status: iced::event::Status, _window: iced::window::Id) -> Option<Message> {
    use keys::key::Named;
    let iced::Event::Keyboard(keys::Event::KeyPressed { key, modifiers, .. }) = event else {
        return None;
    };
    if modifiers.alt() && !modifiers.control() && !modifiers.shift() && !modifiers.logo() {
        return match key.as_ref() {
            keys::Key::Named(Named::ArrowDown) => Some(Message::PanelStep(1)),
            keys::Key::Named(Named::ArrowUp) => Some(Message::PanelStep(-1)),
            keys::Key::Named(Named::ArrowLeft) => Some(Message::FocusSidebar),
            keys::Key::Named(Named::ArrowRight) => Some(Message::FocusPanel),
            _ => None,
        };
    }
    // Quick jump, from anywhere, a text field too.
    if modifiers.command()
        && !modifiers.shift()
        && !modifiers.alt()
        && let keys::Key::Character("l" | "r") = key.as_ref()
    {
        return Some(Message::Palette(true));
    }
    if status == iced::event::Status::Captured {
        return None;
    }
    match key.as_ref() {
        keys::Key::Character("f") if modifiers.command() => Some(Message::FocusSearch),
        keys::Key::Named(Named::Escape) => Some(Message::ClearSearch),
        keys::Key::Named(Named::Tab) if modifiers.shift() => Some(Message::FocusPrevious),
        keys::Key::Named(Named::Tab) => Some(Message::FocusNext),
        keys::Key::Named(Named::ArrowDown) if modifiers.is_empty() => Some(Message::NavStep(1)),
        keys::Key::Named(Named::ArrowUp) if modifiers.is_empty() => Some(Message::NavStep(-1)),
        keys::Key::Named(Named::PageDown) => Some(Message::ScrollPage(1.0)),
        keys::Key::Named(Named::PageUp) => Some(Message::ScrollPage(-1.0)),
        keys::Key::Named(Named::Home) => Some(Message::ScrollEdge(true)),
        keys::Key::Named(Named::End) => Some(Message::ScrollEdge(false)),
        _ => None,
    }
}

/// Appearance's row for the lock screen background, which lives on Power &
/// lock's Lock screen tab.
fn lock_background_link<'a>() -> Option<Element<'a, Message>> {
    let power = crate::schema::panel_index("power")?;
    Some(ui::item(
        dots_icons::bytes::LOCK,
        "Lock screen background".into(),
        "On Power & lock › Lock screen".into(),
        vec![ui::icon_action(
            dots_icons::bytes::ARROW_UP_RIGHT,
            "Open it",
            Some(Message::Reveal(power, "lock-background")),
            style::Action::Normal,
        )],
    ))
}

fn sharing_rows(rows: Vec<Element<'_, sharing::Msg>>) -> Vec<Element<'_, Message>> {
    rows.into_iter().map(|r| r.map(Message::Sharing)).collect()
}

fn services_rows(rows: Vec<Element<'_, services::Msg>>) -> Vec<Element<'_, Message>> {
    rows.into_iter().map(|r| r.map(Message::Services)).collect()
}

/// The column that continues a panel's page below another part: the page's
/// side and bottom padding, no title.
fn tail_column<'a, M: 'a>(layout: Layout) -> Column<'a, M> {
    let pad = if layout.stacked { 16.0 } else { 28.0 };
    Column::new()
        .spacing(10)
        .padding(iced::Padding {
            top: 0.0,
            right: pad,
            bottom: pad,
            left: pad,
        })
        .width(Length::Fill)
        .max_width(PAGE_WIDTH)
}

/// A panel's column, starting with its title.
fn page_column<'a, M: 'a>(title: &'static str, layout: Layout) -> Column<'a, M> {
    let (padding, title_size) = if layout.stacked { (16, 20) } else { (28, 24) };
    column![text(title).font(style::FONT_BOLD).size(title_size)]
        .spacing(10)
        .padding(padding)
        .width(Length::Fill)
        .max_width(PAGE_WIDTH)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_services_search_result_has_a_tab() {
        for part in crate::schema::PARTS.iter().filter(|p| p.panel == "services") {
            assert!(
                ServicesTab::ALL.iter().any(|t| t.section() == part.title),
                "no Services tab shows {}",
                part.title
            );
        }
    }

    #[test]
    fn a_section_or_setting_opens_on_its_services_tab() {
        let services = Page::Services;
        assert_eq!(
            ServicesTab::opened_at(OpenAt::Section("Default apps"), services),
            ServicesTab::DefaultApps
        );
        // The panel's own settings sections and settings are on Sync.
        assert_eq!(
            ServicesTab::opened_at(OpenAt::Section("Immich"), services),
            ServicesTab::Sync
        );
        assert_eq!(
            ServicesTab::opened_at(OpenAt::Setting("immich-folder"), services),
            ServicesTab::Sync
        );
        // Another panel leaves Services on its first tab.
        assert_eq!(
            ServicesTab::opened_at(OpenAt::Setting("bar-height"), Page::Bar),
            ServicesTab::Login
        );
        assert_eq!(ServicesTab::opened_at(OpenAt::Top, services), ServicesTab::Login);
    }

    #[test]
    fn layout_adapts_to_the_window_width() {
        let wide = Layout::for_width(1200.0, false);
        assert!(!wide.compact_sidebar && !wide.stacked);
        // Full sidebar, but the panel beside it is too narrow for rows.
        let medium = Layout::for_width(850.0, false);
        assert!(!medium.compact_sidebar && medium.stacked);
        // Icon sidebar gives the panel room for rows again.
        let narrowish = Layout::for_width(800.0, false);
        assert!(narrowish.compact_sidebar && !narrowish.stacked);
        let narrow = Layout::for_width(500.0, false);
        assert!(narrow.compact_sidebar && narrow.stacked);
    }

    #[test]
    fn an_open_sidebar_is_full_in_a_narrow_window() {
        let narrow = Layout::for_width(500.0, true);
        assert!(narrow.narrow && !narrow.compact_sidebar);
        assert_eq!(narrow.sidebar_width, SIDEBAR_WIDTH);
        assert!(!Layout::for_width(1200.0, false).narrow);
    }
}
