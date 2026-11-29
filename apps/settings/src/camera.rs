//! Camera panel: the cameras PipeWire offers (`pw-dump`), the one apps get
//! by default (`wpctl set-default`), which apps use each one now, and a
//! tester: Test shows a camera's picture live under its row (camfeed.rs) at
//! the picture size picked from the ones the camera offers, turned like a
//! mirror when Mirror is on (by default for a camera that faces you). Each
//! picture is allocated before it is shown, so the preview never blinks.

use iced::widget::{column, container, image, text};
use iced::{Background, Border, ContentFit, Element, Length, Task, Theme, border};
use lucide_iced::bytes as ico;

use crate::camfeed::{self, Feed, Request};
use crate::store::{Kind, Store, Value};
use crate::style::{self, Action};
use crate::system::{self, args};
use crate::ui;

/// Store files: the tester's mirror and picture size ("1280x720").
const MIRROR_FILE: &str = "camera-mirror";
const SIZE_FILE: &str = "camera-size";
/// Picture sizes narrower than this are left out of the choice.
const MIN_WIDTH: u32 = 640;
/// The preview's shape for a camera that lists no sizes.
const FALLBACK_SHAPE: (u32, u32) = (640, 480);

/// Widest the preview gets.
const PREVIEW_WIDTH: f32 = 560.0;
/// Height of the preview's place before the first picture.
const WAITING_HEIGHT: f32 = 240.0;

#[derive(Debug, Clone, PartialEq)]
pub struct Camera {
    /// PipeWire object id, for wpctl.
    pub id: u64,
    /// PipeWire node name, for GStreamer.
    pub node: String,
    pub name: String,
    /// Where it faces: "front", "back", "external" or "".
    pub location: String,
    /// The apps using it now.
    pub users: Vec<String>,
    /// The camera apps get when they do not pick one.
    pub default: bool,
    /// The picture sizes it offers, largest first, with their labels
    /// ("1280 × 720").
    pub sizes: Vec<((u32, u32), String)>,
}

impl Camera {
    /// A camera that faces you shows as in a mirror.
    fn faces_you(&self) -> bool {
        self.location == "front"
    }

    fn detail(&self) -> String {
        let place = match self.location.as_str() {
            "front" => "Faces you",
            "back" => "Faces away",
            "external" => "Plugged in",
            _ => "",
        };
        let using = if self.users.is_empty() {
            String::new()
        } else {
            format!("In use by {}", self.users.join(", "))
        };
        let largest = self
            .sizes
            .first()
            .map(|(_, label)| format!("Up to {label}"))
            .unwrap_or_default();
        [place, largest.as_str(), using.as_str()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ")
    }
}

/// The picture sizes in a node's EnumFormat params, largest first, once
/// each, with their labels.
fn sizes(params: &serde_json::Value) -> Vec<((u32, u32), String)> {
    let mut sizes: Vec<(u32, u32)> = params["EnumFormat"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|f| {
            Some((
                f["size"]["width"].as_u64()? as u32,
                f["size"]["height"].as_u64()? as u32,
            ))
        })
        .collect();
    sizes.sort_by_key(|(w, h)| std::cmp::Reverse((w * h, *w)));
    sizes.dedup();
    sizes.into_iter().map(|(w, h)| ((w, h), format!("{w} × {h}"))).collect()
}

/// What PipeWire calls a node for people.
fn node_label(props: &serde_json::Value) -> Option<String> {
    ["application.name", "node.description", "node.nick", "node.name"]
        .iter()
        .find_map(|k| props[*k].as_str().filter(|s| !s.is_empty()))
        .map(str::to_string)
}

/// `pw-dump`: the Video/Source nodes, with the apps linked to each and the
/// default from the "default" metadata.
pub fn parse(json: &str) -> Result<Vec<Camera>, String> {
    let objects: serde_json::Value =
        serde_json::from_str(json).map_err(|e| format!("unexpected pw-dump output: {e}"))?;
    let objects = objects.as_array().map(Vec::as_slice).unwrap_or_default();
    let props = |o: &serde_json::Value| o["info"]["props"].clone();
    let default = objects
        .iter()
        .filter(|o| o["type"] == "PipeWire:Interface:Metadata" && o["props"]["metadata.name"] == "default")
        .flat_map(|o| o["metadata"].as_array().cloned().unwrap_or_default())
        .find(|e| e["key"] == "default.video.source")
        .and_then(|e| e["value"]["name"].as_str().map(str::to_string));
    let users_of = |id: u64| -> Vec<String> {
        let mut names: Vec<String> = objects
            .iter()
            .filter(|o| o["type"] == "PipeWire:Interface:Link" && o["info"]["output-node-id"].as_u64() == Some(id))
            .filter_map(|link| {
                let input = link["info"]["input-node-id"].as_u64()?;
                let node = objects.iter().find(|o| o["id"].as_u64() == Some(input))?;
                node_label(&props(node))
            })
            .collect();
        names.sort();
        names.dedup();
        names
    };
    Ok(objects
        .iter()
        .filter(|o| props(o)["media.class"] == "Video/Source")
        .filter_map(|o| {
            let p = props(o);
            let id = o["id"].as_u64()?;
            let node = p["node.name"].as_str()?.to_string();
            Some(Camera {
                id,
                name: node_label(&serde_json::json!({
                    "node.description": p["node.description"],
                    "node.nick": p["node.nick"],
                    "node.name": p["node.name"],
                }))
                .unwrap_or_else(|| node.clone()),
                location: p["api.libcamera.location"].as_str().unwrap_or_default().to_string(),
                users: users_of(id),
                default: default.as_deref() == Some(node.as_str()),
                sizes: sizes(&o["info"]["params"]),
                node,
            })
        })
        .collect())
}

fn read() -> Result<Vec<Camera>, String> {
    parse(&system::run_blocking("pw-dump", &args(&[]), None)?)
}

/// A camera being tested.
#[derive(Debug, Clone)]
struct Testing {
    /// Which test this is: messages from an earlier one are stale.
    id: u64,
    node: String,
    pid: Option<u32>,
    /// The picture on screen, allocated so it draws at once.
    shown: Option<image::Allocation>,
    /// A picture is being allocated; the newest one that came meanwhile.
    allocating: bool,
    next: Option<image::Handle>,
}

fn store() -> Store {
    Store::new(Store::default_dir())
}

/// "1280x720" as (1280, 720).
fn parse_size(text: &str) -> Option<(u32, u32)> {
    let (w, h) = text.trim().split_once('x')?;
    Some((w.parse().ok()?, h.parse().ok()?))
}

#[derive(Default)]
pub struct State {
    cameras: Option<Result<Vec<Camera>, String>>,
    testing: Option<Testing>,
    /// The id of the last test started.
    tests: u64,
    /// Mirror on or off as set; None follows where the camera faces.
    mirror: Option<bool>,
    /// The picture size picked; None lets the camera choose.
    size: Option<(u32, u32)>,
    error: Option<String>,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Load,
    Loaded(Result<Vec<Camera>, String>),
    SetDefault(u64),
    DefaultSet(Result<(), String>),
    Test(String),
    Stop,
    /// A message from test `id`'s camera.
    Feed(u64, Feed),
    Allocated(u64, Result<image::Allocation, image::Error>),
    Mirror(bool),
    Size(Option<(u32, u32)>),
}

impl State {
    pub fn update(&mut self, msg: Msg) -> Task<Msg> {
        match msg {
            Msg::Load => {
                self.mirror = match store().read(MIRROR_FILE, Kind::Bool) {
                    Some(Value::Bool(on)) => Some(on),
                    _ => None,
                };
                self.size = match store().read(SIZE_FILE, Kind::Text) {
                    Some(Value::Text(t)) => parse_size(&t),
                    _ => None,
                };
                return Task::perform(system::spawn(read), |r| {
                    Msg::Loaded(r.unwrap_or_else(|| Err("stopped unexpectedly".into())))
                });
            }
            Msg::Loaded(r) => self.cameras = Some(r),
            Msg::SetDefault(id) => {
                return Task::perform(
                    system::run("wpctl", vec!["set-default".into(), id.to_string()], None),
                    |r| Msg::DefaultSet(r.map(|_| ())),
                );
            }
            Msg::DefaultSet(r) => {
                self.error = r.err().map(|e| format!("Default camera not changed: {e}"));
                return self.update(Msg::Load);
            }
            Msg::Test(node) => {
                let stop = self.leave();
                let Some(request) = self.list().iter().find(|c| c.node == node).map(|c| self.request(c)) else {
                    return stop;
                };
                self.error = None;
                self.tests += 1;
                let id = self.tests;
                self.testing = Some(Testing {
                    id,
                    node,
                    pid: None,
                    shown: None,
                    allocating: false,
                    next: None,
                });
                return Task::batch([stop, camfeed::start(request).map(move |f| Msg::Feed(id, f))]);
            }
            Msg::Mirror(on) => {
                self.mirror = Some(on);
                let _ = store().write(MIRROR_FILE, &Value::Bool(on));
                return self.restart();
            }
            Msg::Size(size) => {
                self.size = size;
                let text = size.map_or(String::new(), |(w, h)| format!("{w}x{h}"));
                let _ = store().write(SIZE_FILE, &Value::Text(text));
                return self.restart();
            }
            Msg::Stop => return self.leave(),
            Msg::Feed(id, feed) => return self.feed(id, feed),
            Msg::Allocated(id, r) => {
                if let Some(t) = self.testing.as_mut().filter(|t| t.id == id) {
                    t.allocating = false;
                    if let Ok(allocation) = r {
                        t.shown = Some(allocation);
                    }
                    if let Some(handle) = t.next.take() {
                        t.allocating = true;
                        return image::allocate(handle).map(move |r| Msg::Allocated(id, r));
                    }
                }
            }
        }
        Task::none()
    }

    /// A message from test `id`'s camera. A test stopped or replaced before
    /// its process said its id gets that process stopped now, so it does
    /// not keep the camera; its other messages are dropped.
    fn feed(&mut self, id: u64, feed: Feed) -> Task<Msg> {
        let Some(t) = self.testing.as_mut().filter(|t| t.id == id) else {
            return match feed {
                Feed::Started(pid) => Task::perform(system::run("kill", vec![pid.to_string()], None), |_| Msg::Load),
                _ => Task::none(),
            };
        };
        match feed {
            Feed::Started(pid) => t.pid = Some(pid),
            // One picture allocated at a time; the newest waits.
            Feed::Frame(handle) if t.allocating => t.next = Some(handle),
            Feed::Frame(handle) => {
                t.allocating = true;
                return image::allocate(handle).map(move |r| Msg::Allocated(id, r));
            }
            Feed::Ended(r) => {
                if let Err(e) = r {
                    self.error = Some(format!("The camera did not start: {e}"));
                }
                self.testing = None;
            }
        }
        Task::none()
    }

    /// Whether `c`'s picture is mirrored: as set, or when it faces you.
    fn mirrored(&self, c: &Camera) -> bool {
        self.mirror.unwrap_or_else(|| c.faces_you())
    }

    /// What to show for `c`: the picked size when it offers it, in its
    /// shape, or the camera's own choice in the shape of its largest size.
    fn request(&self, c: &Camera) -> Request {
        let size = self.size.filter(|s| c.sizes.iter().any(|(o, _)| o == s));
        Request {
            node: c.node.clone(),
            size,
            shape: size.or(c.sizes.first().map(|(s, _)| *s)).unwrap_or(FALLBACK_SHAPE),
            mirror: self.mirrored(c),
        }
    }

    /// Start the running test again with the current mirror and size.
    fn restart(&mut self) -> Task<Msg> {
        match self.testing.as_ref().map(|t| t.node.clone()) {
            Some(node) => self.update(Msg::Test(node)),
            None => Task::none(),
        }
    }

    /// Stop a test, as when the panel closes.
    pub fn leave(&mut self) -> Task<Msg> {
        match self.testing.take().and_then(|t| t.pid) {
            Some(pid) => Task::perform(system::run("kill", vec![pid.to_string()], None), |_| Msg::Load),
            None => Task::none(),
        }
    }

    fn list(&self) -> &[Camera] {
        match &self.cameras {
            Some(Ok(list)) => list,
            _ => &[],
        }
    }

    pub fn rows(&self) -> Vec<Element<'_, Msg>> {
        let list = match &self.cameras {
            None => return vec![ui::note("Looking…")],
            Some(Err(e)) => return vec![ui::note(format!("Could not read the cameras: {e}"))],
            Some(Ok(list)) if list.is_empty() => return vec![ui::note("No camera found")],
            Some(Ok(list)) => list,
        };
        let mut rows: Vec<Element<'_, Msg>> = Vec::new();
        if let Some(e) = &self.error {
            rows.push(ui::error(e));
        }
        // One camera is a fact, not a choice.
        if list.len() > 1 {
            let items = list
                .iter()
                .map(|c| (c.name.as_str(), c.default, Some(Msg::SetDefault(c.id))))
                .collect();
            rows.push(ui::item(
                ico::SWITCH_CAMERA,
                "Apps use".into(),
                String::new(),
                vec![ui::select(items, Length::Fixed(320.0))],
            ));
        }
        for c in list {
            let testing = self.testing.as_ref().filter(|t| t.node == c.node);
            let button = match testing {
                Some(_) => ui::action("Stop", Some(Msg::Stop), Action::Normal),
                None => ui::action("Test", Some(Msg::Test(c.node.clone())), Action::Primary),
            };
            rows.push(ui::thing(ico::WEBCAM, c.name.clone(), c.detail(), vec![button]));
            if let Some(t) = testing {
                rows.push(preview(
                    t.shown.as_ref().map(image::Allocation::handle),
                    self.mirrored(c),
                ));
            }
            let own = self.camera_rows(c);
            let last = own.len().saturating_sub(1);
            rows.extend(own.into_iter().enumerate().map(|(i, r)| ui::branch(r, i == last)));
        }
        rows
    }
}

impl State {
    /// A camera's settings for the tester: mirror and picture size.
    fn camera_rows<'a>(&'a self, c: &'a Camera) -> Vec<Element<'a, Msg>> {
        let mut rows = vec![ui::item(
            ico::ARROW_LEFT_RIGHT,
            "Mirror".into(),
            "Show the picture turned, as in a mirror".into(),
            vec![ui::switch(self.mirrored(c), Some(Msg::Mirror))],
        )];
        let offered: Vec<&((u32, u32), String)> = c.sizes.iter().filter(|((w, _), _)| *w >= MIN_WIDTH).collect();
        if !offered.is_empty() {
            let picked = self.size.filter(|s| offered.iter().any(|(o, _)| o == s));
            let mut items = vec![("Automatic", picked.is_none(), Some(Msg::Size(None)))];
            for (size, label) in offered {
                items.push((label.as_str(), picked == Some(*size), Some(Msg::Size(Some(*size)))));
            }
            rows.push(ui::item(
                ico::SCAN,
                "Picture size".into(),
                "What the test asks the camera for".into(),
                vec![ui::select(items, Length::Fixed(200.0))],
            ));
        }
        rows
    }
}

fn frame_style(_: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(style::BG_DEEP)),
        border: Border {
            color: style::BORDER_SUBTLE,
            width: 1.0,
            radius: border::radius(10.0),
        },
        ..container::Style::default()
    }
}

/// The live picture, or its place while the camera starts.
fn preview<'a>(frame: Option<&image::Handle>, mirrored: bool) -> Element<'a, Msg> {
    let picture: Element<'a, Msg> = match frame {
        Some(handle) => image(handle.clone())
            .width(Length::Fill)
            .content_fit(ContentFit::Contain)
            .border_radius(10.0)
            .into(),
        None => container(text("Starting the camera…").size(13).color(style::FG_MUTED))
            .width(Length::Fill)
            .height(Length::Fixed(WAITING_HEIGHT))
            .center_x(Length::Fill)
            .center_y(Length::Fixed(WAITING_HEIGHT))
            .into(),
    };
    let mut content = column![container(picture).max_width(PREVIEW_WIDTH).style(frame_style)]
        .spacing(6)
        .align_x(iced::Alignment::Center)
        .width(Length::Fill);
    if mirrored {
        content = content.push(text("Shown as in a mirror").size(12).color(style::MUTED_DEEP));
    }
    container(content).padding([4, 14]).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A pw-dump with `cameras` (id, node name, description, location), the
    /// default camera's node name, and links (camera id, app node id, app name).
    fn dump(cameras: &[(u64, &str, &str, &str)], default: &str, links: &[(u64, u64, &str)]) -> String {
        let mut objects: Vec<serde_json::Value> = cameras
            .iter()
            .map(|(id, node, name, location)| {
                json!({"id": id, "type": "PipeWire:Interface:Node", "info": {"props": {
                    "media.class": "Video/Source", "node.name": node, "node.description": name,
                    "api.libcamera.location": location},
                    "params": {"EnumFormat": [
                        {"size": {"width": 640, "height": 480}}, {"size": {"width": 1280, "height": 720}},
                        {"size": {"width": 640, "height": 480}}]}}})
            })
            .collect();
        objects.push(
            json!({"id": 1, "type": "PipeWire:Interface:Metadata", "props": {"metadata.name": "default"},
            "metadata": [{"key": "default.video.source", "value": {"name": default}}]}),
        );
        for (i, (camera, app, name)) in links.iter().enumerate() {
            objects.push(json!({"id": app, "type": "PipeWire:Interface:Node",
                "info": {"props": {"media.class": "Stream/Input/Video", "application.name": name}}}));
            objects.push(json!({"id": 1000 + i, "type": "PipeWire:Interface:Link",
                "info": {"output-node-id": camera, "input-node-id": app}}));
        }
        serde_json::Value::from(objects).to_string()
    }

    #[test]
    fn reads_cameras_their_users_and_the_default() {
        let json = dump(
            &[
                (35, "cam.front", "Built-in Front Camera", "front"),
                (36, "cam.usb", "USB Camera", "external"),
            ],
            "cam.usb",
            &[(35, 90, "Firefox"), (35, 91, "OBS Studio")],
        );
        let list = parse(&json).unwrap();
        assert_eq!(list.len(), 2);
        let front = &list[0];
        assert_eq!((front.id, front.name.as_str()), (35, "Built-in Front Camera"));
        assert_eq!(front.users, ["Firefox", "OBS Studio"]);
        assert!(!front.default && front.faces_you());
        assert_eq!(
            front.detail(),
            "Faces you · Up to 1280 × 720 · In use by Firefox, OBS Studio"
        );
        let sizes: Vec<(u32, u32)> = front.sizes.iter().map(|(s, _)| *s).collect();
        assert_eq!(sizes, [(1280, 720), (640, 480)]);
        let usb = &list[1];
        assert!(usb.default && usb.users.is_empty() && !usb.faces_you());
        assert_eq!(usb.detail(), "Plugged in · Up to 1280 × 720");
        assert!(parse("nope").is_err());
    }

    #[test]
    fn a_test_ends_without_a_picture_as_an_error() {
        let mut state = State::default();
        let json = dump(&[(35, "cam.front", "Front", "front")], "cam.front", &[]);
        let _ = state.update(Msg::Loaded(parse(&json)));
        let _ = state.update(Msg::Test("cam.front".into()));
        assert!(state.testing.is_some());
        // An earlier test's end changes nothing.
        let _ = state.update(Msg::Feed(0, Feed::Ended(Err("old".into()))));
        assert!(state.testing.is_some() && state.error.is_none());
        let id = state.testing.as_ref().unwrap().id;
        let _ = state.update(Msg::Feed(id, Feed::Ended(Err("no such device".into()))));
        assert!(state.testing.is_none());
        assert_eq!(state.error.as_deref(), Some("The camera did not start: no such device"));
    }
}
