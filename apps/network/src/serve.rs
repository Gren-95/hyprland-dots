//! `dots-net serve`: the long-running process Quickshell starts. Commands come in on stdin and events go out on
//! stdout, one JSON object per line.
//!
//! The full state goes out at the start and again whenever it differs from the last one sent: after NetworkManager
//! announces a change, after a command, on a heartbeat (a NetworkManager restart is not announced as a change), and
//! when Tailscale, which is read every few seconds, changed. NetworkManager commands run one at a time, in order,
//! beside the loop, so a slow one (`tailscale up`) holds up neither the secret prompts nor the state.
//!
//! Serve fills in what NetworkManager does not say: `connecting` (the network a join is for, until it is up, the
//! join failed, or 30 s), `error` (the last command's, or "Could not connect to <ssid>" when a join that
//! NetworkManager took did not come up, until the next command starts) and `wifi.scanning` (from a scan until
//! NetworkManager's last scan changes, or 10 s).
//!
//! A line from stdin may carry a password: it is never logged or echoed.

use std::collections::{HashMap, HashSet, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::time::{Instant, Interval, MissedTickBehavior, interval_at};
use zbus::Connection;
use zbus::fdo::DBusProxy;

use crate::agent::Agent;
use crate::changes::{Changes, next_item};
use crate::commands::{self, Joins};
use crate::nm::{self, Nm, Reading, WifiActivity};
use crate::protocol::{Command, Event, INVALID_JSON, State, Tailscale, event_line, parse_command};
use crate::tailscale;

/// Failed Tailscale reads in a row after which Tailscale counts as not running: a daemon that is down.
const MAX_FAILED_TAILSCALE_READS: u32 = 3;

/// Tailscale after a read, and the failed reads in a row since.
fn next_tailscale(cached: &Tailscale, failures: u32, read: Option<Tailscale>) -> (Tailscale, u32) {
    let failures = if read.is_some() { 0 } else { failures.saturating_add(1) };
    let tailscale = match read {
        Some(read) => read,
        None if failures >= MAX_FAILED_TAILSCALE_READS => tailscale::not_answering(),
        None => cached.clone(),
    };
    (tailscale, failures)
}

/// How long the loop waits for things.
pub(crate) struct Timing {
    /// How often Tailscale is read: it announces nothing.
    pub tailscale: Duration,
    /// How often NetworkManager is read again without being told of a change.
    pub heartbeat: Duration,
    /// How soon a failed registration of the secret agent is tried again.
    pub register_retry: Duration,
    /// How long a command still running at stdin EOF may take to finish.
    pub eof_grace: Duration,
    /// The longest a network shows as connecting.
    pub connecting: Duration,
    /// The longest Wi-Fi shows as scanning.
    pub scanning: Duration,
}

const TIMING: Timing = Timing {
    tailscale: Duration::from_secs(5),
    heartbeat: Duration::from_secs(30),
    register_retry: Duration::from_secs(5),
    eof_grace: Duration::from_secs(2),
    connecting: Duration::from_secs(30),
    scanning: Duration::from_secs(10),
};

const NETWORKMANAGER: &str = "org.freedesktop.NetworkManager";

/// `cmd` of the error `Result` for a line that is no command.
const UNKNOWN_COMMAND: &str = "?";
/// The answer to a `secret` or `cancel` for a request that is over already, so the prompt can close.
const REQUEST_EXPIRED: &str = "request expired";

const NETWORK_TOAST: &str = "network";
const VPN_TOAST: &str = "vpn";
/// What a Tailscale toast names when the tailnet has no name.
const TAILSCALE: &str = "Tailscale";

/// What `serve` drives: NetworkManager, Tailscale and the secret agent. A seam, so the loop can be tested without
/// a bus.
pub(crate) trait Backend {
    /// NetworkManager's part of the state, read now; `tailscale` is left at its default.
    async fn snapshot(&self) -> Reading;
    /// Tailscale, read now; `None` when it did not answer.
    async fn tailscale(&self) -> Option<Tailscale>;
    /// Runs a command for NetworkManager or Tailscale; always a `Result` event.
    async fn run(&self, command: Command) -> Event;
    /// Hands the user's answer to the secret request `id`. False when that request is over already.
    fn answer(&self, id: u64, password: Option<String>) -> bool;
    /// The Wi-Fi network `ssid` became the active one.
    fn joined(&self, ssid: &str);
    /// Deletes the connections joins made that never connected, all but the one for the network `connected`. Called
    /// when serve ends.
    async fn abandon_joins(&self, connected: Option<&str>);
    /// Registers the secret agent again, after NetworkManager came back under a new bus name. False when that
    /// failed.
    async fn register(&self) -> bool;
    /// Unregisters the secret agent.
    async fn stop(&self);
}

/// Something the loop is woken for besides stdin and the agent's events.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Wake {
    /// NetworkManager changed something the state shows.
    Changed,
    /// NetworkManager restarted.
    Restarted,
    /// NetworkManager's signals stopped coming: the watcher died.
    Lost,
}

/// The loop's stdin and stdout.
pub(crate) struct Pipes<R, W> {
    pub stdin: R,
    pub stdout: W,
}

/// What the loop receives from the background.
pub(crate) struct Inbox {
    pub wakes: UnboundedReceiver<Wake>,
    pub events: UnboundedReceiver<Event>,
}

fn result(cmd: &str, error: Option<&str>) -> Event {
    Event::Result {
        cmd: cmd.to_owned(),
        ok: error.is_none(),
        error: error.map(str::to_owned),
    }
}

/// One line from stdin as the command it is, or the error `Result` event when it is none. The error never holds
/// anything from the line.
#[expect(
    clippy::result_large_err,
    reason = "the error is the event that goes out next, once per bad line; `State` makes the type large"
)]
pub(crate) fn handle_line(line: &[u8]) -> Result<Command, Event> {
    let line = line.strip_suffix(b"\n").unwrap_or(line);
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    std::str::from_utf8(line)
        .map_err(|_| INVALID_JSON.to_owned())
        .and_then(parse_command)
        .map_err(|error| result(UNKNOWN_COMMAND, Some(&error)))
}

fn toast(text: String, key: &str) -> Event {
    Event::Toast {
        text,
        key: Some(key.to_owned()),
    }
}

/// The SSID of the Wi-Fi network that is connected.
fn active_ssid(state: &State) -> Option<&str> {
    state
        .networks
        .iter()
        .find(|network| network.active)
        .map(|network| network.ssid.as_str())
}

/// The names of the NetworkManager VPNs that are up, by UUID.
fn active_vpns(state: &State) -> HashMap<&str, &str> {
    state
        .vpns
        .iter()
        .filter(|vpn| vpn.active)
        .map(|vpn| (vpn.uuid.as_str(), vpn.name.as_str()))
        .collect()
}

fn tailnet_name(tailscale: &Tailscale) -> &str {
    if tailscale.tailnet.is_empty() {
        TAILSCALE
    } else {
        &tailscale.tailnet
    }
}

/// The toasts for what changed between two states: the Wi-Fi network joined or lost, NetworkManager VPNs and
/// Tailscale going up or down.
fn toasts(before: &State, after: &State) -> Vec<Event> {
    let mut toasts = Vec::new();
    match (active_ssid(before), active_ssid(after)) {
        (was, Some(now)) if was != Some(now) => toasts.push(toast(format!("Connected to {now}"), NETWORK_TOAST)),
        (Some(_), None) => toasts.push(toast("Wi-Fi disconnected".to_owned(), NETWORK_TOAST)),
        _ => {}
    }

    let (up_before, up_after) = (active_vpns(before), active_vpns(after));
    let went_down = before
        .vpns
        .iter()
        .filter(|vpn| vpn.active && !up_after.contains_key(vpn.uuid.as_str()));
    let came_up = after
        .vpns
        .iter()
        .filter(|vpn| vpn.active && !up_before.contains_key(vpn.uuid.as_str()));
    let mut seen = HashSet::new();
    for vpn in went_down.filter(|vpn| seen.insert(vpn.uuid.as_str())) {
        toasts.push(toast(format!("VPN down: {}", vpn.name), VPN_TOAST));
    }
    for vpn in came_up.filter(|vpn| seen.insert(vpn.uuid.as_str())) {
        toasts.push(toast(format!("VPN up: {}", vpn.name), VPN_TOAST));
    }

    match (before.tailscale.running, after.tailscale.running) {
        (false, true) => toasts.push(toast(format!("VPN up: {}", tailnet_name(&after.tailscale)), VPN_TOAST)),
        (true, false) => toasts.push(toast(
            format!("VPN down: {}", tailnet_name(&before.tailscale)),
            VPN_TOAST,
        )),
        _ => {}
    }
    toasts
}

/// Work running beside the loop: a command, or a Tailscale read.
type Task<'a, T> = Option<Pin<Box<dyn Future<Output = T> + 'a>>>;

/// The outcome of the task, once it is done; never, when there is none. The task stays where it is when this is
/// dropped unfinished, so it can be awaited again; when it is done, the caller must clear it.
async fn finish<T>(task: &mut Task<'_, T>) -> T {
    match task {
        Some(running) => running.await,
        None => std::future::pending().await,
    }
}

/// Sleeps until `deadline`; forever without one.
async fn sleep_until_some(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}

/// Ticks every `period`, the first time one period from now. Ticks missed while busy are not made up.
fn every(period: Duration) -> Interval {
    let mut interval = interval_at(Instant::now() + period, period);
    interval.set_missed_tick_behavior(MissedTickBehavior::Delay);
    interval
}

/// Why the loop ended.
enum End {
    /// stdin closed: Quickshell is gone or restarting.
    Eof,
    Failed(String),
}

/// A network a command is joining. It shows as connecting until the command is done and NetworkManager reports
/// the network active, or the command failed, or the device gave up, or `until`.
struct Connecting {
    ssid: String,
    until: Instant,
    /// The command is done and NetworkManager took it.
    answered: bool,
    /// NetworkManager was seen working on the connection, once the command was done.
    seen_activating: bool,
}

/// How a join stands.
#[derive(Debug, PartialEq)]
enum Progress {
    /// On its way.
    Going,
    /// The network is up.
    Joined,
    /// It did not come up: the device gave up, or it was not up in time.
    Failed,
    /// Out of time for showing it as connecting, with the device still at it: no verdict.
    Unsettled,
}

impl Connecting {
    /// How the join stands, given the network that is active, what the Wi-Fi devices do and the time. Before the
    /// command is done the devices say nothing about this join.
    fn progress(&mut self, active: Option<&str>, activity: WifiActivity, now: Instant) -> Progress {
        let timed_out = self.until <= now;
        if !self.answered {
            return if timed_out {
                Progress::Unsettled
            } else {
                Progress::Going
            };
        }
        if active == Some(self.ssid.as_str()) {
            return Progress::Joined;
        }
        let working = matches!(activity, WifiActivity::Activating | WifiActivity::NeedsPassword);
        self.seen_activating |= working;
        let gave_up = activity == WifiActivity::Failed || (self.seen_activating && !working);
        if gave_up || (timed_out && !working) {
            Progress::Failed
        } else if timed_out {
            Progress::Unsettled
        } else {
            Progress::Going
        }
    }
}

/// A scan serve asked for. It shows until NetworkManager's last scan differs from `last_scan`, or `until`.
struct Scanning {
    last_scan: i64,
    until: Instant,
}

/// The loop's own state: where events go, what was read and what was sent last.
struct Loop<'a, B, W> {
    backend: &'a B,
    stdout: W,
    timing: &'a Timing,
    /// NetworkManager, as last read.
    networkmanager: Reading,
    /// Tailscale, as last read, and how many reads in a row have failed since.
    tailscale: Tailscale,
    tailscale_failures: u32,
    connecting: Option<Connecting>,
    scanning: Option<Scanning>,
    /// The error of the last command, until the next one starts.
    error: Option<String>,
    /// The state last sent; none before the first.
    sent: Option<State>,
}

impl<B: Backend, W: AsyncWrite + Unpin> Loop<'_, B, W> {
    async fn emit(&mut self, event: &Event) -> Result<(), End> {
        let mut line = event_line(event);
        line.push('\n');
        let written = async {
            self.stdout.write_all(line.as_bytes()).await?;
            self.stdout.flush().await
        };
        written
            .await
            .map_err(|error| End::Failed(format!("cannot write to stdout: {error}")))
    }

    /// Ends connecting and scanning once they are over. A join that ends with its network not up has failed.
    fn settle(&mut self) {
        let now = Instant::now();
        let activity = self.networkmanager.wifi_activity;
        let active = active_ssid(&self.networkmanager.state);
        if let Some(connecting) = self.connecting.as_mut() {
            match connecting.progress(active, activity, now) {
                Progress::Going => {}
                Progress::Joined | Progress::Unsettled => self.connecting = None,
                Progress::Failed => {
                    self.error = Some(format!("Could not connect to {}", connecting.ssid));
                    self.connecting = None;
                }
            }
        }
        let last_scan = self.networkmanager.last_scan;
        if self
            .scanning
            .as_ref()
            .is_some_and(|scanning| scanning.until <= now || scanning.last_scan != last_scan)
        {
            self.scanning = None;
        }
    }

    /// When connecting or scanning runs out next.
    fn deadline(&self) -> Option<Instant> {
        let connecting = self.connecting.as_ref().map(|connecting| connecting.until);
        let scanning = self.scanning.as_ref().map(|scanning| scanning.until);
        connecting.into_iter().chain(scanning).min()
    }

    fn state(&self) -> State {
        let mut state = State {
            tailscale: self.tailscale.clone(),
            connecting: self.connecting.as_ref().map(|connecting| connecting.ssid.clone()),
            error: self.error.clone(),
            ..self.networkmanager.state.clone()
        };
        state.wifi.scanning = self.scanning.is_some();
        state
    }

    /// Sends the state when it differs from the last one sent, then the toasts for what changed. The first state
    /// brings no toasts.
    async fn publish(&mut self) -> Result<(), End> {
        self.settle();
        let state = self.state();
        if self.sent.as_ref() == Some(&state) {
            return Ok(());
        }
        let before = self.sent.replace(state.clone());
        if let Some(ssid) = active_ssid(&state)
            && before.as_ref().and_then(active_ssid) != Some(ssid)
        {
            self.backend.joined(ssid);
        }
        self.emit(&Event::State(state.clone())).await?;
        for toast in before.map(|before| toasts(&before, &state)).unwrap_or_default() {
            self.emit(&toast).await?;
        }
        Ok(())
    }

    async fn read_networkmanager(&mut self) -> Result<(), End> {
        self.networkmanager = self.backend.snapshot().await;
        self.publish().await
    }

    async fn read_tailscale(&mut self, read: Option<Tailscale>) -> Result<(), End> {
        (self.tailscale, self.tailscale_failures) = next_tailscale(&self.tailscale, self.tailscale_failures, read);
        self.publish().await
    }

    /// A command starts: the last command's error goes, a join shows as connecting and a scan as scanning. The
    /// SSID of a join is returned, for [`Self::finished`].
    fn start(&mut self, command: &Command) -> Option<String> {
        let now = Instant::now();
        // A scan is not the user acting: the open flyout scans every 10 s, and that must not wipe an error
        // the user has not seen yet. Any other command replaces it.
        if !matches!(command, Command::Scan) {
            self.error = None;
        }
        if matches!(command, Command::Scan) {
            self.scanning = Some(Scanning {
                last_scan: self.networkmanager.last_scan,
                until: now + self.timing.scanning,
            });
        }
        let ssid = match command {
            Command::Connect { ssid, .. } => Some(ssid.clone()),
            Command::Activate { uuid } => self
                .networkmanager
                .state
                .networks
                .iter()
                .find(|network| network.saved.as_ref() == Some(uuid))
                .map(|network| network.ssid.clone()),
            _ => None,
        }?;
        self.connecting = Some(Connecting {
            ssid: ssid.clone(),
            until: now + self.timing.connecting,
            answered: false,
            seen_activating: false,
        });
        Some(ssid)
    }

    /// A command ended with `outcome`; `join` is what [`Self::start`] returned for it. A failure shows as the
    /// error and ends the connecting or scanning it started.
    fn finished(&mut self, outcome: &Event, join: Option<&str>) {
        let Event::Result { cmd, ok, error } = outcome else {
            return;
        };
        if !ok {
            self.error.clone_from(error);
            if cmd == "scan" {
                self.scanning = None;
            }
        }
        let own = self
            .connecting
            .as_mut()
            .filter(|connecting| Some(connecting.ssid.as_str()) == join);
        match own {
            Some(connecting) if *ok => connecting.answered = true,
            Some(_) => self.connecting = None,
            None => {}
        }
    }

    /// Hands a secret answer to the agent; one for a request that is over gets a failed `Result`.
    ///
    /// A password given up ends connecting: NetworkManager failing the join then is the user's own doing, not an
    /// error to show.
    async fn answer(&mut self, cmd: &str, id: u64, password: Option<String>) -> Result<(), End> {
        let delivered = self.backend.answer(id, password);
        self.emit(&result(cmd, (!delivered).then_some(REQUEST_EXPIRED))).await?;
        if delivered && cmd == "cancel" && self.connecting.take().is_some() {
            self.publish().await?;
        }
        Ok(())
    }
}

/// The loop of [`serve`] on any backend and pipes. Returns on stdin EOF, after giving up the joins that never
/// connected, unregistering the agent and letting a running command finish for a short while; with an error when
/// stdout fails or NetworkManager's signals stop.
pub(crate) async fn serve_io<B: Backend, R: AsyncBufRead + Unpin, W: AsyncWrite + Unpin>(
    backend: &B,
    mut inbox: Inbox,
    pipes: Pipes<R, W>,
    timing: &Timing,
) -> Result<(), String> {
    let Pipes { mut stdin, stdout } = pipes;
    let (networkmanager, tailscale) = tokio::join!(backend.snapshot(), backend.tailscale());
    let mut io = Loop {
        backend,
        stdout,
        timing,
        networkmanager,
        tailscale: tailscale.unwrap_or_else(tailscale::not_answering),
        tailscale_failures: 0,
        connecting: None,
        scanning: None,
        error: None,
        sent: None,
    };

    let mut queue: VecDeque<Command> = VecDeque::new();
    let mut running: Task<'_, Event> = None;
    let mut running_join: Option<String> = None;
    let mut refreshing: Task<'_, Option<Tailscale>> = None;
    let mut paused = false;
    let mut registered = true;
    let mut line = Vec::new();
    let mut tailscale_timer = every(timing.tailscale);
    let mut heartbeat = every(timing.heartbeat);
    let mut register_retry = every(timing.register_retry);

    let ended = async {
        io.publish().await?;
        loop {
            if running.is_none()
                && let Some(command) = queue.pop_front()
            {
                running_join = io.start(&command);
                running = Some(Box::pin(backend.run(command)));
                io.publish().await?;
            }
            let deadline = io.deadline();
            tokio::select! {
                read = stdin.read_until(b'\n', &mut line) => {
                    match read {
                        Ok(0) => return Err::<(), _>(End::Eof),
                        Ok(_) => {}
                        Err(error) => {
                            eprintln!("dots-net: cannot read stdin: {error}");
                            return Err(End::Eof);
                        }
                    }
                    let handled = handle_line(&line);
                    line.clear();
                    match handled {
                        Err(error) => io.emit(&error).await?,
                        Ok(Command::Secret { id, password }) => io.answer("secret", id, Some(password)).await?,
                        Ok(Command::Cancel { id }) => io.answer("cancel", id, None).await?,
                        Ok(Command::Pause { on }) => {
                            paused = on;
                            if !on && refreshing.is_none() {
                                refreshing = Some(Box::pin(backend.tailscale()));
                            }
                            io.emit(&result("pause", None)).await?;
                        }
                        Ok(command) => queue.push_back(command),
                    }
                }
                Some(event) = inbox.events.recv() => io.emit(&event).await?,
                wake = inbox.wakes.recv() => match wake {
                    Some(Wake::Changed) => io.read_networkmanager().await?,
                    Some(Wake::Restarted) => {
                        registered = backend.register().await;
                        register_retry.reset();
                        io.read_networkmanager().await?;
                    }
                    Some(Wake::Lost) | None => {
                        return Err(End::Failed("NetworkManager's signals stopped coming".to_owned()));
                    }
                },
                _ = register_retry.tick(), if !registered => registered = backend.register().await,
                outcome = finish(&mut running) => {
                    running = None;
                    io.finished(&outcome, running_join.take().as_deref());
                    let was_tailscale = matches!(&outcome, Event::Result { cmd, .. } if cmd == "tailscale");
                    io.emit(&outcome).await?;
                    if was_tailscale {
                        // A read that started before the switch would bring the old state back.
                        refreshing = Some(Box::pin(backend.tailscale()));
                    }
                    io.read_networkmanager().await?;
                }
                _ = tailscale_timer.tick(), if !paused && refreshing.is_none() => {
                    refreshing = Some(Box::pin(backend.tailscale()));
                }
                read = finish(&mut refreshing) => {
                    refreshing = None;
                    io.read_tailscale(read).await?;
                }
                _ = heartbeat.tick() => io.read_networkmanager().await?,
                () = sleep_until_some(deadline) => io.publish().await?,
            }
        }
    }
    .await;

    // A join that never connected is given up, like one whose password the user did not give: its connection must
    // not stay saved. Only the network that is up keeps its connection.
    let connected = active_ssid(&io.networkmanager.state);
    let _ = tokio::time::timeout(timing.eof_grace, backend.abandon_joins(connected)).await;
    // Unregistering makes NetworkManager cancel what it is still asking, and lets a new dots-net register.
    backend.stop().await;
    match ended {
        Ok(()) => Ok(()),
        Err(End::Failed(error)) => Err(error),
        Err(End::Eof) => {
            // Nobody reads the results any more: what is queued is dropped, and a running command gets a moment to
            // finish, since NetworkManager may be half way through it.
            drop((refreshing, queue));
            if let Some(command) = running.take()
                && let Ok(outcome) = tokio::time::timeout(timing.eof_grace, command).await
            {
                let _ = io.emit(&outcome).await;
            }
            Ok(())
        }
    }
}

/// The real backend: NetworkManager over the bus, Tailscale's command line and the secret agent.
struct Live {
    nm: Nm,
    agent: Agent,
    joins: Joins,
}

impl Backend for Live {
    async fn snapshot(&self) -> Reading {
        self.nm.read_networkmanager().await
    }

    async fn tailscale(&self) -> Option<Tailscale> {
        tailscale::read().await
    }

    async fn run(&self, command: Command) -> Event {
        commands::run(&self.nm, command, &self.joins).await
    }

    fn answer(&self, id: u64, password: Option<String>) -> bool {
        self.agent.answer(id, password)
    }

    fn joined(&self, ssid: &str) {
        self.agent.joined(ssid);
    }

    async fn abandon_joins(&self, connected: Option<&str>) {
        self.agent.abandon_joins(connected).await;
    }

    async fn register(&self) -> bool {
        let registered = self.agent.register().await;
        if let Err(error) = &registered {
            eprintln!("dots-net: cannot register the secret agent with the restarted NetworkManager: {error}");
        }
        registered.is_ok()
    }

    async fn stop(&self) {
        if let Err(error) = self.agent.stop().await {
            eprintln!("dots-net: cannot unregister the secret agent: {error}");
        }
    }
}

/// Wakes the loop for every change NetworkManager announces, and with [`Wake::Lost`] when that stops.
fn forward_changes(mut changes: Changes, wakes: UnboundedSender<Wake>) {
    tokio::spawn(async move {
        while changes.next().await.is_some() {
            if wakes.send(Wake::Changed).is_err() {
                return;
            }
        }
        let _ = wakes.send(Wake::Lost);
    });
}

/// Wakes the loop when NetworkManager's bus name gets a new owner: it restarted and forgot its agents. Without
/// that watch the heartbeat still reads it again, but the agent stays unregistered.
async fn forward_restarts(conn: &Connection, wakes: UnboundedSender<Wake>) {
    let owners = async {
        DBusProxy::new(conn)
            .await?
            .receive_name_owner_changed_with_args(&[(0, NETWORKMANAGER)])
            .await
    };
    let mut owners = match owners.await {
        Ok(owners) => owners,
        Err(error) => {
            eprintln!("dots-net: cannot watch for NetworkManager restarts: {error}");
            return;
        }
    };
    tokio::spawn(async move {
        while let Some(signal) = next_item(&mut owners).await {
            let has_new_owner = signal.args().is_ok_and(|args| args.new_owner().is_some());
            if has_new_owner && wakes.send(Wake::Restarted).is_err() {
                return;
            }
        }
    });
}

/// `dots-net serve`: connects to NetworkManager, registers the secret agent and runs the loop until stdin closes.
pub async fn serve(stdin: impl AsyncBufRead + Unpin, stdout: impl AsyncWrite + Unpin) -> Result<(), String> {
    let nm = nm::connect()
        .await
        .map_err(|error| format!("cannot reach the system bus: {error}"))?;
    let (wakes_tx, wakes) = unbounded_channel();
    forward_restarts(&nm.conn, wakes_tx.clone()).await;
    // Watching starts before the first read, so no change falls between the two.
    forward_changes(nm.changes().await, wakes_tx);
    let (events_tx, events) = unbounded_channel();
    let joins = Joins::default();
    let agent = Agent::start(&nm.conn, events_tx, joins.clone())
        .await
        .map_err(|error| format!("cannot register the secret agent: {error}"))?;
    let live = Live { nm, agent, joins };
    serve_io(&live, Inbox { wakes, events }, Pipes { stdin, stdout }, &TIMING).await
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::time::Duration;

    use serde_json::{Value, json};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream, Lines, duplex};
    use tokio::sync::Notify;
    use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
    use tokio::time::{sleep, timeout};

    use super::*;
    use crate::protocol::{Network, Vpn};

    const LIMIT: Duration = Duration::from_secs(5);
    const LONG: Duration = Duration::from_secs(3600);

    /// Timing for tests: nothing comes on its own unless a test asks for it.
    fn timing() -> Timing {
        Timing {
            tailscale: LONG,
            heartbeat: LONG,
            register_retry: Duration::from_millis(30),
            eof_grace: Duration::from_millis(100),
            connecting: LONG,
            scanning: LONG,
        }
    }

    /// A backend that answers from fields and remembers what it was asked.
    #[derive(Default)]
    struct Fake {
        state: RefCell<State>,
        last_scan: Cell<i64>,
        activity: Cell<WifiActivity>,
        /// Tailscale as read, once `tailscale_reads` is used up.
        tailscale: RefCell<Option<Tailscale>>,
        tailscale_reads: RefCell<VecDeque<Option<Tailscale>>>,
        /// What NetworkManager shows once a command ran.
        after_run: RefCell<Option<State>>,
        /// The error commands fail with.
        failure: RefCell<Option<String>>,
        /// Commands wait for `gate` while this is set.
        gated: Cell<bool>,
        gate: Notify,
        ran: RefCell<Vec<String>>,
        answers: RefCell<Vec<(u64, Option<String>)>>,
        answer_ok: Cell<bool>,
        joined: RefCell<Vec<String>>,
        /// What registrations return, in turn; then they succeed.
        registrations: RefCell<VecDeque<bool>>,
        registers: Cell<u32>,
        stopped: Cell<bool>,
        /// The shutdown calls, in order.
        calls: RefCell<Vec<String>>,
    }

    impl Backend for Fake {
        async fn snapshot(&self) -> Reading {
            Reading {
                state: self.state.borrow().clone(),
                last_scan: self.last_scan.get(),
                wifi_activity: self.activity.get(),
            }
        }

        async fn tailscale(&self) -> Option<Tailscale> {
            let scripted = self.tailscale_reads.borrow_mut().pop_front();
            scripted.unwrap_or_else(|| self.tailscale.borrow().clone())
        }

        async fn run(&self, command: Command) -> Event {
            self.ran.borrow_mut().push(format!("{command:?}"));
            if self.gated.get() {
                self.gate.notified().await;
            }
            if let Some(state) = self.after_run.take() {
                *self.state.borrow_mut() = state;
            }
            let error = self.failure.borrow().clone();
            Event::Result {
                cmd: commands::name(&command).into(),
                ok: error.is_none(),
                error,
            }
        }

        fn answer(&self, id: u64, password: Option<String>) -> bool {
            self.answers.borrow_mut().push((id, password));
            self.answer_ok.get()
        }

        fn joined(&self, ssid: &str) {
            self.joined.borrow_mut().push(ssid.to_owned());
        }

        async fn abandon_joins(&self, connected: Option<&str>) {
            self.calls.borrow_mut().push(format!("abandon_joins({connected:?})"));
        }

        async fn register(&self) -> bool {
            self.registers.set(self.registers.get() + 1);
            self.registrations.borrow_mut().pop_front().unwrap_or(true)
        }

        async fn stop(&self) {
            self.calls.borrow_mut().push("stop".to_owned());
            self.stopped.set(true);
        }
    }

    fn wifi(ssid: &str) -> Network {
        Network {
            ssid: ssid.into(),
            signal: 3,
            secured: true,
            saved: Some(format!("uuid-{ssid}")),
            active: true,
        }
    }

    fn vpn(name: &str, active: bool) -> Vpn {
        Vpn {
            uuid: format!("uuid-{name}"),
            name: name.into(),
            kind: "wireguard".into(),
            active,
        }
    }

    fn tailscale_state(running: bool, tailnet: &str) -> Tailscale {
        Tailscale {
            installed: true,
            running,
            tailnet: tailnet.into(),
        }
    }

    fn toast(text: &str, key: &str) -> Event {
        Event::Toast {
            text: text.into(),
            key: Some(key.into()),
        }
    }

    /// The test's ends of a running `serve_io`: its stdin, its stdout, and the background senders.
    struct Harness {
        stdin: DuplexStream,
        stdout: Lines<BufReader<DuplexStream>>,
        wakes: UnboundedSender<Wake>,
        events: UnboundedSender<Event>,
    }

    impl Harness {
        async fn send(&mut self, line: &str) {
            self.stdin.write_all(format!("{line}\n").as_bytes()).await.unwrap();
        }

        async fn line(&mut self) -> Value {
            let line = timeout(LIMIT, self.stdout.next_line())
                .await
                .expect("a line in time")
                .unwrap()
                .expect("stdout still open");
            serde_json::from_str(&line).unwrap_or_else(|e| panic!("{e}: {line}"))
        }

        /// The next line, which must be a state.
        async fn state(&mut self) -> Value {
            let line = self.line().await;
            line.get("state")
                .unwrap_or_else(|| panic!("not a state: {line}"))
                .clone()
        }

        /// Whether nothing more comes out within a short while.
        async fn quiet(&mut self) -> bool {
            timeout(Duration::from_millis(200), self.stdout.next_line())
                .await
                .is_err()
        }
    }

    /// Runs `serve_io` on `fake` while `test` drives it, then closes stdin and returns what `serve_io` returned.
    async fn with_serve_timed<F>(fake: &Fake, timing: Timing, test: impl FnOnce(Harness) -> F) -> Result<(), String>
    where
        F: Future<Output = Harness>,
    {
        let (stdin, serve_stdin) = duplex(4096);
        let (serve_stdout, stdout) = duplex(1 << 16);
        let (wakes, wakes_rx) = unbounded_channel();
        let (events, events_rx) = unbounded_channel();
        let inbox = Inbox {
            wakes: wakes_rx,
            events: events_rx,
        };
        let harness = Harness {
            stdin,
            stdout: BufReader::new(stdout).lines(),
            wakes,
            events,
        };
        let pipes = Pipes {
            stdin: BufReader::new(serve_stdin),
            stdout: serve_stdout,
        };
        let serving = serve_io(fake, inbox, pipes, &timing);
        let driving = async {
            let harness = test(harness).await;
            // Closing stdin is the end; stdout and the senders stay open until serve_io has returned.
            let Harness {
                stdin,
                stdout,
                wakes,
                events,
            } = harness;
            drop(stdin);
            (stdout, wakes, events)
        };
        let (served, _keep) = timeout(LIMIT, async { tokio::join!(serving, driving) })
            .await
            .expect("serve_io ends after stdin closes");
        served
    }

    async fn with_serve<F>(fake: &Fake, test: impl FnOnce(Harness) -> F) -> Result<(), String>
    where
        F: Future<Output = Harness>,
    {
        with_serve_timed(fake, timing(), test).await
    }

    /// Runs `serve_io` on `fake` with this input, already closed, and returns what it returned and wrote.
    async fn serve_input(fake: &Fake, input: &str, wakes: Vec<Wake>) -> (Result<(), String>, Vec<Value>) {
        let (mut stdin, serve_stdin) = duplex(4096);
        let (serve_stdout, stdout) = duplex(1 << 16);
        let (wakes_tx, wakes_rx) = unbounded_channel();
        let (_events, events) = unbounded_channel();
        for wake in wakes {
            wakes_tx.send(wake).unwrap();
        }
        stdin.write_all(input.as_bytes()).await.unwrap();
        drop(stdin);
        let pipes = Pipes {
            stdin: BufReader::new(serve_stdin),
            stdout: serve_stdout,
        };
        let served = timeout(
            LIMIT,
            serve_io(
                fake,
                Inbox {
                    wakes: wakes_rx,
                    events,
                },
                pipes,
                &timing(),
            ),
        )
        .await
        .expect("serve_io ends");
        let mut lines = BufReader::new(stdout).lines();
        let mut out = Vec::new();
        while let Some(line) = lines.next_line().await.unwrap() {
            out.push(serde_json::from_str(&line).unwrap());
        }
        drop(wakes_tx);
        (served, out)
    }

    fn connecting(answered: bool, until: Instant) -> Connecting {
        Connecting {
            ssid: "Café".to_owned(),
            until,
            answered,
            seen_activating: false,
        }
    }

    #[test]
    fn a_join_is_judged_by_the_network_the_device_and_the_clock() {
        use WifiActivity::{Activating, Failed, Idle, NeedsPassword};
        let now = Instant::now();
        let (soon, past) = (now + LONG, now);
        let cafe = Some("Café");

        let mut unanswered = connecting(false, soon);
        assert_eq!(
            unanswered.progress(None, Failed, now),
            Progress::Going,
            "not this join's failure"
        );
        assert_eq!(
            unanswered.progress(cafe, Idle, now),
            Progress::Going,
            "not yet its network"
        );
        assert_eq!(connecting(false, past).progress(None, Idle, now), Progress::Unsettled);

        assert_eq!(connecting(true, soon).progress(cafe, Idle, now), Progress::Joined);
        assert_eq!(
            connecting(true, soon).progress(Some("Home"), Idle, now),
            Progress::Going,
            "another network"
        );
        assert_eq!(connecting(true, soon).progress(None, Failed, now), Progress::Failed);

        let mut join = connecting(true, soon);
        assert_eq!(join.progress(None, Idle, now), Progress::Going, "not started yet");
        assert_eq!(join.progress(None, Activating, now), Progress::Going);
        assert_eq!(join.progress(None, NeedsPassword, now), Progress::Going);
        assert_eq!(
            join.progress(None, Idle, now),
            Progress::Failed,
            "it was at it, and is not any more"
        );

        assert_eq!(
            connecting(true, past).progress(None, Idle, now),
            Progress::Failed,
            "out of time"
        );
        assert_eq!(
            connecting(true, past).progress(None, Activating, now),
            Progress::Unsettled
        );
        assert_eq!(
            connecting(true, past).progress(None, NeedsPassword, now),
            Progress::Unsettled
        );
        assert_eq!(
            connecting(true, past).progress(cafe, Idle, now),
            Progress::Joined,
            "up just in time"
        );
    }

    #[test]
    fn bad_line_reports_error() {
        let expected = |error: &str| Event::Result {
            cmd: "?".into(),
            ok: false,
            error: Some(error.into()),
        };
        assert_eq!(handle_line(b"not json"), Err(expected("invalid JSON")));
        assert_eq!(handle_line(br#"{"cmd":"x"}"#), Err(expected("invalid command")));
        assert_eq!(handle_line(b""), Err(expected("invalid JSON")));
        assert_eq!(
            handle_line(b"{\"cmd\":\"secret\",\"id\":1,\"password\":\"\xffhunter2\"}"),
            Err(expected("invalid JSON")),
            "not UTF-8"
        );
        assert_eq!(handle_line(br#"{"cmd":"scan"}"#), Ok(Command::Scan));
        assert_eq!(handle_line(b"{\"cmd\":\"scan\"}\r"), Ok(Command::Scan), "CRLF line");
    }

    #[tokio::test]
    async fn bad_line_is_answered_without_echoing_it() {
        let fake = Fake::default();
        let served = with_serve(&fake, |mut io| async move {
            io.state().await;
            io.send(r#"{"cmd":"secret","id":1,"password":hunter2}"#).await;
            let answer = io.line().await;
            assert_eq!(
                answer,
                json!({"result": {"cmd": "?", "ok": false, "error": "invalid JSON"}})
            );
            assert!(!answer.to_string().contains("hunter2"));
            io
        })
        .await;
        assert_eq!(served, Ok(()));
        assert!(fake.ran.borrow().is_empty());
    }

    #[tokio::test]
    async fn stdin_eof_ends_serve() {
        let fake = Fake::default();
        let served = with_serve(&fake, |mut io| async move {
            io.state().await;
            io
        })
        .await;
        assert_eq!(served, Ok(()));
        assert!(fake.stopped.get(), "the agent is unregistered before serve returns");
    }

    #[tokio::test]
    async fn eof_gives_up_the_joins_that_never_connected_before_the_agent_stops() {
        let fake = Fake::default();
        fake.state.borrow_mut().networks = vec![wifi("Home")];
        let served = with_serve(&fake, |mut io| async move {
            io.state().await;
            io
        })
        .await;
        assert_eq!(served, Ok(()));
        assert_eq!(
            *fake.calls.borrow(),
            [r#"abandon_joins(Some("Home"))"#, "stop"],
            "all but the network that is up go, and before the agent leaves"
        );
    }

    #[tokio::test]
    async fn eof_with_no_network_up_gives_up_every_join() {
        let fake = Fake::default();
        with_serve(&fake, |mut io| async move {
            io.state().await;
            io
        })
        .await
        .unwrap();
        assert_eq!(*fake.calls.borrow(), ["abandon_joins(None)", "stop"]);
    }

    #[tokio::test]
    async fn a_failing_serve_gives_up_the_joins_too() {
        let fake = Fake::default();
        let (_stdin, serve_stdin) = duplex(4096);
        let (serve_stdout, _stdout) = duplex(1 << 16);
        let (wakes_tx, wakes) = unbounded_channel();
        let (_events, events) = unbounded_channel();
        wakes_tx.send(Wake::Lost).unwrap();
        let pipes = Pipes {
            stdin: BufReader::new(serve_stdin),
            stdout: serve_stdout,
        };
        let served = timeout(LIMIT, serve_io(&fake, Inbox { wakes, events }, pipes, &timing()))
            .await
            .expect("ends");
        assert!(served.is_err());
        assert_eq!(*fake.calls.borrow(), ["abandon_joins(None)", "stop"]);
    }

    #[tokio::test]
    async fn a_command_running_at_eof_still_gets_its_result() {
        let fake = Fake::default();
        let (served, out) = serve_input(&fake, "{\"cmd\":\"forget\",\"uuid\":\"u\"}\n", vec![]).await;
        assert_eq!(served, Ok(()));
        assert!(fake.stopped.get());
        assert!(out[0].get("state").is_some(), "{out:?}");
        assert_eq!(
            out.last(),
            Some(&json!({"result": {"cmd": "forget", "ok": true, "error": null}}))
        );
    }

    #[tokio::test]
    async fn eof_does_not_wait_for_a_command_that_never_ends_nor_run_the_queue() {
        let fake = Fake::default();
        fake.gated.set(true);
        let input = "{\"cmd\":\"forget\",\"uuid\":\"a\"}\n{\"cmd\":\"forget\",\"uuid\":\"b\"}\n";
        let (served, out) = serve_input(&fake, input, vec![]).await;
        assert_eq!(served, Ok(()));
        assert!(fake.stopped.get());
        assert_eq!(*fake.ran.borrow(), [r#"Forget { uuid: "a" }"#], "the queue is dropped");
        assert!(out.iter().all(|line| line.get("result").is_none()), "{out:?}");
    }

    #[tokio::test]
    async fn lost_watcher_ends_serve_with_an_error() {
        let fake = Fake::default();
        let (_stdin, serve_stdin) = duplex(4096);
        let (serve_stdout, _stdout) = duplex(1 << 16);
        let (wakes_tx, wakes) = unbounded_channel();
        let (_events, events) = unbounded_channel();
        wakes_tx.send(Wake::Lost).unwrap();
        let pipes = Pipes {
            stdin: BufReader::new(serve_stdin),
            stdout: serve_stdout,
        };
        let served = timeout(LIMIT, serve_io(&fake, Inbox { wakes, events }, pipes, &timing()))
            .await
            .expect("ends");
        assert!(served.is_err());
        assert!(fake.stopped.get());
    }

    #[tokio::test]
    async fn a_command_gets_its_result_then_the_new_state() {
        let fake = Fake::default();
        with_serve(&fake, |mut io| async {
            io.state().await;
            *fake.after_run.borrow_mut() = Some(State {
                wired: crate::protocol::Wired {
                    available: true,
                    connected: true,
                },
                ..State::default()
            });
            io.send(r#"{"cmd":"disconnect","uuid":"u"}"#).await;
            assert_eq!(io.line().await["result"]["cmd"], "disconnect");
            assert_eq!(io.state().await["wired"]["connected"], true);
            io
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn state_is_sent_only_when_it_changed() {
        let fake = Fake::default();
        with_serve(&fake, |mut io| async {
            io.state().await;
            io.wakes.send(Wake::Changed).unwrap();
            assert!(io.quiet().await, "nothing changed");
            fake.state.borrow_mut().wired.connected = true;
            io.wakes.send(Wake::Changed).unwrap();
            assert_eq!(io.state().await["wired"]["connected"], true);
            io
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn a_restart_registers_again_and_reads_again() {
        let fake = Fake::default();
        with_serve(&fake, |mut io| async {
            io.state().await;
            fake.state.borrow_mut().wifi.enabled = true;
            io.wakes.send(Wake::Restarted).unwrap();
            assert_eq!(io.state().await["wifi"]["enabled"], true);
            assert_eq!(fake.registers.get(), 1);
            io
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn a_failed_registration_is_tried_again_until_it_works() {
        let fake = Fake::default();
        fake.registrations.borrow_mut().extend([false, false]);
        with_serve(&fake, |mut io| async {
            io.state().await;
            io.wakes.send(Wake::Restarted).unwrap();
            timeout(LIMIT, async {
                while fake.registers.get() < 3 {
                    sleep(Duration::from_millis(10)).await;
                }
            })
            .await
            .expect("registered again after the failures");
            sleep(Duration::from_millis(150)).await;
            assert_eq!(fake.registers.get(), 3, "no more tries once it worked");
            io
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn agent_events_pass_through() {
        let fake = Fake::default();
        with_serve(&fake, |mut io| async move {
            io.state().await;
            io.events.send(toast("hello", "vpn")).unwrap();
            assert_eq!(io.line().await["toast"]["text"], "hello");
            io
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn secret_answers_go_to_the_agent_and_an_expired_one_is_reported() {
        let fake = Fake::default();
        with_serve(&fake, |mut io| async {
            io.state().await;
            fake.answer_ok.set(true);
            io.send(r#"{"cmd":"secret","id":4,"password":"pw"}"#).await;
            assert_eq!(
                io.line().await,
                json!({"result": {"cmd": "secret", "ok": true, "error": null}})
            );
            fake.answer_ok.set(false);
            io.send(r#"{"cmd":"cancel","id":5}"#).await;
            assert_eq!(
                io.line().await,
                json!({"result": {"cmd": "cancel", "ok": false, "error": "request expired"}})
            );
            io
        })
        .await
        .unwrap();
        assert_eq!(*fake.answers.borrow(), [(4, Some("pw".to_owned())), (5, None)]);
        assert!(
            fake.ran.borrow().is_empty(),
            "secrets never reach NetworkManager commands"
        );
    }

    #[tokio::test]
    async fn a_secret_answer_does_not_wait_for_a_running_command() {
        let fake = Fake::default();
        fake.gated.set(true);
        fake.answer_ok.set(true);
        with_serve(&fake, |mut io| async {
            io.state().await;
            io.send(r#"{"cmd":"forget","uuid":"u"}"#).await;
            io.send(r#"{"cmd":"cancel","id":2}"#).await;
            assert_eq!(
                io.line().await,
                json!({"result": {"cmd": "cancel", "ok": true, "error": null}})
            );
            fake.gate.notify_one();
            assert_eq!(io.line().await["result"]["cmd"], "forget");
            io
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn the_first_state_brings_no_toasts_and_later_changes_do() {
        let fake = Fake::default();
        fake.state.borrow_mut().networks = vec![wifi("Home")];
        *fake.tailscale.borrow_mut() = Some(tailscale_state(true, "example.ts.net"));
        with_serve(&fake, |mut io| async {
            let first = io.state().await;
            assert_eq!(
                first["tailscale"]["running"], true,
                "Tailscale is read before the first state"
            );
            assert!(io.quiet().await, "no toasts for the first state");
            fake.state.borrow_mut().networks = vec![wifi("Café")];
            io.wakes.send(Wake::Changed).unwrap();
            io.state().await;
            assert_eq!(
                io.line().await,
                json!({"toast": {"text": "Connected to Café", "key": "network"}})
            );
            io
        })
        .await
        .unwrap();
        assert_eq!(*fake.joined.borrow(), ["Home", "Café"]);
    }

    #[tokio::test]
    async fn a_connect_is_connecting_until_the_network_is_active() {
        let fake = Fake::default();
        fake.gated.set(true);
        with_serve(&fake, |mut io| async {
            assert_eq!(io.state().await["connecting"], Value::Null);
            io.send(r#"{"cmd":"connect","ssid":"Café","password":"pw"}"#).await;
            assert_eq!(io.state().await["connecting"], "Café", "from the start of the command");
            fake.gate.notify_one();
            assert_eq!(io.line().await["result"]["ok"], true);
            assert!(
                io.quiet().await,
                "still connecting: NetworkManager has not said it is up"
            );
            fake.activity.set(WifiActivity::Activating);
            io.wakes.send(Wake::Changed).unwrap();
            assert!(io.quiet().await, "activating is no news");
            fake.state.borrow_mut().networks = vec![wifi("Café")];
            fake.activity.set(WifiActivity::Idle);
            io.wakes.send(Wake::Changed).unwrap();
            let state = io.state().await;
            assert_eq!(state["connecting"], Value::Null);
            assert_eq!(state["error"], Value::Null, "the network is up: nothing failed");
            assert_eq!(state["networks"][0]["active"], true);
            io
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn the_network_being_active_before_the_result_does_not_end_connecting() {
        let fake = Fake::default();
        fake.gated.set(true);
        with_serve(&fake, |mut io| async {
            io.state().await;
            io.send(r#"{"cmd":"connect","ssid":"Café"}"#).await;
            assert_eq!(io.state().await["connecting"], "Café");
            fake.state.borrow_mut().networks = vec![wifi("Café")];
            io.wakes.send(Wake::Changed).unwrap();
            assert_eq!(io.state().await["connecting"], "Café", "the command is not done");
            assert_eq!(io.line().await["toast"]["text"], "Connected to Café");
            fake.gate.notify_one();
            assert_eq!(io.line().await["result"]["ok"], true);
            assert_eq!(io.state().await["connecting"], Value::Null);
            io
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn activating_a_saved_network_is_connecting_to_its_ssid() {
        let fake = Fake::default();
        fake.gated.set(true);
        fake.state.borrow_mut().networks = vec![Network {
            active: false,
            ..wifi("Home")
        }];
        with_serve(&fake, |mut io| async {
            io.state().await;
            io.send(r#"{"cmd":"activate","uuid":"uuid-Home"}"#).await;
            assert_eq!(io.state().await["connecting"], "Home");
            fake.gate.notify_one();
            io
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn a_failed_connect_ends_connecting_and_shows_the_error_until_the_next_command() {
        let fake = Fake::default();
        *fake.failure.borrow_mut() = Some("Café is out of range".into());
        with_serve(&fake, |mut io| async {
            io.state().await;
            io.send(r#"{"cmd":"connect","ssid":"Café"}"#).await;
            assert_eq!(io.state().await["connecting"], "Café");
            assert_eq!(io.line().await["result"]["error"], "Café is out of range");
            let state = io.state().await;
            assert_eq!(state["connecting"], Value::Null);
            assert_eq!(state["error"], "Café is out of range");
            *fake.failure.borrow_mut() = None;
            io.send(r#"{"cmd":"forget","uuid":"u"}"#).await;
            assert_eq!(
                io.state().await["error"],
                Value::Null,
                "cleared when the next command starts"
            );
            assert_eq!(io.line().await["result"]["ok"], true);
            io
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn a_scan_keeps_the_last_error() {
        let fake = Fake::default();
        *fake.failure.borrow_mut() = Some("Café is out of range".into());
        with_serve(&fake, |mut io| async {
            io.state().await;
            io.send(r#"{"cmd":"connect","ssid":"Café"}"#).await;
            io.state().await;
            io.line().await;
            assert_eq!(io.state().await["error"], "Café is out of range");
            *fake.failure.borrow_mut() = None;
            io.send(r#"{"cmd":"scan"}"#).await;
            let state = io.state().await;
            assert_eq!(state["wifi"]["scanning"], true);
            assert_eq!(
                state["error"], "Café is out of range",
                "the flyout scans every 10 s; that must not wipe the error"
            );
            io
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn connecting_ends_after_its_limit() {
        let fake = Fake::default();
        let timing = Timing {
            connecting: Duration::from_millis(150),
            ..timing()
        };
        with_serve_timed(&fake, timing, |mut io| async {
            io.state().await;
            io.send(r#"{"cmd":"connect","ssid":"Café"}"#).await;
            assert_eq!(io.state().await["connecting"], "Café");
            assert_eq!(io.line().await["result"]["ok"], true);
            let state = io.state().await;
            assert_eq!(state["connecting"], Value::Null);
            assert_eq!(
                state["error"], "Could not connect to Café",
                "the network is not up at the limit"
            );
            io
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn a_join_still_working_at_its_limit_ends_connecting_without_an_error() {
        for activity in [WifiActivity::Activating, WifiActivity::NeedsPassword] {
            let fake = Fake::default();
            fake.activity.set(activity);
            let timing = Timing {
                connecting: Duration::from_millis(150),
                ..timing()
            };
            with_serve_timed(&fake, timing, |mut io| async {
                io.state().await;
                io.send(r#"{"cmd":"connect","ssid":"Café"}"#).await;
                assert_eq!(io.state().await["connecting"], "Café");
                assert_eq!(io.line().await["result"]["ok"], true);
                let state = io.state().await;
                assert_eq!(state["connecting"], Value::Null, "{activity:?}");
                assert_eq!(
                    state["error"],
                    Value::Null,
                    "still on its way, or waiting for the user: {activity:?}"
                );
                io
            })
            .await
            .unwrap();
        }
    }

    #[tokio::test]
    async fn a_join_the_device_leaves_without_the_network_being_up_shows_an_error() {
        let fake = Fake::default();
        with_serve(&fake, |mut io| async {
            io.state().await;
            io.send(r#"{"cmd":"connect","ssid":"Café"}"#).await;
            assert_eq!(io.state().await["connecting"], "Café");
            assert_eq!(io.line().await["result"]["ok"], true);
            fake.activity.set(WifiActivity::Activating);
            io.wakes.send(Wake::Changed).unwrap();
            assert!(io.quiet().await, "on its way: still connecting");
            fake.activity.set(WifiActivity::Idle);
            io.wakes.send(Wake::Changed).unwrap();
            let state = io.state().await;
            assert_eq!(state["connecting"], Value::Null);
            assert_eq!(state["error"], "Could not connect to Café");
            io
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn a_device_that_failed_ends_the_join_with_an_error_at_once() {
        let fake = Fake::default();
        with_serve(&fake, |mut io| async {
            io.state().await;
            io.send(r#"{"cmd":"connect","ssid":"Café"}"#).await;
            assert_eq!(io.state().await["connecting"], "Café");
            assert_eq!(io.line().await["result"]["ok"], true);
            fake.activity.set(WifiActivity::Failed);
            io.wakes.send(Wake::Changed).unwrap();
            let state = io.state().await;
            assert_eq!(state["connecting"], Value::Null);
            assert_eq!(state["error"], "Could not connect to Café");
            io
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn the_device_is_not_judged_before_the_command_is_done() {
        let fake = Fake::default();
        fake.gated.set(true);
        with_serve(&fake, |mut io| async {
            io.state().await;
            io.send(r#"{"cmd":"connect","ssid":"Café"}"#).await;
            assert_eq!(io.state().await["connecting"], "Café");
            fake.activity.set(WifiActivity::Failed);
            io.wakes.send(Wake::Changed).unwrap();
            assert!(io.quiet().await, "a failure from before the command is not this join's");
            fake.activity.set(WifiActivity::Idle);
            fake.gate.notify_one();
            assert_eq!(io.line().await["result"]["ok"], true);
            io
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn giving_up_the_password_ends_connecting_without_an_error() {
        let fake = Fake::default();
        fake.answer_ok.set(true);
        with_serve(&fake, |mut io| async {
            io.state().await;
            io.send(r#"{"cmd":"connect","ssid":"Café"}"#).await;
            assert_eq!(io.state().await["connecting"], "Café");
            assert_eq!(io.line().await["result"]["ok"], true);
            fake.activity.set(WifiActivity::NeedsPassword);
            io.wakes.send(Wake::Changed).unwrap();
            assert!(io.quiet().await);
            io.send(r#"{"cmd":"cancel","id":3}"#).await;
            assert_eq!(io.line().await["result"]["cmd"], "cancel");
            let state = io.state().await;
            assert_eq!(state["connecting"], Value::Null);
            fake.activity.set(WifiActivity::Idle);
            io.wakes.send(Wake::Changed).unwrap();
            assert!(
                io.quiet().await,
                "NetworkManager failing the join is the user's own doing"
            );
            io
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn a_scan_is_scanning_until_the_last_scan_changes() {
        let fake = Fake::default();
        with_serve(&fake, |mut io| async {
            assert_eq!(io.state().await["wifi"]["scanning"], false);
            io.send(r#"{"cmd":"scan"}"#).await;
            assert_eq!(
                io.state().await["wifi"]["scanning"],
                true,
                "serve sets it, not NetworkManager"
            );
            assert_eq!(io.line().await["result"]["cmd"], "scan");
            io.wakes.send(Wake::Changed).unwrap();
            assert!(io.quiet().await, "no new scan yet");
            fake.last_scan.set(1234);
            io.wakes.send(Wake::Changed).unwrap();
            assert_eq!(io.state().await["wifi"]["scanning"], false);
            io
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn scanning_ends_after_its_limit() {
        let fake = Fake::default();
        let timing = Timing {
            scanning: Duration::from_millis(150),
            ..timing()
        };
        with_serve_timed(&fake, timing, |mut io| async {
            io.state().await;
            io.send(r#"{"cmd":"scan"}"#).await;
            assert_eq!(io.state().await["wifi"]["scanning"], true);
            assert_eq!(io.line().await["result"]["cmd"], "scan");
            assert_eq!(io.state().await["wifi"]["scanning"], false);
            io
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn a_tailscale_read_that_fails_keeps_what_was_read_before() {
        let fake = Fake::default();
        *fake.tailscale.borrow_mut() = Some(tailscale_state(true, "example.ts.net"));
        let timing = Timing {
            tailscale: Duration::from_millis(20),
            ..timing()
        };
        with_serve_timed(&fake, timing, |mut io| async {
            assert_eq!(io.state().await["tailscale"]["running"], true);
            fake.tailscale_reads.borrow_mut().extend([None, None]);
            assert!(io.quiet().await, "no state and no VPN down/up toasts");
            assert!(fake.tailscale_reads.borrow().is_empty(), "both failed reads happened");
            io
        })
        .await
        .unwrap();
    }

    #[test]
    fn tailscale_is_not_running_after_failing_reads_in_a_row() {
        let running = tailscale_state(true, "example.ts.net");
        let mut cached = running.clone();
        let mut failures = 0;
        for _ in 1..MAX_FAILED_TAILSCALE_READS {
            (cached, failures) = next_tailscale(&cached, failures, None);
            assert_eq!(cached, running);
        }
        (cached, failures) = next_tailscale(&cached, failures, None);
        assert_eq!(
            cached,
            tailscale::not_answering(),
            "a daemon that is down is not running"
        );
        let (cached, failures) = next_tailscale(&cached, failures, Some(running.clone()));
        assert_eq!((cached, failures), (running, 0));
    }

    #[test]
    fn toasts_follow_wifi_vpn_and_tailscale_changes() {
        let before = State {
            networks: vec![wifi("Home")],
            vpns: vec![vpn("FI-33", true), vpn("FI-62", false), vpn("Gone", true)],
            tailscale: tailscale_state(false, ""),
            ..State::default()
        };
        let after = State {
            networks: vec![],
            vpns: vec![vpn("FI-33", false), vpn("FI-62", true)],
            tailscale: tailscale_state(true, "example.ts.net"),
            ..State::default()
        };
        assert_eq!(
            toasts(&before, &after),
            [
                toast("Wi-Fi disconnected", "network"),
                toast("VPN down: FI-33", "vpn"),
                toast("VPN down: Gone", "vpn"),
                toast("VPN up: FI-62", "vpn"),
                toast("VPN up: example.ts.net", "vpn"),
            ]
        );
        let back = State {
            networks: vec![wifi("Home")],
            tailscale: tailscale_state(false, ""),
            ..after.clone()
        };
        assert_eq!(
            toasts(&after, &back),
            [
                toast("Connected to Home", "network"),
                toast("VPN down: example.ts.net", "vpn"),
            ]
        );
        assert_eq!(toasts(&back, &back), []);
        let unnamed_tailnet = State {
            tailscale: tailscale_state(true, ""),
            ..back.clone()
        };
        assert_eq!(toasts(&back, &unnamed_tailnet), [toast("VPN up: Tailscale", "vpn")]);
    }

    #[test]
    fn signal_changes_bring_no_toasts() {
        let before = State {
            networks: vec![
                wifi("Home"),
                Network {
                    active: false,
                    ..wifi("Other")
                },
            ],
            ..State::default()
        };
        let mut after = before.clone();
        after.networks[0].signal = 1;
        after.networks.reverse();
        assert_eq!(toasts(&before, &after), []);
    }
}
