//! Idle dimming, locking, screen-off and suspend, as hypridle did them: the compositor tells when the user has been
//! idle for each time (Wayland `ext-idle-notify`), and this runs the step's commands, and the resume commands when the
//! user is back. The four times are the `$name = seconds` lines of `hypr/idle.conf`, which the settings app edits.

/// The file below the config folder that holds the idle times.
pub const CONFIG: &str = "hypr/idle.conf";

/// Seconds of idle before each step; 0 turns the step off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Times {
    pub dim: u32,
    pub lock: u32,
    pub screen_off: u32,
    pub suspend: u32,
}

/// Commands run one after the other; one that fails does not stop the next.
pub type Commands = &'static [&'static [&'static str]];

/// What to run after `after` seconds of idle, and when the user is back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Step {
    pub after: u32,
    pub on_idle: Commands,
    pub on_resume: Commands,
}

// The commands hypridle.conf ran. The backlight goes to 10, not 0, which an OLED panel shows as off.
const DIM: Commands = &[&["brightnessctl", "-s", "set", "10"]];
const UNDIM: Commands = &[&["brightnessctl", "-r"]];
const KEYBOARD_OFF: Commands = &[&["brightnessctl", "-s", "-d", "*::kbd_backlight", "set", "0"]];
const KEYBOARD_BACK: Commands = &[&["brightnessctl", "-r", "-d", "*::kbd_backlight"]];
const LOCK: Commands = &[&["loginctl", "lock-session"]];
const SCREEN_OFF: Commands = &[&["hyprctl", "dispatch", "hl.dsp.dpms(\"off\")"]];
const SCREEN_ON: Commands = &[
    &["hyprctl", "dispatch", "hl.dsp.dpms(\"on\")"],
    &["brightnessctl", "-r"],
];
const SUSPEND: Commands = &[&["systemctl", "suspend"]];
const NOTHING: Commands = &[];

/// The seconds of a `$name = N` line; text after the number (a comment) is ignored.
fn read_var(text: &str, name: &str) -> Option<u32> {
    text.lines().find_map(|line| {
        let (key, value) = line.trim().split_once('=')?;
        if key.trim().strip_prefix('$')? != name {
            return None;
        }
        value.split_whitespace().next()?.parse().ok()
    })
}

pub fn parse(text: &str) -> Result<Times, String> {
    let var = |name: &str| read_var(text, name).ok_or_else(|| format!("idle.conf has no ${name} line"));
    Ok(Times {
        dim: var("dim_after")?,
        lock: var("lock_after")?,
        screen_off: var("screen_off_after")?,
        suspend: var("suspend_after")?,
    })
}

/// The steps for `times`, in hypridle.conf's order, without those turned off.
pub fn steps(times: &Times) -> Vec<Step> {
    let step = |after, on_idle, on_resume| Step {
        after,
        on_idle,
        on_resume,
    };
    [
        step(times.dim, DIM, UNDIM),
        step(times.dim, KEYBOARD_OFF, KEYBOARD_BACK),
        step(times.lock, LOCK, NOTHING),
        step(times.screen_off, SCREEN_OFF, SCREEN_ON),
        step(times.suspend, SUSPEND, NOTHING),
    ]
    .into_iter()
    .filter(|step| step.after > 0)
    .collect()
}

/// Which steps have run, so that a step's resume commands run only after its idle ones, and once.
#[derive(Debug)]
pub struct Tracker {
    idle: Vec<bool>,
}

impl Tracker {
    pub fn new(steps: usize) -> Self {
        Self {
            idle: vec![false; steps],
        }
    }

    /// `Some(step)` when step's idle commands are due.
    pub fn idled(&mut self, step: usize) -> Option<usize> {
        let slot = self.idle.get_mut(step)?;
        (!std::mem::replace(slot, true)).then_some(step)
    }

    /// `Some(step)` when step's resume commands are due.
    pub fn resumed(&mut self, step: usize) -> Option<usize> {
        let slot = self.idle.get_mut(step)?;
        std::mem::replace(slot, false).then_some(step)
    }

    /// The steps whose resume commands are due because the timers stop (an inhibitor, new times).
    pub fn release_all(&mut self) -> Vec<usize> {
        (0..self.idle.len()).filter_map(|step| self.resumed(step)).collect()
    }
}

/// Runs `commands` one after the other, saying on stderr which failed.
pub async fn run(commands: Commands) {
    for argv in commands {
        let Some((program, args)) = argv.split_first() else {
            continue;
        };
        let status = tokio::process::Command::new(program)
            .args(args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .status()
            .await;
        if !status.as_ref().is_ok_and(|status| status.success()) {
            let why = status.map_or_else(|error| error.to_string(), |status| status.to_string());
            eprintln!("dots-sessiond: {} failed: {why}", argv.join(" "));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONF: &str =
        "# idle times\n$dim_after = 150\n$lock_after = 300\n$screen_off_after = 480\n$suspend_after = 900\n";

    #[test]
    fn reads_the_four_times() {
        assert_eq!(
            parse(CONF),
            Ok(Times {
                dim: 150,
                lock: 300,
                screen_off: 480,
                suspend: 900
            })
        );
    }

    #[test]
    fn a_missing_time_is_named() {
        let text = CONF.replace("$lock_after = 300\n", "");
        assert_eq!(parse(&text), Err("idle.conf has no $lock_after line".to_owned()));
    }

    #[test]
    fn spaces_and_comments_do_not_matter() {
        let text = CONF.replace("$dim_after = 150", "  $dim_after=90   # short");
        assert_eq!(parse(&text).map(|times| times.dim), Ok(90));
    }

    #[test]
    fn each_time_has_its_steps_in_order() {
        let times = parse(CONF).unwrap();
        let afters: Vec<u32> = steps(&times).iter().map(|step| step.after).collect();
        assert_eq!(afters, [150, 150, 300, 480, 900]);
    }

    #[test]
    fn a_zero_time_is_off() {
        let times = Times {
            suspend: 0,
            ..parse(CONF).unwrap()
        };
        assert!(steps(&times).iter().all(|step| step.after > 0));
        assert_eq!(steps(&times).len(), 4);
    }

    #[test]
    fn resume_runs_only_after_idle() {
        let all = steps(&parse(CONF).unwrap());
        let mut tracker = Tracker::new(all.len());
        assert!(tracker.resumed(0).is_none());
        assert_eq!(tracker.idled(0), Some(0));
        assert_eq!(tracker.idled(0), None);
        assert_eq!(tracker.resumed(0), Some(0));
        assert!(tracker.resumed(0).is_none());
    }

    #[test]
    fn disarming_resumes_what_is_idle() {
        let mut tracker = Tracker::new(5);
        tracker.idled(0);
        tracker.idled(1);
        assert_eq!(tracker.release_all(), vec![0, 1]);
        assert!(tracker.release_all().is_empty());
    }
}
