//! dots-type: types the text on stdin into the focused window, as if it were keyed in. For places that do not take
//! a paste. The clipboard popup runs it (config/quickshell/Clipboard.qml).

mod held;
mod keymap;
mod wayland;

use std::io::Read;
use std::process::ExitCode;
use std::time::Duration;

const USAGE: &str = "Usage: dots-type [--wait ms] [--released] [--delay ms] < text

Types the text on stdin into the focused window through a virtual keyboard,
whatever the keyboard layout. A newline is typed as Enter and a tab as Tab.

  --wait ms    wait before the first key (default 0)
  --released   then wait until Ctrl, Shift, Alt and Super are let go, for a
               start from a shortcut: a key typed with one held would run
               the compositor's bind for it (needs the input group)
  --delay ms   wait after each key press and release (default 4)
  -h, --help   show this help";

const DEFAULT_KEY_DELAY_MS: u64 = 4;
/// More than this is not typed: at the default delay it would hold the keyboard for minutes with no way to stop it.
const MAX_CHARS: usize = 20_000;
/// How long --released waits for the modifiers before it gives up.
const RELEASE_LIMIT: Duration = Duration::from_secs(5);

#[derive(Debug, PartialEq)]
struct Options {
    wait: Duration,
    wait_released: bool,
    key_delay: Duration,
}

#[derive(Debug, PartialEq)]
enum Parsed {
    Run(Options),
    Help,
}

fn parse_args(args: &[String]) -> Result<Parsed, String> {
    let mut options = Options {
        wait: Duration::ZERO,
        wait_released: false,
        key_delay: Duration::from_millis(DEFAULT_KEY_DELAY_MS),
    };
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let mut millis = || {
            let value = args.next().ok_or(format!("{arg} needs a number of milliseconds"))?;
            let parsed: u64 = value
                .parse()
                .map_err(|_| format!("{arg} {value}: not a number of milliseconds"))?;
            Ok::<Duration, String>(Duration::from_millis(parsed))
        };
        match arg.as_str() {
            "-h" | "--help" => return Ok(Parsed::Help),
            "--wait" => options.wait = millis()?,
            "--released" => options.wait_released = true,
            "--delay" => options.key_delay = millis()?,
            other => return Err(format!("unknown argument {other}")),
        }
    }
    Ok(Parsed::Run(options))
}

fn run(options: &Options) -> Result<(), String> {
    let mut bytes = Vec::new();
    std::io::stdin()
        .read_to_end(&mut bytes)
        .map_err(|e| format!("could not read stdin: {e}"))?;
    let text = String::from_utf8(bytes).map_err(|_| "stdin is not text (UTF-8)".to_string())?;
    let count = text.chars().count();
    if count > MAX_CHARS {
        return Err(format!("{count} characters is too much to type (at most {MAX_CHARS})"));
    }
    let segments = keymap::plan(&text);
    if segments.is_empty() {
        return Ok(());
    }
    std::thread::sleep(options.wait);
    if options.wait_released {
        held::wait_released(RELEASE_LIMIT)?;
    }
    wayland::type_segments(&segments, options.key_delay)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let options = match parse_args(&args) {
        Ok(Parsed::Help) => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Ok(Parsed::Run(options)) => options,
        Err(e) => {
            eprintln!("dots-type: {e}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    match run(&options) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("dots-type: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn should_use_the_defaults_without_arguments() {
        let expected = Options {
            wait: Duration::ZERO,
            wait_released: false,
            key_delay: Duration::from_millis(DEFAULT_KEY_DELAY_MS),
        };
        assert_eq!(parse_args(&[]), Ok(Parsed::Run(expected)));
    }

    #[test]
    fn should_read_the_waits() {
        let expected = Options {
            wait: Duration::from_millis(200),
            wait_released: true,
            key_delay: Duration::from_millis(10),
        };
        assert_eq!(
            parse_args(&args(&["--wait", "200", "--released", "--delay", "10"])),
            Ok(Parsed::Run(expected))
        );
    }

    #[test]
    fn should_refuse_a_bad_or_missing_number_and_an_unknown_argument() {
        assert!(parse_args(&args(&["--wait", "soon"])).is_err());
        assert!(parse_args(&args(&["--delay"])).is_err());
        assert!(parse_args(&args(&["--fast"])).is_err());
    }

    #[test]
    fn should_show_help() {
        assert_eq!(parse_args(&args(&["--help"])), Ok(Parsed::Help));
    }
}
