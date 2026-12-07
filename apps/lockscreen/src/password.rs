//! The password check: PAM service `password-auth`, Fedora's password-only
//! stack. `system-auth` holds pam_fprintd, which would make a typed password
//! wait for a finger scan; the finger is read separately (fingerprint/).
//!
//! No unit test calls PAM: a wrong password would count against faillock.

use pam_client2::conv_mock::Conversation;
use pam_client2::{Context, Flag};

const SERVICE: &str = "password-auth";

/// Blocking; call from `spawn_blocking`. The password goes to PAM exactly as
/// typed.
pub fn check(user: &str, password: &str) -> Result<(), String> {
    let mut context = Context::new(SERVICE, Some(user), Conversation::with_credentials(user, password))
        .map_err(|error| error.to_string())?;
    context.authenticate(Flag::NONE).map_err(|error| error.to_string())?;
    context.acct_mgmt(Flag::NONE).map_err(|error| error.to_string())
}
