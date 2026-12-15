//! Keyboard › Keyboard map: the laptop keyboard drawn from keymap.rs, each key labelled with what the chosen layout
//! types (xkb.rs) and marked when something is bound to it. Clicking a key lists its binds; a bare key's action can be
//! changed here (kept in settings.lua, hypr.rs `keys`), binds with modifiers open in the key binds editor. Keys
//! pressed while the page is open light up, except those Hyprland takes for its own binds.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use iced::widget::{Column, Row, Space, button, column, container, row, text};
use iced::{Alignment, Element, Length, Task};

use dots_icons::bytes as ico;

use crate::hypr::{self, KeyAction, Settings};
use crate::keymap::{self, Cap, Mod, ROWS, binds_on};
use crate::shortcuts::{self, Bind};
use crate::style;
use crate::system;
use crate::ui;
use crate::xkb::{self, Labels};

/// Pixels between keys, around the deck, and the largest key unit.
const GAP: f32 = 4.0;
const DECK_PADDING: f32 = 10.0;
const MAX_UNIT: f32 = 46.0;
/// Small enough for a narrow tiled window; the corner labels go below CORNERS_FROM.
const MIN_UNIT: f32 = 14.0;
const CORNERS_FROM: f32 = 32.0;
/// The function row is this much lower than the others.
const F_ROW_SHARE: f32 = 0.7;

/// The key unit that fits the keyboard into `width` pixels.
fn unit_for(width: f32) -> f32 {
    ((width - 2.0 * DECK_PADDING) / keymap::ROW_UNITS).clamp(MIN_UNIT, MAX_UNIT)
}

/// What a load brings.
#[derive(Debug, Clone)]
pub struct Loaded {
    binds: Vec<Bind>,
    keys: BTreeMap<String, Option<KeyAction>>,
    layouts: Vec<(String, String)>,
    active: usize,
}

#[derive(Default)]
pub struct State {
    binds: Vec<Bind>,
    /// What a bare key can be given (keymap::actions of the binds).
    actions: Vec<(String, KeyAction)>,
    keys: BTreeMap<String, Option<KeyAction>>,
    layouts: Vec<(String, String)>,
    layout: usize,
    labels: HashMap<u32, Labels>,
    selected: Option<u32>,
    /// The Fn layer shown: the F-row's media keys instead of F1 to F12 (Fn itself never reaches the computer).
    fn_layer: bool,
    /// Keys held down as Fn combinations (by the key on the drawing): the Fn layer shows while any is.
    fn_held: HashSet<u32>,
    /// Modifiers clicked on the drawing; held ones count too.
    sticky: BTreeSet<Mod>,
    pressed: HashSet<u32>,
    /// The tester: on, and the keys pressed since it was switched on or reset.
    testing: bool,
    tested: HashSet<u32>,
    loaded: bool,
    busy: bool,
    error: Option<String>,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Load,
    Loaded(Result<Loaded, String>),
    Layout(usize),
    Select(u32),
    /// Show or hide the Fn layer (clicking Fn).
    ToggleFn,
    /// A physical key went down (true) or up, by Linux input code.
    Physical(u32, bool),
    /// The tester on or off.
    Test(bool),
    /// Forget which keys were tested.
    ResetTest,
    /// Give the selected bare key an action from `keymap::actions` (by index), or nothing (None).
    SetAction(String, Option<usize>),
    /// Back to the key's default from keys.lua.
    Reset(String),
    Saved(Result<(), String>),
    /// Open a bind with modifiers in the key binds editor (app.rs handles it).
    EditBind(String),
    /// Nothing to do (picking what is already picked).
    Keep,
}

/// The layout index the keyboard uses now (hyprctl devices), else the first.
fn active_layout() -> usize {
    let Ok(out) = system::run_blocking("hyprctl", &["devices".into(), "-j".into()], None) else {
        return 0;
    };
    let json: serde_json::Value = serde_json::from_str(&out).unwrap_or_default();
    let keyboards = json["keyboards"].as_array().cloned().unwrap_or_default();
    let keyboard = keyboards
        .iter()
        .find(|k| k["name"].as_str().is_some_and(|n| n.contains("translated")))
        .or_else(|| keyboards.iter().find(|k| k["main"].as_bool() == Some(true)));
    keyboard
        .and_then(|k| k["active_layout_index"].as_u64())
        .map_or(0, |i| i as usize)
}

fn load() -> Result<Loaded, String> {
    let (binds, _) = shortcuts::load()?;
    let settings = Settings::load();
    Ok(Loaded {
        binds,
        keys: settings.keys,
        layouts: settings.keyboard.layouts,
        active: active_layout(),
    })
}

/// The combo of a bare key: its keysym name as Hyprland binds it ("F8", "S").
fn bare_combo(labels: &Labels) -> String {
    let name = &labels.name;
    if name.chars().count() == 1 {
        name.to_uppercase()
    } else {
        name.clone()
    }
}

/// A line of a key: something at its left and right edges, `height` tall.
fn corner_line<'a>(left: Option<Element<'a, Msg>>, right: Option<Element<'a, Msg>>, height: f32) -> Element<'a, Msg> {
    row![
        left.unwrap_or_else(|| Space::new().into()),
        Space::new().width(Length::Fill),
        right.unwrap_or_else(|| Space::new().into())
    ]
    .align_y(Alignment::Center)
    .height(height)
    .into()
}

/// "SUPER + SHIFT + K" as people write it: "Super + Shift + K".
fn pretty(combo: &str) -> String {
    combo
        .split(" + ")
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) if part.len() > 1 => first.to_string() + &chars.as_str().to_lowercase(),
                _ => part.to_owned(),
            }
        })
        .collect::<Vec<_>>()
        .join(" + ")
}

/// An icon for what a bind does, for keys that show their action instead of a letter.
fn action_icon(bind: &Bind) -> ui::Icon {
    let action = &bind.action;
    if action.contains("play-pause") {
        ico::PLAY
    } else if action.contains("media next") {
        ico::SKIP_FORWARD
    } else if action.contains("media previous") {
        ico::SKIP_BACK
    } else if action.contains("night") {
        ico::MOON
    } else {
        shortcuts::CATEGORIES
            .iter()
            .find(|(name, ..)| *name == bind.category)
            .map_or(ico::KEYBOARD, |(_, _, icon)| *icon)
    }
}

impl State {
    fn refresh_labels(&mut self) {
        let (layout, variant) = self
            .layouts
            .get(self.layout)
            .cloned()
            .unwrap_or_else(|| ("us".into(), String::new()));
        match xkb::labels(&layout, &variant, &keymap::codes()) {
            Some(labels) => self.labels = labels,
            None => {
                self.labels.clear();
                self.error = Some(format!(
                    "Could not read the {layout} layout (is libxkbcommon installed?)"
                ));
            }
        }
    }

    fn labels_of(&self, code: u32) -> Labels {
        self.labels.get(&code).cloned().unwrap_or_default()
    }

    /// The binds on a key.
    fn binds_of(&self, code: u32) -> Vec<&Bind> {
        binds_on(&self.binds, &self.name_of(code), code)
    }

    /// The key's media function while the Fn layer is shown.
    fn fn_key(&self, code: u32) -> Option<keymap::FnKey> {
        (self.fn_layer || !self.fn_held.is_empty())
            .then(|| keymap::fn_layer(code))
            .flatten()
    }

    /// What binds on a key are written with: its keysym, or its Fn layer's.
    fn name_of(&self, code: u32) -> String {
        self.fn_key(code)
            .map_or_else(|| self.labels_of(code).name, |f| f.keysym.to_owned())
    }

    /// The modifiers down: clicked or held.
    fn mods(&self) -> BTreeSet<Mod> {
        let held = self.pressed.iter().filter_map(|&code| keymap::mod_of(code));
        self.sticky.iter().copied().chain(held).collect()
    }

    /// Keyboard binds that land on no key of this layout (Hyprland binds by the symbol a key types).
    fn unreachable(&self) -> Vec<&Bind> {
        let codes = keymap::codes();
        self.binds
            .iter()
            .filter(|b| b.editable && !keymap::key_of(&b.combo).starts_with("XF86"))
            .filter(|b| !codes.iter().any(|&c| keymap::on_key(b, &self.labels_of(c).name, c)))
            .collect()
    }

    fn save(&mut self, change: impl FnOnce(&mut Settings) + Send + 'static) -> Task<Msg> {
        self.busy = true;
        Task::perform(
            async move {
                hypr::update(change).await?;
                // A key's own bind comes back only from keys.lua on a reload.
                system::run("hyprctl", vec!["reload".into()], None).await.map(drop)
            },
            Msg::Saved,
        )
    }

    pub fn update(&mut self, msg: Msg) -> Task<Msg> {
        match msg {
            Msg::Load => {
                return Task::perform(system::spawn(load), |r| {
                    Msg::Loaded(r.unwrap_or_else(|| Err("loading stopped".into())))
                });
            }
            Msg::Loaded(Ok(loaded)) => {
                self.actions = keymap::actions(&loaded.binds);
                self.binds = loaded.binds;
                self.keys = loaded.keys;
                self.layouts = loaded.layouts;
                if !self.loaded {
                    self.layout = loaded.active.min(self.layouts.len().saturating_sub(1));
                }
                self.loaded = true;
                self.busy = false;
                self.refresh_labels();
            }
            Msg::Loaded(Err(error)) => self.error = Some(error),
            Msg::Layout(index) => {
                self.layout = index;
                self.refresh_labels();
            }
            // A modifier stays down until clicked again; any other key is selected.
            // On the Fn layer, Ctrl is the Menu key: selected, not held.
            Msg::Select(code) if self.fn_key(code).is_some() => {
                self.selected = (self.selected != Some(code)).then_some(code)
            }
            Msg::Select(code) => match keymap::mod_of(code) {
                Some(m) if !self.sticky.remove(&m) => {
                    self.sticky.insert(m);
                }
                Some(_) => {}
                None => self.selected = (self.selected != Some(code)).then_some(code),
            },
            Msg::ToggleFn => self.fn_layer = !self.fn_layer,
            // An Fn combination arrives as the code it sends (Fn+F5 as play/pause): light the key under it and show
            // the Fn layer while it is held.
            Msg::Physical(sent, down)
                if !keymap::codes().contains(&sent)
                    && let Some(code) = keymap::fn_origin(sent) =>
            {
                if down {
                    self.fn_held.insert(code);
                    self.pressed.insert(code);
                    if self.testing {
                        self.tested.insert(code);
                    }
                } else {
                    self.fn_held.remove(&code);
                    self.pressed.remove(&code);
                }
            }
            Msg::Physical(code, down) => {
                if down {
                    self.pressed.insert(code);
                    if self.testing {
                        self.tested.insert(code);
                    }
                } else {
                    self.pressed.remove(&code);
                }
            }
            Msg::Test(on) => {
                self.testing = on;
                self.tested.clear();
            }
            Msg::ResetTest => self.tested.clear(),
            Msg::SetAction(combo, index) => {
                let action = index.and_then(|i| self.actions.get(i).map(|(_, a)| a.clone()));
                return self.save(move |s| {
                    s.keys.insert(combo, action);
                });
            }
            Msg::Reset(combo) => {
                return self.save(move |s| {
                    s.keys.remove(&combo);
                });
            }
            Msg::Saved(result) => {
                self.error = result.err();
                return self.update(Msg::Load);
            }
            Msg::EditBind(_) | Msg::Keep => {}
        }
        Task::none()
    }

    /// One key on the drawing, laid out in fixed places so nothing sits on top of anything else: the main label in
    /// the middle, the Shift character top left, the AltGr character bottom right, and bottom left the icon of what
    /// the key does on its own (a dot when it only has binds with modifiers). The Fn layer and the modifiers down
    /// change the middle: the media function, the character typed with Shift or AltGr, or the icon of the bind with
    /// Super, Ctrl or Alt (the key dimmed when there is none). Keys too low for three lines show the icon beside the
    /// label.
    fn cap(&self, code: u32, width: f32, height: f32, unit: f32) -> Element<'_, Msg> {
        let labels = self.labels_of(code);
        let binds = self.binds_of(code);
        let bare = binds.iter().find(|b| !keymap::has_mods(&b.combo));
        let mods = self.mods();
        let is_mod = keymap::mod_of(code);
        let fn_key = self.fn_key(code);
        let size = if height < unit {
            (unit * 0.24).max(7.0)
        } else {
            (unit * 0.3).max(7.0)
        };
        let small = (unit * 0.2).clamp(7.0, 10.0);
        let glyph = (unit * 0.3).clamp(8.0, 15.0);
        // The middle, and whether the key is dimmed.
        enum Middle {
            Word(String),
            Icon(ui::Icon),
        }
        let (middle, dim) = if let Some(f) = fn_key {
            (Middle::Icon(f.icon), binds.is_empty())
        } else if is_mod.is_some() || mods.is_empty() {
            (Middle::Word(labels.base.clone()), false)
        } else if mods.contains(&Mod::AltGr) {
            (Middle::Word(labels.altgr.clone()), labels.altgr.is_empty())
        } else if mods == BTreeSet::from([Mod::Shift]) {
            let shown = if labels.shift.is_empty() {
                labels.base.to_uppercase()
            } else {
                labels.shift.clone()
            };
            (Middle::Word(shown), false)
        } else {
            match keymap::binds_with(&self.binds, &labels.name, code, &mods).first() {
                Some(bind) => (Middle::Icon(action_icon(bind)), false),
                None => (Middle::Word(labels.base.clone()), true),
            }
        };
        let plain = mods.is_empty() && fn_key.is_none();
        // What the key does on its own, shown beside or under the main label.
        let own: Option<Element<'_, Msg>> = if !plain || is_mod.is_some() {
            None
        } else if let Some(bind) = bare {
            Some(ui::icon(action_icon(bind), small + 1.0))
        } else if !binds.is_empty() {
            Some(container(Space::new().width(4).height(4)).style(style::key_mark).into())
        } else {
            None
        };
        // An icon in the middle hides the key's own label: it goes top left instead.
        let tag = matches!(middle, Middle::Icon(_)).then(|| labels.base.clone());
        let center: Element<'_, Msg> = match middle {
            Middle::Word(word) => text(word).size(size).into(),
            Middle::Icon(icon) => ui::icon(icon, glyph),
        };
        let content: Element<'_, Msg> = if unit < CORNERS_FROM {
            container(center).center(Length::Fill).into()
        } else if height < unit * 0.85 {
            // The function row: one line, the icon before the label.
            let line = match own {
                Some(icon) => row![icon, center].spacing(3).align_y(Alignment::Center).into(),
                None => center,
            };
            container(line).center(Length::Fill).into()
        } else {
            let corner = |label: String| text(label).size(small).color(style::FG_MUTED);
            let top_left = match tag {
                Some(tag) => Some(text(tag).size(small).color(style::MUTED_DEEP).into()),
                None if plain
                    && !labels.shift.is_empty()
                    && labels.shift.to_lowercase() != labels.base.to_lowercase() =>
                {
                    Some(corner(labels.shift.clone()).into())
                }
                None => None,
            };
            let bottom_right: Option<Element<'_, Msg>> = (plain && !labels.altgr.is_empty())
                .then(|| text(labels.altgr.clone()).size(small).style(style::accent_text).into());
            column![
                corner_line(top_left, None, small + 2.0),
                container(center).center(Length::Fill),
                corner_line(own, bottom_right, small + 2.0)
            ]
            .padding([2, 4])
            .into()
        };
        let selected = self.selected == Some(code);
        let down = self.pressed.contains(&code) || is_mod.is_some_and(|m| self.sticky.contains(&m));
        button(content)
            .on_press(Msg::Select(code))
            .padding(0)
            .width(width)
            .height(height)
            .style(style::map_key(selected, down, self.tested.contains(&code), dim))
            .into()
    }

    fn place(&self, place: &keymap::Place, height: f32, unit: f32) -> Element<'_, Msg> {
        let width = place.width * unit - GAP;
        match place.cap {
            Cap::Key(code) => self.cap(code, width, height, unit),
            Cap::UpDown(up, down) => {
                let half = (height - GAP) / 2.0;
                column![self.cap(up, width, half, unit), self.cap(down, width, half, unit)]
                    .spacing(GAP)
                    .into()
            }
            // Fn never reaches the computer: clicking it shows the media layer instead.
            Cap::Fn => button(container(text("Fn").size(13)).center(Length::Fill))
                .on_press(Msg::ToggleFn)
                .padding(0)
                .width(width)
                .height(height)
                .style(style::map_key(false, self.fn_layer, false, false))
                .into(),
            // The tall Enter's lower half: drawn as part of Enter above it.
            Cap::EnterTail => {
                let selected = self.selected == Some(28);
                let pressed = self.pressed.contains(&28);
                let code = 28;
                button(Space::new())
                    .on_press(Msg::Select(28))
                    .width(width)
                    .height(height)
                    .style(style::map_key(selected, pressed, self.tested.contains(&code), false))
                    .into()
            }
        }
    }

    fn keyboard(&self, width: f32) -> Element<'_, Msg> {
        let unit = unit_for(width);
        let rows = ROWS.iter().enumerate().map(|(i, places)| {
            let height = if i == 0 { unit * F_ROW_SHARE } else { unit } - GAP;
            Row::with_children(places.iter().map(|p| self.place(p, height, unit)))
                .spacing(GAP)
                .into()
        });
        let board = Column::with_children(rows).spacing(GAP);
        let deck = container(board).padding(DECK_PADDING).style(style::key_board);
        container(deck).center_x(Length::Fill).into()
    }

    /// The tester's switch, its count of working keys and Reset.
    fn tester(&self) -> Element<'_, Msg> {
        let all = keymap::codes();
        let working = all.iter().filter(|c| self.tested.contains(c)).count();
        let detail = if self.testing {
            format!(
                "{working} of {} keys work · press every key; each turns green",
                all.len()
            )
        } else {
            "Press every key and see which ones work".to_owned()
        };
        let mut controls = vec![ui::switch(self.testing, Some(Msg::Test))];
        if self.testing {
            controls.insert(0, ui::action("Reset", Some(Msg::ResetTest), style::Action::Normal));
        }
        ui::item(ico::KEYBOARD, "Test the keyboard".into(), detail, controls)
    }

    /// What the selected key types and what is bound to it.
    fn details(&self, code: u32) -> Vec<Element<'_, Msg>> {
        let labels = self.labels_of(code);
        let mut typed = vec![format!(
            "types {}",
            if labels.base.is_empty() {
                "a space".into()
            } else {
                labels.base.clone()
            }
        )];
        if !labels.shift.is_empty() {
            typed.push(format!("{} with Shift", labels.shift));
        }
        if !labels.altgr.is_empty() {
            typed.push(format!("{} with AltGr", labels.altgr));
        }
        if let Some(f) = self.fn_key(code) {
            typed = vec![if f.keysym.is_empty() {
                format!(
                    "Fn + {}: {}, switched inside the laptop; nothing reaches the computer to bind",
                    labels.base, f.label
                )
            } else {
                format!("Fn + {}: {} (sends {})", labels.base, f.label, f.keysym)
            }];
        }
        let mut rows = vec![ui::note(typed.join(" · "))];
        // The layer shown decides what is bound: the Fn layer's key, the key with the modifiers down (not counting
        // the key itself), or the bare key.
        let fn_key = self.fn_key(code);
        let mods: BTreeSet<Mod> = self
            .mods()
            .into_iter()
            .filter(|m| keymap::mod_of(code) != Some(*m))
            .collect();
        let combo = match fn_key {
            Some(f) => f.keysym.to_owned(),
            None if keymap::bindable_with(&mods) => keymap::combo_with(&mods, &bare_combo(&labels)),
            None => String::new(),
        };
        if fn_key.is_none() && !keymap::bindable_with(&mods) {
            rows.push(ui::note(
                "Shift alone and AltGr only change what keys type, so they are not bound here.",
            ));
        }
        let saved = self.keys.get(&combo);
        let actions = &self.actions;
        let binds = self.binds_of(code);
        let layer_bind = if fn_key.is_some() || mods.is_empty() {
            binds.iter().find(|b| !keymap::has_mods(&b.combo)).copied()
        } else {
            keymap::binds_with(&self.binds, &labels.name, code, &mods)
                .first()
                .copied()
        };
        let bare = layer_bind.as_ref();
        // The key on the layer shown: its action can be changed here.
        if !combo.is_empty() {
            let current = match saved {
                Some(None) => Some(usize::MAX),
                Some(Some(a)) => actions.iter().position(|(_, x)| x.action == a.action),
                None => bare.and_then(|b| actions.iter().position(|(_, x)| x.action == b.action)),
            };
            let mut items: Vec<(&str, bool, Option<Msg>)> = vec![(
                "Nothing",
                current == Some(usize::MAX) || (saved.is_none() && bare.is_none()),
                (!self.busy).then(|| Msg::SetAction(combo.clone(), None)),
            )];
            for (i, (label, _)) in actions.iter().enumerate() {
                items.push((
                    label.as_str(),
                    current == Some(i),
                    (!self.busy).then(|| Msg::SetAction(combo.clone(), Some(i))),
                ));
            }
            // Its own bind, when that is not one of the actions listed: shown as picked, picking it changes nothing.
            if bare.is_some() && current.is_none() && saved.is_none() {
                items.insert(0, (bare.map_or("", |b| b.description.as_str()), true, Some(Msg::Keep)));
            }
            let mut controls = vec![ui::select(items, Length::Fixed(280.0))];
            if saved.is_some() {
                controls.push(ui::action(
                    "Reset",
                    (!self.busy).then(|| Msg::Reset(combo.clone())),
                    style::Action::Normal,
                ));
            }
            rows.push(ui::item(
                ico::KEYBOARD,
                match fn_key {
                    Some(f) => format!("Fn + {} ({})", labels.base, f.label),
                    None if mods.is_empty() => format!("{combo} alone"),
                    None => pretty(&combo),
                },
                if mods.is_empty() || fn_key.is_some() {
                    "What the key does on its own".into()
                } else {
                    "What this combination does".into()
                },
                controls,
            ));
        }
        for bind in binds.iter().filter(|b| keymap::has_mods(&b.combo)) {
            let edit = ui::icon_action(
                ico::PENCIL,
                "Change keys",
                Some(Msg::EditBind(bind.combo.clone())),
                style::Action::Normal,
            );
            rows.push(
                row![
                    shortcuts::keycaps(&bind.combo),
                    text(bind.description.clone()).size(13).width(Length::Fill),
                    edit
                ]
                .spacing(12)
                .align_y(Alignment::Center)
                .into(),
            );
        }
        rows
    }

    /// The page, for `width` pixels of page.
    pub fn view<'a>(&'a self, mut body: Column<'a, Msg>, width: f32) -> Column<'a, Msg> {
        if !self.loaded {
            return body.push(ui::note(self.error.clone().unwrap_or_else(|| "Loading…".into())));
        }
        if self.layouts.len() > 1 {
            let tabs = self
                .layouts
                .iter()
                .enumerate()
                .map(|(i, (layout, _))| (layout.as_str(), i == self.layout, Msg::Layout(i)))
                .collect();
            body = body.push(ui::tabs(tabs));
        }
        if let Some(error) = &self.error {
            body = body.push(ui::error(error));
        }
        body = body.push(self.tester());
        body = body.push(self.keyboard(width));
        body = body.push(ui::note(
            "Click a key to see what it does. Bottom left on a key: the icon of what it does on its own, or a dot when \
             it only has binds with modifiers. Click Fn for the \
             media keys printed on the F-row (the laptop keeps Fn itself, so the layer shows while you press an Fn \
             combination). Hold or click Shift, AltGr, Super, Ctrl or Alt to see what every key types or does with \
             it. Keys light up as you press them: while this page is open it reads the keyboard, nothing is kept.",
        ));
        if let Some(code) = self.selected {
            let title = {
                let labels = self.labels_of(code);
                let base = if labels.base.is_empty() {
                    "Space".to_owned()
                } else {
                    labels.base
                };
                format!("Key {base}")
            };
            body = ui::section(body, &title, self.details(code));
        }
        let unreachable = self.unreachable();
        if !unreachable.is_empty() {
            let rows = unreachable
                .into_iter()
                .map(|b| {
                    row![shortcuts::keycaps(&b.combo), text(b.description.clone()).size(13)]
                        .spacing(12)
                        .align_y(Alignment::Center)
                        .into()
                })
                .collect();
            body = ui::section(body, "Not on this layout", rows);
        }
        body
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clicking_fn_shows_the_media_layer() {
        let mut state = State::default();
        assert!(state.fn_key(63).is_none());
        let _ = state.update(Msg::ToggleFn);
        assert_eq!(state.fn_key(63).map(|f| f.keysym), Some("XF86AudioPlay"));
        let _ = state.update(Msg::ToggleFn);
        assert!(state.fn_key(63).is_none());
    }
}
