//! The Wayland side of the idle steps: one `ext-idle-notify` timer per step, armed while nothing holds idle off. A
//! timer armed with `get_idle_notification` also honours Wayland idle inhibitors (a browser playing a video).

use std::io::ErrorKind;
use std::os::fd::{AsRawFd, RawFd};
use std::path::Path;

use tokio::io::unix::AsyncFd;
use tokio::sync::{Notify, watch};
use wayland_client::backend::WaylandError;
use wayland_client::protocol::{wl_registry, wl_seat::WlSeat};
use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop};
use wayland_protocols::ext::idle_notify::v1::client::ext_idle_notification_v1::{self, ExtIdleNotificationV1};
use wayland_protocols::ext::idle_notify::v1::client::ext_idle_notifier_v1::ExtIdleNotifierV1;

use crate::idle::{self, Step, Tracker};

/// A timer's user data: the arming it belongs to and its step.
type Tag = (u64, usize);

#[derive(Default)]
struct State {
    notifier: Option<ExtIdleNotifierV1>,
    seat: Option<WlSeat>,
    /// (tag, idled) as the compositor sent them; false is resumed.
    events: Vec<(Tag, bool)>,
}

impl Dispatch<wl_registry::WlRegistry, ()> for State {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        queue: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = event
        {
            match interface.as_str() {
                "ext_idle_notifier_v1" => state.notifier = Some(registry.bind(name, version.min(1), queue, ())),
                "wl_seat" if state.seat.is_none() => state.seat = Some(registry.bind(name, version.min(1), queue, ())),
                _ => {}
            }
        }
    }
}

delegate_noop!(State: ignore WlSeat);
delegate_noop!(State: ExtIdleNotifierV1);

impl Dispatch<ExtIdleNotificationV1, Tag> for State {
    fn event(
        state: &mut Self,
        _: &ExtIdleNotificationV1,
        event: ext_idle_notification_v1::Event,
        tag: &Tag,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            ext_idle_notification_v1::Event::Idled => state.events.push((*tag, true)),
            ext_idle_notification_v1::Event::Resumed => state.events.push((*tag, false)),
            _ => {}
        }
    }
}

/// The Wayland connection's descriptor, for tokio to wait on. Holding the connection keeps the descriptor open.
struct Descriptor(Connection);

impl AsRawFd for Descriptor {
    fn as_raw_fd(&self) -> RawFd {
        self.0.backend().poll_fd().as_raw_fd()
    }
}

fn load(path: &Path) -> Result<Vec<Step>, String> {
    let text = std::fs::read_to_string(path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    Ok(idle::steps(&idle::parse(&text)?))
}

/// The armed timers and what they have done.
struct Timers {
    steps: Vec<Step>,
    armed: Vec<ExtIdleNotificationV1>,
    tracker: Tracker,
    arming: u64,
}

impl Timers {
    fn new(steps: Vec<Step>) -> Self {
        let tracker = Tracker::new(steps.len());
        Self {
            steps,
            armed: Vec::new(),
            tracker,
            arming: 0,
        }
    }

    fn arm(&mut self, notifier: &ExtIdleNotifierV1, seat: &WlSeat, queue: &QueueHandle<State>) {
        self.arming += 1;
        self.armed = (self.steps.iter().enumerate())
            .map(|(step, s)| {
                notifier.get_idle_notification(s.after.saturating_mul(1000), seat, queue, (self.arming, step))
            })
            .collect();
    }

    /// Stops the timers; the steps that ran get their resume commands.
    fn disarm(&mut self) {
        for timer in self.armed.drain(..) {
            timer.destroy();
        }
        for step in self.tracker.release_all() {
            tokio::spawn(idle::run(self.steps[step].on_resume));
        }
    }

    fn handle(&mut self, (arming, step): Tag, idled: bool) {
        if arming != self.arming || self.armed.is_empty() {
            return;
        }
        if idled && self.tracker.idled(step).is_some() {
            println!("dots-sessiond: idle for {} s", self.steps[step].after);
            tokio::spawn(idle::run(self.steps[step].on_idle));
        } else if !idled && self.tracker.resumed(step).is_some() {
            tokio::spawn(idle::run(self.steps[step].on_resume));
        }
    }
}

/// Runs the idle steps until the Wayland connection fails. `reload` is notified when idle.conf is saved; the two
/// receivers say whether a ScreenSaver or a logind inhibitor holds idle off.
pub async fn watch(
    config_dir: &Path,
    reload: &Notify,
    mut screensaver: watch::Receiver<bool>,
    mut logind: watch::Receiver<bool>,
) -> Result<(), String> {
    let wayland = |error: WaylandError| format!("idle: Wayland: {error}");
    let connection = Connection::connect_to_env().map_err(|error| format!("idle: no Wayland display: {error}"))?;
    let mut queue = connection.new_event_queue();
    let handle = queue.handle();
    connection.display().get_registry(&handle, ());
    let mut state = State::default();
    queue
        .roundtrip(&mut state)
        .map_err(|error| format!("idle: Wayland: {error}"))?;
    let notifier = state
        .notifier
        .clone()
        .ok_or("idle: the compositor has no ext-idle-notify")?;
    let seat = state.seat.clone().ok_or("idle: the compositor has no seat")?;
    // SAFETY: the descriptor is the connection's own, open as long as the Descriptor holds the connection, and the
    // same each time it is asked for.
    let descriptor =
        unsafe { AsyncFd::register(Descriptor(connection.clone())) }.map_err(|error| format!("idle: {error}"))?;
    let path = config_dir.join(idle::CONFIG);
    let mut timers = Timers::new(load(&path)?);

    loop {
        let inhibited = *screensaver.borrow_and_update() || *logind.borrow_and_update();
        if inhibited && !timers.armed.is_empty() {
            println!("dots-sessiond: idle held off");
            timers.disarm();
        } else if !inhibited && timers.armed.is_empty() && !timers.steps.is_empty() {
            timers.arm(&notifier, &seat, &handle);
        }
        queue
            .dispatch_pending(&mut state)
            .map_err(|error| format!("idle: Wayland: {error}"))?;
        for (tag, idled) in state.events.drain(..) {
            timers.handle(tag, idled);
        }
        match connection.flush() {
            Err(WaylandError::Io(error)) if error.kind() == ErrorKind::WouldBlock => {}
            result => result.map_err(wayland)?,
        }
        let Some(guard) = queue.prepare_read() else { continue };
        tokio::select! {
            ready = descriptor.readable() => {
                let mut ready = ready.map_err(|error| format!("idle: {error}"))?;
                match guard.read() {
                    Err(WaylandError::Io(error)) if error.kind() == ErrorKind::WouldBlock => ready.clear_ready(),
                    result => drop(result.map_err(wayland)?),
                }
            }
            changed = screensaver.changed() => changed.map_err(|_| "idle: the ScreenSaver service ended")?,
            changed = logind.changed() => changed.map_err(|_| "idle: the logind inhibitor watch ended")?,
            () = reload.notified() => match load(&path) {
                Ok(steps) => {
                    println!("dots-sessiond: idle.conf changed, new idle times");
                    timers.disarm();
                    timers = Timers::new(steps);
                }
                Err(error) => eprintln!("dots-sessiond: idle: keeping the old times: {error}"),
            },
        }
    }
}
