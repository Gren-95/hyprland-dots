//! The Lucide icons the dots' apps use (settings, dots-annotate), pinned to the Lucide release in LUCIDE_VERSION and
//! kept in svg/, so a build needs no network and a new Lucide release cannot rename an icon from under the apps.
//! lucide-iced, which these replaced, downloaded the newest Lucide on every fresh build. `vendor.sh` adds the icons a
//! new `ico::NAME` needs.

pub mod bytes;
mod themed;

pub use themed::themed_icon;
