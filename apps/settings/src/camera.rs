//! Camera panel: the cameras PipeWire offers (`pw-dump`), the one apps get
//! by default (`wpctl set-default`), which apps use each one now, and a
//! tester: Test shows a camera's picture live under its row (camfeed.rs),
//! turned like a mirror for a camera that faces you.

use iced::widget::{column, container, image, text};
use iced::{Background, Border, ContentFit, Element, Length, Task, Theme, border};
use lucide_iced::bytes as ico;

use crate::camfeed::{self, Feed};
use crate::style::{self, Action};
use crate::system::{self, args};
use crate::ui;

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
        [place, using.as_str()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ")
    }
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
    node: String,
    pid: Option<u32>,
    frame: Option<image::Handle>,
}

#[derive(Default)]
pub struct State {
    cameras: Option<Result<Vec<Camera>, String>>,
    testing: Option<Testing>,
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
    Feed(Feed),
}

impl State {
    pub fn update(&mut self, msg: Msg) -> Task<Msg> {
        match msg {
            Msg::Load => {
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
                let mirror = self
                    .list()
                    .iter()
                    .find(|c| c.node == node)
                    .is_some_and(Camera::faces_you);
                self.error = None;
                self.testing = Some(Testing {
                    node: node.clone(),
                    pid: None,
                    frame: None,
                });
                return Task::batch([stop, camfeed::start(node, mirror).map(Msg::Feed)]);
            }
            Msg::Stop => return self.leave(),
            Msg::Feed(Feed::Started(pid)) => {
                if let Some(t) = &mut self.testing {
                    t.pid = Some(pid);
                }
            }
            Msg::Feed(Feed::Frame(handle)) => {
                if let Some(t) = &mut self.testing {
                    t.frame = Some(handle);
                }
            }
            Msg::Feed(Feed::Ended(r)) => {
                if let Err(e) = r {
                    self.error = Some(format!("The camera did not start: {e}"));
                }
                self.testing = None;
            }
        }
        Task::none()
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
                rows.push(preview(t.frame.as_ref(), c.faces_you()));
            }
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
                    "api.libcamera.location": location}}})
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
        assert_eq!(front.detail(), "Faces you · In use by Firefox, OBS Studio");
        let usb = &list[1];
        assert!(usb.default && usb.users.is_empty() && !usb.faces_you());
        assert_eq!(usb.detail(), "Plugged in");
        assert!(parse("nope").is_err());
    }

    #[test]
    fn a_test_ends_without_a_picture_as_an_error() {
        let mut state = State::default();
        let json = dump(&[(35, "cam.front", "Front", "front")], "cam.front", &[]);
        let _ = state.update(Msg::Loaded(parse(&json)));
        let _ = state.update(Msg::Test("cam.front".into()));
        assert!(state.testing.is_some());
        let _ = state.update(Msg::Feed(Feed::Ended(Err("no such device".into()))));
        assert!(state.testing.is_none());
        assert_eq!(state.error.as_deref(), Some("The camera did not start: no such device"));
    }
}
