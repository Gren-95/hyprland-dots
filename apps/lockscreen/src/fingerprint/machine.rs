//! When to scan, claim, stop and retry the fingerprint reader. Pure: the
//! driver feeds it what fprintd, logind and the backlight report, and
//! carries out the effects it returns.
//!
//! Rules (spec "Fingerprint"): scan only while the screen is on and the
//! machine is awake; every fresh start releases and claims again (fprintd may
//! have restarted); errors, including libfprint's overheat cut-off (which
//! fprintd reports as `verify-disconnected`), retry every 30 s; three misses
//! in a row stop scanning until the next screen-on or wake.

use std::time::Duration;

pub const RETRY_DELAY: Duration = Duration::from_secs(30);
pub const NO_MATCH_DELAY: Duration = Duration::from_millis(250);
pub const MAX_MISSES: u8 = 3;

pub const READY: &str = "Or touch the fingerprint reader";
pub const PRESENT: &str = "Reading fingerprint…";
pub const PAUSED: &str = "Fingerprint paused, retrying shortly";
pub const NO_MATCH: &str = "Fingerprint did not match";
pub const TRY_AGAIN: &str = "Could not match fingerprint. Try again.";
pub const TOO_MANY: &str = "Fingerprint auth disabled (too many failed attempts)";
pub const HINT_RETRY: &str = "Please retry fingerprint scan";
pub const HINT_SHORT: &str = "Swipe too short - try again";
pub const HINT_CENTER: &str = "Finger not centered - try again";
pub const HINT_REMOVE: &str = "Remove your finger and try again";

#[derive(Debug, Clone, PartialEq)]
pub enum FpError {
    /// No reader, or fprintd is not installed.
    NoDevice,
    /// The reader works but the user has no enrolled finger.
    NoEnrolled,
    Other(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Input {
    Start,
    Screen {
        off: bool,
    },
    Sleep {
        start: bool,
    },
    Claimed(Result<(), FpError>),
    VerifyStarted(Result<(), FpError>),
    Status {
        result: String,
        done: bool,
    },
    FingerPresent,
    RetryDue,
    /// fprintd went away or changed owner: our claim is gone.
    ReaderLost,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    ReleaseAndClaim,
    StartVerify,
    StopVerify,
    /// Arm the one retry timer; it sends `Input::RetryDue`.
    Retry(Duration),
    /// The fingerprint line under the password field ("" hides it).
    Prompt(String),
    /// A failed attempt, shown in the password field like a wrong password.
    Fail(String),
    Matched,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Phase {
    Idle,
    Claiming,
    Starting { after_miss: bool },
    Verifying,
    Waiting,
    GaveUp,
    Done,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Pending {
    Reclaim,
    Verify,
}

#[derive(Debug)]
pub struct Machine {
    phase: Phase,
    screen_off: bool,
    asleep: bool,
    misses: u8,
    pending: Option<Pending>,
}

impl Default for Machine {
    fn default() -> Self {
        Self::new()
    }
}

impl Machine {
    pub fn new() -> Self {
        Self {
            phase: Phase::Idle,
            screen_off: false,
            asleep: false,
            misses: 0,
            pending: None,
        }
    }

    pub fn handle(&mut self, input: Input) -> Vec<Effect> {
        if self.phase == Phase::Done {
            return vec![];
        }
        match input {
            Input::Start => self.start_fresh(),
            Input::Screen { off } => self.screen(off),
            Input::Sleep { start } => self.sleep(start),
            Input::Claimed(result) => self.claimed(result),
            Input::VerifyStarted(result) => self.verify_started(result),
            Input::Status { result, .. } => self.status(&result),
            Input::FingerPresent if self.phase == Phase::Verifying && !self.paused() => {
                vec![Effect::Prompt(PRESENT.into())]
            }
            Input::FingerPresent => vec![],
            Input::RetryDue => self.retry_due(),
            Input::ReaderLost => match self.phase {
                _ if self.paused() => vec![],
                Phase::Claiming | Phase::Starting { .. } | Phase::Verifying => {
                    self.failed(FpError::Other("fprintd restarted".into()), false)
                }
                _ => vec![],
            },
        }
    }

    fn paused(&self) -> bool {
        self.screen_off || self.asleep
    }

    /// True while fprintd may be scanning for us.
    fn scanning(&self) -> bool {
        matches!(self.phase, Phase::Starting { .. } | Phase::Verifying)
    }

    fn start_fresh(&mut self) -> Vec<Effect> {
        if self.paused() {
            return vec![];
        }
        self.pending = None;
        self.phase = Phase::Claiming;
        vec![Effect::ReleaseAndClaim]
    }

    /// Stops everything; `start_fresh` picks up again.
    fn pause(&mut self) -> Vec<Effect> {
        let was_scanning = self.scanning();
        self.pending = None;
        self.phase = Phase::Idle;
        if was_scanning { vec![Effect::StopVerify] } else { vec![] }
    }

    fn screen(&mut self, off: bool) -> Vec<Effect> {
        if off == self.screen_off {
            return vec![];
        }
        self.screen_off = off;
        if off {
            let mut effects = self.pause();
            effects.push(Effect::Prompt(String::new()));
            return effects;
        }
        self.misses = 0;
        self.start_fresh()
    }

    fn sleep(&mut self, start: bool) -> Vec<Effect> {
        self.asleep = start;
        if start {
            return self.pause();
        }
        self.misses = 0;
        self.start_fresh()
    }

    fn claimed(&mut self, result: Result<(), FpError>) -> Vec<Effect> {
        if self.paused() {
            return vec![];
        }
        match result {
            Ok(()) if self.phase == Phase::Claiming => {
                self.phase = Phase::Starting { after_miss: false };
                vec![Effect::StartVerify]
            }
            Ok(()) => vec![],
            Err(error) => self.failed(error, false),
        }
    }

    fn verify_started(&mut self, result: Result<(), FpError>) -> Vec<Effect> {
        if self.paused() {
            return vec![];
        }
        match (result, self.phase) {
            (Ok(()), Phase::Starting { after_miss }) => {
                self.phase = Phase::Verifying;
                vec![Effect::Prompt(if after_miss { TRY_AGAIN } else { READY }.into())]
            }
            (Ok(()), _) => vec![],
            (Err(error), _) => self.failed(error, false),
        }
    }

    fn status(&mut self, result: &str) -> Vec<Effect> {
        if self.paused() || self.phase != Phase::Verifying {
            return vec![];
        }
        let hint = match result {
            "verify-match" => {
                self.phase = Phase::Done;
                return vec![Effect::StopVerify, Effect::Matched];
            }
            "verify-no-match" => return self.missed(),
            "verify-retry-scan" => HINT_RETRY,
            "verify-swipe-too-short" => HINT_SHORT,
            "verify-finger-not-centered" => HINT_CENTER,
            "verify-remove-and-retry" => HINT_REMOVE,
            other => return self.failed(FpError::Other(other.to_string()), true),
        };
        vec![Effect::Prompt(hint.into())]
    }

    fn missed(&mut self) -> Vec<Effect> {
        self.misses += 1;
        if self.misses >= MAX_MISSES {
            self.phase = Phase::GaveUp;
            self.pending = None;
            return vec![
                Effect::StopVerify,
                Effect::Fail(TOO_MANY.into()),
                Effect::Prompt(String::new()),
            ];
        }
        self.phase = Phase::Waiting;
        let mut effects = vec![Effect::StopVerify, Effect::Fail(NO_MATCH.into())];
        effects.extend(self.arm(Pending::Verify, NO_MATCH_DELAY));
        effects
    }

    /// No reader or no enrolled finger stays silent; anything else (busy,
    /// too hot, fprintd restarted) says it is paused. Both retry later.
    fn failed(&mut self, error: FpError, stop: bool) -> Vec<Effect> {
        self.phase = Phase::Waiting;
        let mut effects = if stop { vec![Effect::StopVerify] } else { vec![] };
        effects.push(Effect::Prompt(match error {
            FpError::NoDevice | FpError::NoEnrolled => String::new(),
            FpError::Other(_) => PAUSED.into(),
        }));
        effects.extend(self.arm(Pending::Reclaim, RETRY_DELAY));
        effects
    }

    /// At most one retry is outstanding.
    fn arm(&mut self, kind: Pending, delay: std::time::Duration) -> Option<Effect> {
        if self.pending.is_some() {
            return None;
        }
        self.pending = Some(kind);
        Some(Effect::Retry(delay))
    }

    fn retry_due(&mut self) -> Vec<Effect> {
        let pending = self.pending.take();
        if self.paused() || self.phase == Phase::GaveUp {
            return vec![];
        }
        match pending {
            Some(Pending::Reclaim) => self.start_fresh(),
            Some(Pending::Verify) => {
                self.phase = Phase::Starting { after_miss: true };
                vec![Effect::StartVerify]
            }
            None => vec![],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(text: &str) -> String {
        text.to_string()
    }

    fn status(result: &str) -> Input {
        Input::Status {
            result: s(result),
            done: true,
        }
    }

    /// A machine that has claimed the reader and is scanning.
    fn verifying() -> Machine {
        let mut m = Machine::new();
        m.handle(Input::Start);
        m.handle(Input::Claimed(Ok(())));
        m.handle(Input::VerifyStarted(Ok(())));
        m
    }

    fn miss(m: &mut Machine) -> Vec<Effect> {
        m.handle(status("verify-no-match"))
    }

    #[test]
    fn start_claims() {
        let mut m = Machine::new();
        assert_eq!(m.handle(Input::Start), vec![Effect::ReleaseAndClaim]);
        assert_eq!(m.handle(Input::Claimed(Ok(()))), vec![Effect::StartVerify]);
        assert_eq!(m.handle(Input::VerifyStarted(Ok(()))), vec![Effect::Prompt(s(READY))]);
    }

    #[test]
    fn match_unlocks() {
        let mut m = verifying();
        assert_eq!(
            m.handle(status("verify-match")),
            vec![Effect::StopVerify, Effect::Matched]
        );
    }

    #[test]
    fn no_match_restarts_then_gives_up() {
        let mut m = verifying();
        for _ in 0..2 {
            assert_eq!(
                miss(&mut m),
                vec![
                    Effect::StopVerify,
                    Effect::Fail(s(NO_MATCH)),
                    Effect::Retry(NO_MATCH_DELAY)
                ]
            );
            assert_eq!(m.handle(Input::RetryDue), vec![Effect::StartVerify]);
            assert_eq!(
                m.handle(Input::VerifyStarted(Ok(()))),
                vec![Effect::Prompt(s(TRY_AGAIN))]
            );
        }
        assert_eq!(
            miss(&mut m),
            vec![Effect::StopVerify, Effect::Fail(s(TOO_MANY)), Effect::Prompt(s(""))]
        );
        assert_eq!(m.handle(Input::RetryDue), vec![]);
    }

    #[test]
    fn screen_on_after_give_up_starts_fresh() {
        let mut m = verifying();
        for _ in 0..3 {
            miss(&mut m);
            m.handle(Input::RetryDue);
            m.handle(Input::VerifyStarted(Ok(())));
        }
        m.handle(Input::Screen { off: true });
        assert_eq!(m.handle(Input::Screen { off: false }), vec![Effect::ReleaseAndClaim]);
        m.handle(Input::Claimed(Ok(())));
        m.handle(Input::VerifyStarted(Ok(())));
        assert_eq!(
            miss(&mut m),
            vec![
                Effect::StopVerify,
                Effect::Fail(s(NO_MATCH)),
                Effect::Retry(NO_MATCH_DELAY)
            ]
        );
    }

    #[test]
    fn hints_keep_scanning() {
        let mut m = verifying();
        for (result, hint) in [
            ("verify-retry-scan", HINT_RETRY),
            ("verify-swipe-too-short", HINT_SHORT),
            ("verify-finger-not-centered", HINT_CENTER),
            ("verify-remove-and-retry", HINT_REMOVE),
        ] {
            assert_eq!(m.handle(status(result)), vec![Effect::Prompt(s(hint))]);
        }
    }

    #[test]
    fn overheat_pauses_and_reclaims() {
        for result in ["verify-disconnected", "verify-unknown-error"] {
            let mut m = verifying();
            assert_eq!(
                m.handle(status(result)),
                vec![
                    Effect::StopVerify,
                    Effect::Prompt(s(PAUSED)),
                    Effect::Retry(RETRY_DELAY)
                ]
            );
            assert_eq!(m.handle(Input::RetryDue), vec![Effect::ReleaseAndClaim]);
        }

        let mut m = Machine::new();
        m.handle(Input::Start);
        assert_eq!(
            m.handle(Input::Claimed(Err(FpError::Other(s("busy"))))),
            vec![Effect::Prompt(s(PAUSED)), Effect::Retry(RETRY_DELAY)]
        );

        let mut m = Machine::new();
        m.handle(Input::Start);
        m.handle(Input::Claimed(Ok(())));
        assert_eq!(
            m.handle(Input::VerifyStarted(Err(FpError::Other(s("too hot"))))),
            vec![Effect::Prompt(s(PAUSED)), Effect::Retry(RETRY_DELAY)]
        );
    }

    #[test]
    fn no_device_is_silent_and_retries_slowly() {
        let mut m = Machine::new();
        m.handle(Input::Start);
        assert_eq!(
            m.handle(Input::Claimed(Err(FpError::NoDevice))),
            vec![Effect::Prompt(s("")), Effect::Retry(RETRY_DELAY)]
        );
        assert_eq!(
            m.handle(Input::Claimed(Err(FpError::NoDevice))),
            vec![Effect::Prompt(s(""))]
        );
    }

    #[test]
    fn no_enrolled_is_silent() {
        let mut m = Machine::new();
        m.handle(Input::Start);
        m.handle(Input::Claimed(Ok(())));
        assert_eq!(
            m.handle(Input::VerifyStarted(Err(FpError::NoEnrolled))),
            vec![Effect::Prompt(s("")), Effect::Retry(RETRY_DELAY)]
        );
    }

    #[test]
    fn finger_present_prompt() {
        let mut m = verifying();
        assert_eq!(m.handle(Input::FingerPresent), vec![Effect::Prompt(s(PRESENT))]);
        m.handle(Input::Screen { off: true });
        assert_eq!(m.handle(Input::FingerPresent), vec![]);
    }

    #[test]
    fn screen_off_stops_and_screen_on_reclaims() {
        let mut m = verifying();
        assert_eq!(
            m.handle(Input::Screen { off: true }),
            vec![Effect::StopVerify, Effect::Prompt(s(""))]
        );
        assert_eq!(m.handle(Input::Screen { off: false }), vec![Effect::ReleaseAndClaim]);
        assert_eq!(m.handle(Input::Screen { off: false }), vec![]);
    }

    #[test]
    fn sleep_stops_and_wake_reclaims() {
        let mut m = verifying();
        assert_eq!(m.handle(Input::Sleep { start: true }), vec![Effect::StopVerify]);
        assert_eq!(m.handle(Input::Sleep { start: false }), vec![Effect::ReleaseAndClaim]);

        let mut m = verifying();
        m.handle(Input::Sleep { start: true });
        m.handle(Input::Screen { off: true });
        assert_eq!(m.handle(Input::Sleep { start: false }), vec![]);
        assert_eq!(m.handle(Input::Screen { off: false }), vec![Effect::ReleaseAndClaim]);
    }

    #[test]
    fn status_while_paused_is_ignored() {
        let mut m = verifying();
        m.handle(Input::Screen { off: true });
        for result in [
            "verify-match",
            "verify-no-match",
            "verify-disconnected",
            "verify-retry-scan",
        ] {
            assert_eq!(m.handle(status(result)), vec![]);
        }
        assert_eq!(m.handle(Input::RetryDue), vec![]);
    }

    #[test]
    fn reader_lost_pauses_and_reclaims() {
        let mut m = verifying();
        assert_eq!(
            m.handle(Input::ReaderLost),
            vec![Effect::Prompt(s(PAUSED)), Effect::Retry(RETRY_DELAY)]
        );
        assert_eq!(m.handle(Input::RetryDue), vec![Effect::ReleaseAndClaim]);
    }

    #[test]
    fn reader_lost_while_paused_is_ignored() {
        let mut m = verifying();
        m.handle(Input::Screen { off: true });
        assert_eq!(m.handle(Input::ReaderLost), vec![]);
    }

    #[test]
    fn retry_due_without_pending_retry_is_ignored() {
        let mut m = verifying();
        assert_eq!(m.handle(Input::RetryDue), vec![]);
    }
}
