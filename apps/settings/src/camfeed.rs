//! A camera's live picture for the Camera panel's tester. GStreamer reads
//! the PipeWire camera (at the picture size asked for), scales it to the
//! preview size and writes raw RGBA pictures to stdout, each exactly
//! width × height × 4 bytes, so they need no decoding before they are drawn.
//! At most RATE pictures a second are passed on.

use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use iced::Task;
use iced::futures::channel::mpsc;
use iced::futures::{StreamExt, stream};
use iced::widget::image;

/// Pictures per second at most.
const RATE: u32 = 15;
/// The widest preview picture.
const PREVIEW_WIDTH: u32 = 960;
/// Bytes per RGBA pixel.
const RGBA: usize = 4;

#[derive(Debug, Clone)]
pub enum Feed {
    /// gst-launch runs with this process id.
    Started(u32),
    Frame(image::Handle),
    /// It stopped: Err says why, when it was not stopped on purpose.
    Ended(Result<(), String>),
}

/// What to show: a PipeWire node name, the picture size to ask the camera
/// for (None for its own choice), the shape to show it in (the asked size,
/// or the camera's largest), turned like a mirror or not.
#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub node: String,
    pub size: Option<(u32, u32)>,
    pub shape: (u32, u32),
    pub mirror: bool,
}

impl Request {
    /// The preview picture's size: `shape` scaled to at most PREVIEW_WIDTH
    /// wide, in even pixels.
    pub fn preview(&self) -> (u32, u32) {
        let (w, h) = (self.shape.0.max(2), self.shape.1.max(2));
        let width = w.min(PREVIEW_WIDTH) & !1;
        let height = ((u64::from(width) * u64::from(h) / u64::from(w)) as u32).max(2) & !1;
        (width, height)
    }
}

/// The gst-launch arguments for `request`.
fn pipeline(request: &Request) -> Vec<String> {
    let mut parts = vec![
        "-q".to_string(),
        "pipewiresrc".into(),
        format!("target-object={}", request.node),
        "!".into(),
    ];
    if let Some((width, height)) = request.size {
        parts.extend([format!("video/x-raw,width={width},height={height}"), "!".into()]);
    }
    parts.extend(["videoconvert".into(), "!".into()]);
    if request.mirror {
        parts.extend(["videoflip".into(), "method=horizontal-flip".into(), "!".into()]);
    }
    let (width, height) = request.preview();
    parts.extend([
        "videoscale".into(),
        "!".into(),
        format!("video/x-raw,format=RGBA,width={width},height={height},pixel-aspect-ratio=1/1"),
        "!".into(),
        "fdsink".into(),
        "fd=1".into(),
    ]);
    parts
}

/// Show `request` live until the process is stopped (kill its id). The
/// camera starts when the task first runs, not when it is made.
pub fn start(request: Request) -> Task<Feed> {
    let feed = stream::once(async move {
        let (tx, rx) = mpsc::unbounded();
        std::thread::spawn(move || run(&request, &tx));
        rx
    })
    .flatten();
    Task::run(feed, |feed| feed)
}

/// gst-launch for `request`, its pictures and its end sent on `tx`.
fn run(request: &Request, tx: &mpsc::UnboundedSender<Feed>) {
    let child = Command::new("gst-launch-1.0")
        .args(pipeline(request))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match child {
        Ok(c) => c,
        Err(e) => {
            let _ = tx.unbounded_send(Feed::Ended(Err(format!("could not run gst-launch-1.0: {e}"))));
            return;
        }
    };
    let _ = tx.unbounded_send(Feed::Started(child.id()));
    let stderr = child.stderr.take().map(|mut pipe| {
        std::thread::spawn(move || {
            let mut text = String::new();
            let _ = pipe.read_to_string(&mut text);
            text
        })
    });
    let (width, height) = request.preview();
    let every = Duration::from_secs(1) / RATE;
    let mut pictures = 0;
    let mut last: Option<Instant> = None;
    if let Some(mut out) = child.stdout.take() {
        let mut picture = vec![0u8; width as usize * height as usize * RGBA];
        while out.read_exact(&mut picture).is_ok() {
            pictures += 1;
            // Read every picture, pass on only RATE a second.
            if last.is_some_and(|t| t.elapsed() < every) {
                continue;
            }
            last = Some(Instant::now());
            let handle = image::Handle::from_rgba(width, height, picture.clone());
            if tx.unbounded_send(Feed::Frame(handle)).is_err() {
                let _ = child.kill();
                return;
            }
        }
    }
    let status = child.wait();
    let errors = stderr.and_then(|t| t.join().ok()).unwrap_or_default();
    // Stopped by Stop (killed) after showing pictures is no error.
    let result = match status {
        Ok(s) if s.success() || pictures > 0 => Ok(()),
        _ => Err(errors
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("the camera gave no picture")
            .trim()
            .to_string()),
    };
    let _ = tx.unbounded_send(Feed::Ended(result));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(size: Option<(u32, u32)>, shape: (u32, u32), mirror: bool) -> Request {
        Request {
            node: "libcamera_input.x".into(),
            size,
            shape,
            mirror,
        }
    }

    #[test]
    fn previews_in_the_pictures_shape() {
        assert_eq!(request(None, (1920, 1080), false).preview(), (960, 540));
        assert_eq!(request(None, (640, 480), false).preview(), (640, 480));
        // Odd sizes round down to even pixels.
        assert_eq!(request(None, (853, 480), false).preview(), (852, 478));
    }

    #[test]
    fn asks_for_the_size_and_mirrors_only_when_asked() {
        let parts = pipeline(&request(Some((1280, 720)), (1280, 720), true));
        assert!(parts.contains(&"target-object=libcamera_input.x".to_string()));
        assert!(parts.contains(&"video/x-raw,width=1280,height=720".to_string()));
        assert!(parts.contains(&"video/x-raw,format=RGBA,width=960,height=540,pixel-aspect-ratio=1/1".to_string()));
        assert!(parts.iter().any(|p| p == "method=horizontal-flip"));
        let plain = pipeline(&request(None, (1920, 1080), false));
        assert!(
            !plain
                .iter()
                .any(|p| p.contains("flip") || p.starts_with("video/x-raw,width="))
        );
    }
}
