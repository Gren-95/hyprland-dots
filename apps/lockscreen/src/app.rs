//! Lock screen state and its update rules. The layout is in view.rs.

use std::path::Path;
use std::time::{Duration, Instant};

use iced::widget::image;
use iced::{Color, Event, Subscription, Task, event, keyboard, mouse, window};

use crate::fingerprint::driver::{self, FpUpdate};
use crate::options::{self, Options};
use crate::status::{self, Weather};
use crate::{look, marker, password, probe};

pub const PASSWORD_ID: &str = "password";
/// Seconds between battery reads (hyprlock's battery label interval).
const BATTERY_EVERY: u64 = 30;
/// How long a failed attempt stays red (hyprlock's fail_timeout).
const FAIL_SHOWN: Duration = Duration::from_secs(2);
pub const FADE: Duration = Duration::from_millis(400);
/// A failed attempt shakes the password field sideways, as macOS does.
pub const SHAKE: Duration = Duration::from_millis(450);
pub const SHAKE_AMPLITUDE: f32 = 12.0;
const SHAKE_SWINGS: f32 = 3.0;

/// Sideways offset of the password field `elapsed` into a shake: three
/// swings that die out, 0 before and after.
pub fn shake_offset(elapsed: Duration) -> f32 {
    let t = elapsed.as_secs_f32() / SHAKE.as_secs_f32();
    if t <= 0.0 || t >= 1.0 {
        return 0.0;
    }
    SHAKE_AMPLITUDE * (std::f32::consts::TAU * SHAKE_SWINGS * t).sin() * (1.0 - t)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mode {
    Lock,
    Preview,
}

#[derive(Debug, Clone, Copy)]
pub enum Field {
    Weather,
    Clock,
    Day,
}

#[derive(Debug, Clone, Copy)]
pub enum PowerAction {
    Suspend,
    Hibernate,
    Reboot,
    PowerOff,
}

impl PowerAction {
    fn verb(self) -> &'static str {
        match self {
            PowerAction::Suspend => "suspend",
            PowerAction::Hibernate => "hibernate",
            PowerAction::Reboot => "reboot",
            PowerAction::PowerOff => "poweroff",
        }
    }
}

#[iced_sessionlock::to_session_message]
#[derive(Debug, Clone)]
pub enum Message {
    Input(String),
    Submit,
    Escape,
    /// A click anywhere: the password field takes the keyboard back.
    Refocus,
    Checked(Result<(), String>),
    Fp(FpUpdate),
    ClearFail(u64),
    Tick,
    Fetched(Field, String),
    /// Now playing from MPRIS (media.rs); `None` when nothing plays.
    Media(Option<crate::media::NowPlaying>),
    Power(PowerAction),
    Frame(Instant),
    /// The fade-out finished.
    Unlocked,
}

pub struct App {
    pub mode: Mode,
    pub options: Options,
    user: String,
    pub password: String,
    pub checking: bool,
    pub unlocking: bool,
    pub attempts: u32,
    fail: Option<String>,
    pub fail_generation: u64,
    pub caps: bool,
    pub fp_prompt: String,
    pub clock: String,
    pub day: String,
    pub title: String,
    pub artist: String,
    pub weather: Option<Weather>,
    pub battery: String,
    art: Option<(Vec<u8>, image::Handle)>,
    pub avatar: image::Handle,
    pub background: Option<image::Handle>,
    fade_from: Instant,
    pub shake_from: Option<Instant>,
    now: Instant,
    ticks: u64,
    /// Written on the first frame in lock mode (see marker.rs).
    pub marker: Option<std::path::PathBuf>,
    #[cfg(test)]
    pub last_submitted: String,
}

/// Outline of the password field: checking, then a shown failure, then Caps
/// Lock, then the normal border.
pub fn outline(app: &App) -> Color {
    if app.checking {
        app.accent()
    } else if app.fail.is_some() {
        look::RED
    } else if app.caps {
        look::YELLOW
    } else {
        look::FIELD_BORDER
    }
}

fn after(delay: Duration, message: Message) -> Task<Message> {
    Task::perform(async move { tokio::time::sleep(delay).await }, move |_| message.clone())
}

impl App {
    pub fn new(mode: Mode) -> (Self, Task<Message>) {
        Self::with_options(mode, options::load(&options::store_dir()))
    }

    pub fn with_options(mode: Mode, options: Options) -> (Self, Task<Message>) {
        let background = status::background();
        let now = Instant::now();
        let mut app = App {
            mode,
            options,
            user: std::env::var("USER").unwrap_or_default(),
            password: String::new(),
            checking: false,
            unlocking: false,
            attempts: 0,
            fail: None,
            fail_generation: 0,
            caps: probe::caps_lock_on(Path::new(probe::LEDS_ROOT)),
            fp_prompt: String::new(),
            clock: String::new(),
            day: String::new(),
            title: String::new(),
            artist: String::new(),
            weather: None,
            battery: String::new(),
            art: None,
            avatar: image::Handle::from_path(status::avatar()),
            background: background.exists().then(|| image::Handle::from_path(background)),
            fade_from: now,
            shake_from: None,
            now,
            ticks: 0,
            marker: match mode {
                Mode::Lock => marker::path(),
                Mode::Preview => None,
            },
            #[cfg(test)]
            last_submitted: String::new(),
        };
        let tasks = Task::batch([
            iced::widget::operation::focus(PASSWORD_ID),
            Self::refresh(0, options.twelve_hour, options.show_weather),
        ]);
        app.read_battery();
        (app, tasks)
    }

    /// Lock-mode constructor for `iced_sessionlock::application`.
    pub fn new_lock() -> (Self, Task<Message>) {
        Self::new(Mode::Lock)
    }

    /// The user name shown under the avatar.
    pub fn user(&self) -> &str {
        &self.user
    }

    pub fn uses_fingerprint(&self) -> bool {
        self.options.fingerprint
    }

    pub fn accent(&self) -> Color {
        self.options.accent
    }

    pub fn art(&self) -> Option<&image::Handle> {
        self.art.as_ref().map(|(_, handle)| handle)
    }

    pub fn fail_text(&self) -> Option<String> {
        self.fail
            .as_ref()
            .map(|reason| format!("{reason}  ({})", self.attempts))
    }

    /// 0 → 1 while fading in, 1 → 0 while fading out.
    pub fn opacity(&self) -> f32 {
        let t = (self.now.saturating_duration_since(self.fade_from).as_secs_f32() / FADE.as_secs_f32()).min(1.0);
        // ease-out, like hyprlock's bezier
        let eased = 1.0 - (1.0 - t).powi(3);
        if self.unlocking { 1.0 - eased } else { eased }
    }

    fn fading(&self) -> bool {
        self.now.saturating_duration_since(self.fade_from) < FADE
    }

    fn shaking(&self) -> bool {
        self.shake_from
            .is_some_and(|from| self.now.saturating_duration_since(from) < SHAKE)
    }

    /// Current sideways offset of the password field.
    pub fn shake(&self) -> f32 {
        self.shake_from
            .map_or(0.0, |from| shake_offset(self.now.saturating_duration_since(from)))
    }

    /// Script refreshes due at second `tick`, on the intervals hyprlock used.
    fn refresh(tick: u64, twelve_hour: bool, show_weather: bool) -> Task<Message> {
        let mut tasks = vec![Task::perform(status::clock(twelve_hour), |t| {
            Message::Fetched(Field::Clock, t)
        })];
        if tick.is_multiple_of(60) {
            tasks.push(Task::perform(status::day(), |t| Message::Fetched(Field::Day, t)));
        }
        if tick.is_multiple_of(crate::weather::EVERY.as_secs()) {
            tasks.push(Task::perform(crate::weather::fetch(show_weather), |t| {
                Message::Fetched(Field::Weather, t)
            }));
        }
        Task::batch(tasks)
    }

    /// The battery corner from /sys; empty when hidden or without a battery.
    fn read_battery(&mut self) {
        self.battery = if self.options.show_battery {
            crate::battery::read(Path::new(crate::battery::POWER_SUPPLY_ROOT)).unwrap_or_default()
        } else {
            String::new()
        };
    }

    fn fail(&mut self, reason: String) -> Task<Message> {
        self.attempts += 1;
        self.fail = Some(reason);
        if self.options.shake {
            self.shake_from = Some(Instant::now());
        }
        self.fail_generation += 1;
        after(FAIL_SHOWN, Message::ClearFail(self.fail_generation))
    }

    fn unlock(&mut self) -> Task<Message> {
        if self.unlocking {
            return Task::none();
        }
        self.unlocking = true;
        self.fade_from = Instant::now();
        self.now = self.fade_from;
        // Release the fingerprint reader while fading out, so fprintd is free
        // for sudo and the next lock at once.
        Task::perform(
            async {
                tokio::join!(tokio::time::sleep(FADE), driver::shutdown());
            },
            |_| Message::Unlocked,
        )
    }

    fn submit(&mut self) -> Task<Message> {
        if self.checking || self.unlocking || self.password.is_empty() {
            return Task::none();
        }
        self.checking = true;
        let typed = std::mem::take(&mut self.password);
        #[cfg(test)]
        {
            self.last_submitted = typed.clone();
        }
        let user = self.user.clone();
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    let result = password::check(&user, &typed);
                    // Overwrite the password before the memory is freed.
                    let mut bytes = typed.into_bytes();
                    bytes.fill(0);
                    result
                })
                .await
                .unwrap_or_else(|error| Err(error.to_string()))
            },
            Message::Checked,
        )
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Input(text) => {
                if !self.checking && !self.unlocking {
                    self.password = text;
                }
                Task::none()
            }
            Message::Submit => self.submit(),
            Message::Escape => {
                if !self.checking {
                    self.password.clear();
                }
                Task::none()
            }
            Message::Refocus => iced::widget::operation::focus(PASSWORD_ID),
            Message::Checked(Ok(())) => self.unlock(),
            Message::Checked(Err(reason)) => {
                self.checking = false;
                let reason = if reason.is_empty() {
                    "Authentication failed".into()
                } else {
                    reason
                };
                Task::batch([self.fail(reason), iced::widget::operation::focus(PASSWORD_ID)])
            }
            Message::Fp(FpUpdate::Prompt(text)) => {
                self.fp_prompt = text;
                Task::none()
            }
            Message::Fp(FpUpdate::Fail(reason)) => self.fail(reason),
            Message::Fp(FpUpdate::Matched) => self.unlock(),
            Message::ClearFail(generation) => {
                if generation == self.fail_generation {
                    self.fail = None;
                }
                Task::none()
            }
            Message::Tick => {
                self.ticks += 1;
                self.caps = probe::caps_lock_on(Path::new(probe::LEDS_ROOT));
                if self.ticks.is_multiple_of(BATTERY_EVERY) {
                    self.read_battery();
                }
                Self::refresh(self.ticks, self.options.twelve_hour, self.options.show_weather)
            }
            Message::Fetched(field, text) => {
                match field {
                    Field::Clock => {
                        if !text.is_empty() {
                            self.clock = text;
                        }
                    }
                    Field::Day => self.day = text,
                    Field::Weather => self.weather = status::parse_weather(&text),
                }
                Task::none()
            }
            Message::Media(playing) => {
                let playing = playing.unwrap_or_default();
                self.title = playing.title;
                self.artist = playing.artist;
                match playing.art {
                    None => self.art = None,
                    Some(bytes) if self.art.as_ref().is_some_and(|(old, _)| *old == bytes) => {}
                    Some(bytes) => {
                        let handle = image::Handle::from_bytes(bytes.clone());
                        self.art = Some((bytes, handle));
                    }
                }
                Task::none()
            }
            Message::Power(action) => {
                let _ = std::process::Command::new("systemctl").arg(action.verb()).spawn();
                Task::none()
            }
            Message::Frame(now) => {
                self.now = now;
                // A frame means a lock surface drew: the session is locked.
                if self.mode == Mode::Lock
                    && let Some(path) = self.marker.take()
                {
                    marker::write(&path);
                }
                Task::none()
            }
            Message::Unlocked => match self.mode {
                Mode::Lock => Task::done(Message::UnLock),
                Mode::Preview => iced::exit(),
            },
            Message::UnLock => Task::none(),
        }
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let mut subscriptions = vec![
            iced::time::every(Duration::from_secs(1)).map(|_| Message::Tick),
            event::listen_with(input_event),
        ];
        if self.uses_fingerprint() {
            subscriptions.push(Subscription::run(driver::updates).map(Message::Fp));
        }
        if self.options.show_media {
            subscriptions.push(Subscription::run(crate::media::updates).map(Message::Media));
        }
        if self.fading() || self.unlocking || self.shaking() {
            subscriptions.push(window::frames().map(Message::Frame));
        }
        Subscription::batch(subscriptions)
    }

    pub fn style(&self, _theme: &iced::Theme) -> iced::theme::Style {
        iced::theme::Style {
            background_color: Color::TRANSPARENT,
            text_color: look::FG,
        }
    }
}

fn input_event(event: Event, _status: event::Status, _window: window::Id) -> Option<Message> {
    match event {
        Event::Keyboard(keyboard::Event::KeyPressed {
            key: keyboard::Key::Named(keyboard::key::Named::Escape),
            ..
        }) => Some(Message::Escape),
        Event::Mouse(mouse::Event::ButtonReleased(_)) => Some(Message::Refocus),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fingerprint::machine::NO_MATCH;

    fn app() -> App {
        App::with_options(Mode::Preview, Options::default()).0
    }

    fn typed(app: &mut App, text: &str) {
        let _ = app.update(Message::Input(text.to_string()));
    }

    #[test]
    fn empty_submit_does_nothing() {
        let mut app = app();
        let _ = app.update(Message::Submit);
        assert!(!app.checking);
        assert_eq!(app.attempts, 0);
    }

    #[test]
    fn submit_while_checking_is_ignored() {
        let mut app = app();
        typed(&mut app, "first");
        let _ = app.update(Message::Submit);
        assert!(app.checking);
        typed(&mut app, "second");
        let _ = app.update(Message::Submit);
        assert_eq!(app.last_submitted, "first");
        assert!(app.checking);
    }

    #[test]
    fn submit_passes_password_verbatim() {
        let mut app = app();
        typed(&mut app, "  pä ss ");
        let _ = app.update(Message::Submit);
        assert_eq!(app.last_submitted, "  pä ss ");
        assert_eq!(app.password, "");
    }

    #[test]
    fn typing_while_checking_is_ignored() {
        let mut app = app();
        typed(&mut app, "first");
        let _ = app.update(Message::Submit);
        typed(&mut app, "x");
        assert_eq!(app.password, "");
    }

    #[test]
    fn failed_check_counts_and_clears() {
        let mut app = app();
        typed(&mut app, "wrong");
        let _ = app.update(Message::Submit);
        let _ = app.update(Message::Checked(Err("Authentication failure".into())));
        assert_eq!(app.attempts, 1);
        assert_eq!(app.fail_text().as_deref(), Some("Authentication failure  (1)"));
        assert_eq!(app.password, "");
        assert!(!app.checking);
    }

    #[test]
    fn fingerprint_fail_counts() {
        let mut app = app();
        let _ = app.update(Message::Fp(FpUpdate::Fail(NO_MATCH.into())));
        assert_eq!(app.attempts, 1);
        assert_eq!(app.fail_text().as_deref(), Some("Fingerprint did not match  (1)"));
    }

    #[test]
    fn clear_fail_hides_text_keeps_count() {
        let mut app = app();
        let _ = app.update(Message::Fp(FpUpdate::Fail(NO_MATCH.into())));
        let _ = app.update(Message::ClearFail(app.fail_generation));
        assert_eq!(app.fail_text(), None);
        assert_eq!(app.attempts, 1);
    }

    #[test]
    fn stale_clear_fail_keeps_newer_fail() {
        let mut app = app();
        let _ = app.update(Message::Fp(FpUpdate::Fail(NO_MATCH.into())));
        let first = app.fail_generation;
        let _ = app.update(Message::Checked(Err("Authentication failure".into())));
        let _ = app.update(Message::ClearFail(first));
        assert_eq!(app.fail_text().as_deref(), Some("Authentication failure  (2)"));
    }

    #[test]
    fn escape_clears_field() {
        let mut app = app();
        typed(&mut app, "abc");
        let _ = app.update(Message::Escape);
        assert_eq!(app.password, "");
    }

    #[test]
    fn fingerprint_prompt_shows() {
        let mut app = app();
        let _ = app.update(Message::Fp(FpUpdate::Prompt("Or touch the fingerprint reader".into())));
        assert_eq!(app.fp_prompt, "Or touch the fingerprint reader");
    }

    #[test]
    fn outline_priority() {
        let mut app = app();
        assert_eq!(outline(&app), look::FIELD_BORDER);
        app.caps = true;
        assert_eq!(outline(&app), look::YELLOW);
        let _ = app.update(Message::Fp(FpUpdate::Fail(NO_MATCH.into())));
        assert_eq!(outline(&app), look::RED);
        app.checking = true;
        assert_eq!(outline(&app), look::ACCENT);
    }

    #[test]
    fn shake_rests_at_start_and_end() {
        assert_eq!(shake_offset(Duration::ZERO), 0.0);
        assert_eq!(shake_offset(SHAKE), 0.0);
        assert_eq!(shake_offset(SHAKE * 2), 0.0);
    }

    #[test]
    fn shake_moves_within_amplitude() {
        let peak = shake_offset(SHAKE / 12);
        assert!(peak.abs() > SHAKE_AMPLITUDE / 2.0, "first swing {peak}");
        for step in 0..=100 {
            let offset = shake_offset(SHAKE * step / 100);
            assert!(offset.abs() <= SHAKE_AMPLITUDE, "{offset} at step {step}");
        }
    }

    #[test]
    fn any_failure_shakes() {
        let mut app = app();
        assert!(app.shake_from.is_none());
        let _ = app.update(Message::Fp(FpUpdate::Fail(NO_MATCH.into())));
        assert!(app.shake_from.is_some());
        let mut app = super::tests::app();
        let _ = app.update(Message::Checked(Err("Authentication failure".into())));
        assert!(app.shake_from.is_some());
    }

    #[test]
    fn first_frame_in_lock_mode_writes_the_marker() {
        let path = std::env::temp_dir().join(format!("dots-lock-test-{}-frame", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut app = App::with_options(Mode::Lock, Options::default()).0;
        app.marker = Some(path.clone());
        let _ = app.update(Message::Frame(Instant::now()));
        assert!(path.exists());
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn preview_never_writes_the_marker() {
        let path = std::env::temp_dir().join(format!("dots-lock-test-{}-preview", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut app = app();
        app.marker = Some(path.clone());
        let _ = app.update(Message::Frame(Instant::now()));
        assert!(!path.exists());
    }

    #[test]
    fn shake_off_does_not_shake() {
        let options = Options {
            shake: false,
            ..Options::default()
        };
        let mut app = App::with_options(Mode::Preview, options).0;
        let _ = app.update(Message::Fp(FpUpdate::Fail(NO_MATCH.into())));
        assert!(app.shake_from.is_none());
        assert_eq!(app.attempts, 1);
    }

    #[test]
    fn fingerprint_off_skips_the_reader() {
        let options = Options {
            fingerprint: false,
            ..Options::default()
        };
        assert!(!App::with_options(Mode::Preview, options).0.uses_fingerprint());
        assert!(app().uses_fingerprint());
    }

    #[test]
    fn outline_uses_the_accent_while_checking() {
        let blue = Color::from_rgb8(0x4c, 0x9a, 0xff);
        let options = Options {
            accent: blue,
            ..Options::default()
        };
        let mut app = App::with_options(Mode::Preview, options).0;
        app.checking = true;
        assert_eq!(outline(&app), blue);
        assert_eq!(app.accent(), blue);
    }

    #[test]
    fn now_playing_sets_title_artist_and_art() {
        let mut app = app();
        let playing = crate::media::NowPlaying {
            title: "Song".into(),
            artist: "Band".into(),
            art: Some(vec![1, 2, 3]),
        };
        let _ = app.update(Message::Media(Some(playing)));
        assert_eq!(app.title, "Song");
        assert_eq!(app.artist, "Band");
        assert!(app.art().is_some());
    }

    #[test]
    fn nothing_playing_clears_the_block() {
        let mut app = app();
        let playing = crate::media::NowPlaying {
            title: "Song".into(),
            artist: "Band".into(),
            art: Some(vec![1]),
        };
        let _ = app.update(Message::Media(Some(playing)));
        let _ = app.update(Message::Media(None));
        assert_eq!(app.title, "");
        assert_eq!(app.artist, "");
        assert!(app.art().is_none());
    }

    #[test]
    fn hidden_battery_stays_empty() {
        let options = Options {
            show_battery: false,
            ..Options::default()
        };
        let mut app = App::with_options(Mode::Preview, options).0;
        let _ = app.update(Message::Tick);
        assert_eq!(app.battery, "");
    }

    #[test]
    fn unlock_starts_fade_out_once() {
        let mut app = app();
        let _ = app.update(Message::Fp(FpUpdate::Matched));
        assert!(app.unlocking);
        let _ = app.update(Message::Checked(Ok(())));
        assert!(app.unlocking);
    }
}
