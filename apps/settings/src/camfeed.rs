//! A camera's live picture for the Camera panel's tester: GStreamer reads
//! the PipeWire camera at the picture size asked for and writes it as a run
//! of JPEG pictures to stdout, which `take_frames` cuts apart.

use std::io::Read;
use std::process::{Command, Stdio};

use iced::Task;
use iced::futures::channel::mpsc;
use iced::futures::{StreamExt, stream};
use iced::widget::image;

/// Pictures per second at most.
const RATE: u32 = 15;
/// JPEG start and end markers.
const START: [u8; 2] = [0xff, 0xd8];
const END: [u8; 2] = [0xff, 0xd9];

#[derive(Debug, Clone)]
pub enum Feed {
    /// gst-launch runs with this process id.
    Started(u32),
    Frame(image::Handle),
    /// It stopped: Err says why, when it was not stopped on purpose.
    Ended(Result<(), String>),
}

/// What to show: a PipeWire node name, the picture size to ask the camera
/// for (None for its own choice), turned like a mirror or not.
#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub node: String,
    pub size: Option<(u32, u32)>,
    pub mirror: bool,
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
    parts.extend([
        "videorate".into(),
        format!("max-rate={RATE}"),
        "!".into(),
        "jpegenc".into(),
        "!".into(),
        "fdsink".into(),
        "fd=1".into(),
    ]);
    parts
}

fn find(haystack: &[u8], needle: [u8; 2], from: usize) -> Option<usize> {
    haystack
        .get(from..)?
        .windows(2)
        .position(|w| w == needle)
        .map(|i| i + from)
}

/// The whole JPEG pictures at the start of `buffer`, taken out of it; a
/// picture still arriving stays. (The end marker cannot occur inside a
/// picture's data, where 0xff is always followed by 0x00.)
pub fn take_frames(buffer: &mut Vec<u8>) -> Vec<Vec<u8>> {
    let mut frames = Vec::new();
    let mut used = 0;
    loop {
        let Some(start) = find(buffer, START, used) else {
            // No picture begins: keep a last byte that may start a marker.
            used = used.max(buffer.len().saturating_sub(1));
            break;
        };
        let Some(end) = find(buffer, END, start + 2) else {
            used = start;
            break;
        };
        frames.push(buffer[start..end + 2].to_vec());
        used = end + 2;
    }
    buffer.drain(..used.min(buffer.len()));
    frames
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
    let mut pictures = 0;
    if let Some(mut out) = child.stdout.take() {
        let mut buffer = Vec::new();
        let mut chunk = [0u8; 64 * 1024];
        while let Ok(n) = out.read(&mut chunk) {
            if n == 0 {
                break;
            }
            buffer.extend_from_slice(&chunk[..n]);
            for frame in take_frames(&mut buffer) {
                pictures += 1;
                if tx
                    .unbounded_send(Feed::Frame(image::Handle::from_bytes(frame)))
                    .is_err()
                {
                    let _ = child.kill();
                    return;
                }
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

    #[test]
    fn cuts_pictures_apart() {
        let first = [0xff, 0xd8, 1, 2, 0xff, 0x00, 0xff, 0xd9];
        let second = [0xff, 0xd8, 3, 0xff, 0xd9];
        let mut buffer = first.to_vec();
        buffer.extend(second);
        // The third has only begun.
        buffer.extend([0xff, 0xd8, 4]);
        let frames = take_frames(&mut buffer);
        assert_eq!(frames, [first.to_vec(), second.to_vec()]);
        assert_eq!(buffer, [0xff, 0xd8, 4]);
        buffer.extend([5, 0xff, 0xd9]);
        assert_eq!(take_frames(&mut buffer), [vec![0xff, 0xd8, 4, 5, 0xff, 0xd9]]);
        assert!(buffer.is_empty());
    }

    #[test]
    fn asks_for_the_size_and_mirrors_only_when_asked() {
        let request = Request {
            node: "libcamera_input.x".into(),
            size: Some((1280, 720)),
            mirror: true,
        };
        let parts = pipeline(&request);
        assert!(parts.contains(&"target-object=libcamera_input.x".to_string()));
        assert!(parts.contains(&"video/x-raw,width=1280,height=720".to_string()));
        assert!(parts.iter().any(|p| p == "method=horizontal-flip"));
        let plain = pipeline(&Request {
            size: None,
            mirror: false,
            ..request
        });
        assert!(!plain.iter().any(|p| p.contains("flip") || p.contains("width=")));
    }
}
