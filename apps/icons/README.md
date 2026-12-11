# dots-icons

The Lucide icons the dots' Rust apps use (`apps/settings`, `apps/annotate`), as SVG files in `svg/`, pinned to the
Lucide release in `LUCIDE_VERSION`. `src/bytes.rs` has one `&[u8]` constant per icon (`UNDO_2` is `undo-2.svg`) and
`themed_icon` draws one in the colour of the text around it.

It replaced the `lucide-iced` crate, whose build script downloaded the newest Lucide release from GitHub on every
fresh build: builds needed network access, and a Lucide release that renamed or dropped an icon broke the apps (1.90.0
dropped `accessibility` and `square-split-horizontal`).

## Adding an icon or moving to a newer Lucide

1. Use `ico::NEW_NAME` in the app (find names at <https://lucide.dev/icons>).
2. Download the Lucide release named in `LUCIDE_VERSION` (or a newer one, then write its version there) and unpack it:
   `curl -fsSL https://github.com/lucide-icons/lucide/archive/refs/tags/<version>.tar.gz | tar xz`
3. Run `apps/icons/vendor.sh lucide-<version>/icons`. It copies the icons the apps use into `svg/`, drops the ones
   none uses, and writes `src/bytes.rs`; it stops when an icon is not in that release.

## Licences

The icons are Lucide's (`svg/LICENSE`, ISC with parts from Feather, MIT). `src/themed.rs` is from lucide-iced 0.4.0
(`LICENSE-lucide-iced`, ISC).

The crate does not build on its own (iced without a window backend); it builds as part of the apps.
