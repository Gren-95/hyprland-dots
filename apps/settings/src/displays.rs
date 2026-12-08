//! Displays panel: the monitors drawn to scale where they are
//! (arrangement.rs), to pick one and, with several, drag one into place;
//! under it the picked monitor's settings: on or off and mirroring with
//! several, then resolution, refresh rate, scale, rotation and position. A
//! change is applied at once (`hyprctl eval hl.monitor(...)`), then asks to
//! be kept: unless Keep is pressed within REVERT_AFTER seconds the previous
//! setup comes back, so a mode without a picture undoes itself. A kept setup
//! is saved to settings.json and settings.lua (hypr.rs), so it holds after a
//! restart.

use iced::widget::{button, container, row, text, text_input};
use iced::{Alignment, Element, Length, Task};
use lucide_iced::bytes as ico;

use crate::arrangement::{self, Drag, Event, Placed};
use crate::hypr::{self, MonitorSetup};
use crate::monitors::{self, Monitor};
use crate::resolutions::split_mode;
use crate::style::{self, Action};
use crate::system;
use crate::ui;

/// Seconds a changed setup waits for Keep.
pub const REVERT_AFTER: u32 = 15;

const SCALES: &[f64] = &[1.0, 1.25, 1.5, 1.75, 2.0];
const ROTATIONS: &[(i64, &str)] = &[(0, "Normal"), (1, "90°"), (2, "180°"), (3, "270°")];

/// `dots-sessiond night status`: on or off; None when it cannot say.
fn read_night() -> Option<bool> {
    let out = system::run_blocking(&system::sessiond(), &["night".into(), "status".into()], None).ok()?;
    match out.trim() {
        "on" => Some(true),
        "off" => Some(false),
        _ => None,
    }
}

fn apply(setup: MonitorSetup) -> Task<Msg> {
    let call = match setup.lua_call() {
        Ok(c) => c,
        Err(e) => return Task::done(Msg::Applied(Err(e))),
    };
    Task::perform(system::run("hyprctl", vec!["eval".into(), call], None), |r| {
        Msg::Applied(r.map(|_| ()))
    })
}

/// A change waiting for Keep.
#[derive(Debug, Clone)]
struct Pending {
    previous: MonitorSetup,
    new: MonitorSetup,
    left: u32,
}

#[derive(Default)]
pub struct State {
    monitors: Option<Result<Vec<Monitor>, String>>,
    /// The monitors in the layout, for arrangement::view.
    placed: Vec<Placed>,
    /// The monitor whose settings show.
    selected: Option<String>,
    drag: Option<Drag>,
    /// The pointer over the layout, in logical pixels.
    cursor: Option<(f64, f64)>,
    pending: Option<Pending>,
    night: Option<bool>,
    position_draft: Option<(String, String)>,
    busy: bool,
    error: Option<String>,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Load,
    Loaded(Result<Vec<Monitor>, String>),
    NightRead(Option<bool>),
    Night(bool),
    NightDone(Result<(), String>),
    Arrange(Event),
    Select(String),
    /// Switch an output on or off.
    Use(String, bool),
    /// Show another output's picture on this one ("" for its own).
    Mirror(String, String),
    Change(MonitorSetup),
    PositionText(String, String),
    SavePosition(String),
    Applied(Result<(), String>),
    Keep,
    Revert,
    Second,
    Saved(Result<(), String>),
}

impl State {
    /// A change is waiting for Keep: the app ticks every second.
    pub fn counting(&self) -> bool {
        self.pending.is_some()
    }

    fn list(&self) -> &[Monitor] {
        match &self.monitors {
            Some(Ok(list)) => list,
            _ => &[],
        }
    }

    fn current(&self, output: &str) -> Option<MonitorSetup> {
        self.list().iter().find(|m| m.name == output).map(|m| m.setup.clone())
    }

    fn idle(&self) -> bool {
        !self.busy && self.pending.is_none()
    }

    /// A drag, click or key in the layout.
    fn arrange(&mut self, event: Event) -> Task<Msg> {
        match event {
            Event::Hover(x, y) => {
                self.cursor = Some((x, y));
                let start = self
                    .drag
                    .as_ref()
                    .and_then(|d| self.placed.iter().find(|p| p.tile.output == d.output))
                    .map(|p| (p.tile.x, p.tile.y));
                if let (Some(d), Some(start)) = (&mut self.drag, start) {
                    d.follow((x, y), start);
                }
            }
            Event::Pick(output) => self.selected = Some(output),
            Event::Grab(output) => {
                let tile = self
                    .placed
                    .iter()
                    .find(|p| p.tile.output == output)
                    .map(|p| p.tile.clone());
                if let (Some(t), Some((x, y)), true) = (tile, self.cursor, self.placed.len() > 1 && self.idle()) {
                    self.drag = Some(Drag {
                        output: output.clone(),
                        grab: (x - t.x, y - t.y),
                        at: (t.x, t.y),
                        moved: false,
                    });
                }
                self.selected = Some(output);
            }
            Event::Drop => {
                let Some(d) = self.drag.take().filter(|d| d.moved) else {
                    return Task::none();
                };
                let Some(moving) = self.placed.iter().find(|p| p.tile.output == d.output) else {
                    return Task::none();
                };
                let others: Vec<_> = self
                    .placed
                    .iter()
                    .filter(|p| p.tile.output != d.output)
                    .map(|p| p.tile.clone())
                    .collect();
                let (x, y) = arrangement::snap(&moving.tile, d.at.0, d.at.1, &others);
                let Some(mut setup) = self.current(&d.output) else {
                    return Task::none();
                };
                let position = format!("{x}x{y}");
                if setup.position == position {
                    return Task::none();
                }
                setup.position = position;
                return self.update(Msg::Change(setup));
            }
            Event::Leave => {
                self.drag = None;
                self.cursor = None;
            }
        }
        Task::none()
    }

    pub fn update(&mut self, msg: Msg) -> Task<Msg> {
        match msg {
            Msg::Load => {
                return Task::batch([
                    Task::perform(system::spawn(monitors::read), |r| {
                        Msg::Loaded(r.unwrap_or_else(|| Err("stopped unexpectedly".into())))
                    }),
                    Task::perform(system::spawn(read_night), |r| Msg::NightRead(r.flatten())),
                ]);
            }
            Msg::NightRead(on) => self.night = on,
            Msg::Night(on) => {
                let list = vec!["night".to_owned(), if on { "on" } else { "off" }.to_owned()];
                let run = move || system::run_blocking(&system::sessiond(), &list, None);
                return Task::perform(system::spawn(run), |r| {
                    Msg::NightDone(
                        r.unwrap_or_else(|| Err("night light stopped unexpectedly".into()))
                            .map(|_| ()),
                    )
                });
            }
            Msg::NightDone(r) => {
                self.error = r.err().map(|e| format!("Night light not changed: {e}"));
                return Task::perform(system::spawn(read_night), |r| Msg::NightRead(r.flatten()));
            }
            Msg::Loaded(r) => {
                self.placed = r.as_deref().map(monitors::placed).unwrap_or_default();
                self.monitors = Some(r);
                self.busy = false;
                let list = self.list();
                let known = |name: &str| list.iter().any(|m| m.name == name);
                if !self.selected.as_deref().is_some_and(known) {
                    let first = list.iter().find(|m| m.in_layout()).or(list.first());
                    self.selected = first.map(|m| m.name.clone());
                }
            }
            Msg::Arrange(event) => return self.arrange(event),
            Msg::Select(output) => self.selected = Some(output),
            Msg::Use(output, on) => {
                let others_on = self.list().iter().filter(|m| m.name != output && m.on()).count();
                if !on && others_on == 0 {
                    self.error = Some("The last display in use stays on".into());
                    return Task::none();
                }
                let place = monitors::free_place(self.list(), &output);
                let Some(mut setup) = self.current(&output) else {
                    return Task::none();
                };
                setup.disabled = !on;
                if on {
                    setup.position = place;
                    setup.mirror = String::new();
                }
                return self.update(Msg::Change(setup));
            }
            Msg::Mirror(output, source) => {
                let Some(mut setup) = self.current(&output) else {
                    return Task::none();
                };
                setup.mirror = source;
                return self.update(Msg::Change(setup));
            }
            Msg::Change(new) => {
                // A second change while one waits keeps the first previous.
                let previous = match &self.pending {
                    Some(p) => p.previous.clone(),
                    None => match self.current(&new.output) {
                        Some(c) => c,
                        None => return Task::none(),
                    },
                };
                if previous.output != new.output {
                    self.error = Some("Keep or undo the other display's change first".into());
                    return Task::none();
                }
                self.busy = true;
                self.error = None;
                self.pending = Some(Pending {
                    previous,
                    new: new.clone(),
                    left: REVERT_AFTER,
                });
                return apply(new);
            }
            Msg::PositionText(output, t) => self.position_draft = Some((output, t)),
            Msg::SavePosition(output) => {
                let Some((_, text)) = self.position_draft.take().filter(|(o, _)| *o == output) else {
                    return Task::none();
                };
                let parts: Vec<&str> = text
                    .split(|c: char| c == ',' || c == 'x' || c.is_whitespace())
                    .filter(|p| !p.is_empty())
                    .collect();
                let (Some(Ok(x)), Some(Ok(y)), 2) = (
                    parts.first().map(|p| p.parse::<i64>()),
                    parts.get(1).map(|p| p.parse::<i64>()),
                    parts.len(),
                ) else {
                    self.error = Some("A position is two whole numbers, like 1920 0".into());
                    return Task::none();
                };
                let Some(mut setup) = self.current(&output) else {
                    return Task::none();
                };
                setup.position = format!("{x}x{y}");
                return self.update(Msg::Change(setup));
            }
            Msg::Applied(r) => {
                self.busy = false;
                if let Err(e) = r {
                    self.error = Some(format!("Not changed: {e}"));
                    self.pending = None;
                }
                return self.update(Msg::Load);
            }
            Msg::Second => {
                if let Some(p) = &mut self.pending {
                    p.left = p.left.saturating_sub(1);
                    if p.left == 0 {
                        return self.update(Msg::Revert);
                    }
                }
            }
            Msg::Revert => {
                if let Some(p) = self.pending.take() {
                    self.busy = true;
                    return apply(p.previous);
                }
            }
            Msg::Keep => {
                if let Some(p) = self.pending.take() {
                    self.busy = true;
                    let new = p.new;
                    return Task::perform(
                        hypr::update(move |s| {
                            s.monitors.retain(|m| m.output != new.output);
                            s.monitors.push(new);
                        }),
                        Msg::Saved,
                    );
                }
            }
            Msg::Saved(r) => {
                self.busy = false;
                self.error = r
                    .err()
                    .map(|e| format!("Applied, but not saved for the next start: {e}"));
            }
        }
        Task::none()
    }

    /// The night light switch, for the Night light section.
    pub fn night_rows(&self) -> Vec<Element<'_, Msg>> {
        let Some(on) = self.night else { return Vec::new() };
        vec![ui::item(
            ico::MOON,
            "Night light".into(),
            "Warmer colours now; Super+Ctrl+N does the same".into(),
            vec![ui::switch(on, Some(Msg::Night))],
        )]
    }

    pub fn rows(&self) -> Vec<Element<'_, Msg>> {
        let list = match &self.monitors {
            None => return vec![ui::note("Looking…")],
            Some(Err(e)) => return vec![ui::note(format!("Could not read the displays: {e}"))],
            Some(Ok(list)) => list,
        };
        let mut rows: Vec<Element<'_, Msg>> = Vec::new();
        if let Some(e) = &self.error {
            rows.push(ui::error(e));
        }
        if let Some(p) = &self.pending {
            rows.push(ui::item(
                ico::CIRCLE_QUESTION_MARK,
                "Keep these display settings?".into(),
                format!("Going back in {} s", p.left),
                vec![ui::button_group(vec![
                    ("Go back", Some(Msg::Revert), Action::Normal),
                    ("Keep", Some(Msg::Keep), Action::Primary),
                ])],
            ));
        }
        let selected = self.selected.as_deref().unwrap_or_default();
        let movable = self.idle() && self.placed.len() > 1;
        let layout = arrangement::view(&self.placed, selected, self.drag.as_ref(), movable).map(Msg::Arrange);
        rows.push(container(layout).padding([12, 14]).into());
        if let Some(outside) = self.outside_layout(list, selected) {
            rows.push(outside);
        }
        if let Some(m) = list.iter().find(|m| m.name == selected) {
            rows.push(self.header(m, list));
            let own = if m.on() { self.monitor_rows(m, list) } else { Vec::new() };
            let last = own.len().saturating_sub(1);
            rows.extend(own.into_iter().enumerate().map(|(i, r)| ui::branch(r, i == last)));
        }
        rows
    }

    /// The monitors that are not drawn in the layout (off, or mirroring),
    /// as buttons that pick them.
    fn outside_layout<'a>(&'a self, list: &'a [Monitor], selected: &str) -> Option<Element<'a, Msg>> {
        let outside: Vec<&Monitor> = list.iter().filter(|m| !m.in_layout()).collect();
        if outside.is_empty() {
            return None;
        }
        let buttons = outside.into_iter().map(|m| {
            let state = if m.on() {
                let source = list.iter().find(|o| o.name == m.setup.mirror);
                format!(
                    "mirrors {}",
                    source.map_or(m.setup.mirror.as_str(), |o| o.title.as_str())
                )
            } else {
                "off".to_string()
            };
            let kind = if m.name == selected {
                Action::Primary
            } else {
                Action::Normal
            };
            button(text(format!("{} · {state}", m.title)).size(13))
                .on_press(Msg::Select(m.name.clone()))
                .padding([5, 10])
                .style(style::action(kind))
                .into()
        });
        let line = row![text("Not in the layout").size(13).color(style::MUTED_DEEP)]
            .extend(buttons)
            .spacing(8)
            .align_y(Alignment::Center);
        Some(container(line).padding([0, 14]).into())
    }

    /// The picked monitor: its name, size and model, and with several, a
    /// switch that turns it on or off.
    fn header<'a>(&'a self, m: &'a Monitor, list: &'a [Monitor]) -> Element<'a, Msg> {
        let glyph = if m.builtin { ico::LAPTOP } else { ico::MONITOR };
        let mut about: Vec<&str> = vec![m.name.as_str()];
        if !m.size.is_empty() {
            about.push(m.size.as_str());
        }
        if !m.description.is_empty() && m.description != m.title {
            about.push(m.description.as_str());
        }
        let mut controls = Vec::new();
        if list.len() > 1 {
            // The last monitor in use cannot be switched off.
            let alone = m.on() && list.iter().filter(|o| o.on()).count() == 1;
            let name = m.name.clone();
            let toggle = (self.idle() && !alone).then_some(move |on| Msg::Use(name.clone(), on));
            controls.push(ui::switch(m.on(), toggle));
        }
        ui::thing(glyph, m.title.clone(), about.join(" · "), controls)
    }

    fn monitor_rows<'a>(&'a self, m: &'a Monitor, list: &'a [Monitor]) -> Vec<Element<'a, Msg>> {
        let idle = self.idle();
        let several = list.len() > 1;
        let with = |edit: &dyn Fn(&mut MonitorSetup)| {
            let mut s = m.setup.clone();
            edit(&mut s);
            Msg::Change(s)
        };
        let (width, height, rate) = split_mode(&m.setup.mode).unwrap_or_default();
        let current = m.resolutions.iter().find(|r| (r.width, r.height) == (width, height));
        let hz = |rate: &str| rate.parse::<f64>().unwrap_or(0.0);
        // A new resolution keeps the refresh rate when it has it, or takes
        // its highest.
        let resolution_items: Vec<(&str, bool, Option<Msg>)> = m
            .resolutions
            .iter()
            .map(|r| {
                let keep = r.rates.iter().find(|(v, _)| (hz(v) - hz(rate)).abs() < 0.5);
                let pick = keep.or(r.rates.first()).map_or("60", |(v, _)| v.as_str());
                let mode = format!("{}x{}@{pick}", r.width, r.height);
                (
                    r.label.as_str(),
                    (r.width, r.height) == (width, height),
                    idle.then(|| with(&|s: &mut MonitorSetup| s.mode = mode.clone())),
                )
            })
            .collect();
        let scaled = current.is_some_and(|r| r.label != m.native);
        let resolution_detail = if scaled {
            format!("Scaled up to fill {}", m.native)
        } else {
            String::new()
        };
        let rates: &[(String, String)] = current.map_or(&[], |r| r.rates.as_slice());
        // One refresh rate is a fact, not a choice.
        let rate_control: Element<'a, Msg> = match rates {
            [(_, label)] => text(label.as_str()).size(14).color(style::FG_MUTED).into(),
            _ => {
                let items = rates
                    .iter()
                    .map(|(v, label)| {
                        let mode = format!("{width}x{height}@{v}");
                        (
                            label.as_str(),
                            (hz(v) - hz(rate)).abs() < 0.01,
                            idle.then(|| with(&|s: &mut MonitorSetup| s.mode = mode.clone())),
                        )
                    })
                    .collect();
                ui::select(items, Length::Fixed(240.0))
            }
        };
        let scale_items: Vec<(&'static str, bool, Option<Msg>)> = SCALES
            .iter()
            .zip(["100%", "125%", "150%", "175%", "200%"])
            .map(|(sc, label)| {
                (
                    label,
                    (m.setup.scale - sc).abs() < 0.01,
                    idle.then(|| with(&|s: &mut MonitorSetup| s.scale = *sc)),
                )
            })
            .collect();
        let rotation_items: Vec<(&'static str, bool, Option<Msg>)> = ROTATIONS
            .iter()
            .map(|(t, label)| {
                (
                    *label,
                    m.setup.transform == *t,
                    idle.then(|| with(&|s: &mut MonitorSetup| s.transform = *t)),
                )
            })
            .collect();
        let mut rows = Vec::new();
        if let Some(mirror) = self.mirror_row(m, list) {
            rows.push(mirror);
        }
        rows.extend([
            ui::item(
                ico::SCAN,
                "Resolution".into(),
                resolution_detail,
                vec![ui::select(resolution_items, Length::Fixed(240.0))],
            ),
            ui::item(ico::ACTIVITY, "Refresh rate".into(), String::new(), vec![rate_control]),
        ]);
        // A mirror shows the other monitor's picture, placed and turned as that one is.
        if !m.setup.mirror.is_empty() {
            return rows;
        }
        rows.extend([
            ui::item(
                ico::ZOOM_IN,
                "Scale".into(),
                String::new(),
                vec![ui::select(scale_items, Length::Fixed(240.0))],
            ),
            ui::item(
                ico::ROTATE_CW,
                "Rotation".into(),
                String::new(),
                vec![ui::select(rotation_items, Length::Fixed(240.0))],
            ),
        ]);
        if several {
            let shown = match &self.position_draft {
                Some((o, t)) if *o == m.name => t.clone(),
                _ => m.setup.position.replace('x', " "),
            };
            let name = m.name.clone();
            let position = text_input("0 0", &shown)
                .on_input(move |t| Msg::PositionText(name.clone(), t))
                .on_submit(Msg::SavePosition(m.name.clone()))
                .padding([6, 10])
                .width(Length::Fixed(140.0))
                .style(style::field);
            rows.push(ui::item(
                ico::MOVE,
                "Position".into(),
                "In pixels; Enter to apply".into(),
                vec![position.into()],
            ));
        }
        rows
    }

    /// With several monitors: whose picture this one shows. None for a
    /// monitor others mirror, or with nothing to mirror.
    fn mirror_row<'a>(&'a self, m: &'a Monitor, list: &'a [Monitor]) -> Option<Element<'a, Msg>> {
        if list.iter().any(|o| o.setup.mirror == m.name) {
            return None;
        }
        let sources: Vec<&Monitor> = list.iter().filter(|o| o.name != m.name && o.in_layout()).collect();
        if sources.is_empty() {
            return None;
        }
        let idle = self.idle();
        let mut items = vec![(
            "Off",
            m.setup.mirror.is_empty(),
            idle.then(|| Msg::Mirror(m.name.clone(), String::new())),
        )];
        items.extend(sources.into_iter().map(|o| {
            (
                o.title.as_str(),
                m.setup.mirror == o.name,
                idle.then(|| Msg::Mirror(m.name.clone(), o.name.clone())),
            )
        }));
        Some(ui::item(
            ico::COPY,
            "Mirror".into(),
            String::new(),
            vec![ui::select(items, Length::Fixed(240.0))],
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::monitors::tests::{monitor, parse_test};

    /// A laptop panel in use and a switched off monitor.
    fn two() -> Vec<Monitor> {
        parse_test(&[
            monitor("eDP-1", "0x1612", (2560, 1440), (0, 0), false),
            monitor("DP-1", "Model 25", (0, 0), (0, 0), true),
        ])
    }

    #[test]
    fn the_last_display_in_use_stays_on() {
        let mut state = State::default();
        let _ = state.update(Msg::Loaded(Ok(two())));
        assert_eq!(state.selected.as_deref(), Some("eDP-1"));
        let _ = state.update(Msg::Use("eDP-1".into(), false));
        assert_eq!(state.error.as_deref(), Some("The last display in use stays on"));
        assert!(state.pending.is_none());
    }

    #[test]
    fn a_display_switched_on_goes_right_of_the_others() {
        let mut state = State::default();
        let _ = state.update(Msg::Loaded(Ok(two())));
        let _ = state.update(Msg::Use("DP-1".into(), true));
        let p = state.pending.as_ref().unwrap();
        assert!(!p.new.disabled && p.previous.disabled);
        assert_eq!(p.new.position, "2560x0");
    }
}
