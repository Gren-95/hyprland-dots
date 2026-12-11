# dots-annotate

The screenshot editor of the dots, which replaced swappy. A Rust/iced window with the settings app's colours, font and
lucide icons: draw arrows, boxes, freehand lines and text on a picture, blur parts of it, crop it, then copy it to the
clipboard or save it beside the other screenshots.

## Running

```bash
dots-annotate ~/Pictures/Screenshots/20261208-191400.png
dots-annotate --version
```

The screenshot card (Quickshell `ScreenshotActions`, opened after `Super+Shift+S`) runs it from its Edit button (or
`E` / `Enter`). Its desktop entry (`dots-annotate.desktop`, hidden from the launcher) offers it under "Open with" for
PNG, JPEG and WebP. The window floats, centred, at the picture's size (`config/hypr/modules/rules.lua`).

## Using it

Drag on the picture with a tool; the shape follows the pointer and is kept on release.

| Tool | Key | Drag makes |
|---|---|---|
| Arrow | `A` | an arrow from where the drag started to where it ends |
| Box | `R` | a rectangle outline |
| Pen | `P` | a freehand line |
| Text | `T` | (a click) a place to type; `Enter` keeps the text, `Esc` drops it |
| Blur | `B` | a strongly blurred rectangle, to hide what is under it |
| Crop | `C` | the part that is kept; a click without a drag takes the crop away |

The colour swatches (the shell's red, orange, yellow, green, blue and purple, plus white and black) and the three dots
(thin, medium, thick: lines of 4, 7 and 12 picture pixels, text of 24, 36 and 56) apply to the next shape. Text is the
shell's font (Adwaita Sans) in bold with a small shadow, so it reads on any background. A blur also blurs what was
drawn before it.

| Keys | Action |
|---|---|
| `Ctrl+Z` / `Ctrl+Shift+Z` (or `Ctrl+Y`) | undo / redo (a crop is undone like a shape) |
| `Ctrl+C` | copy the finished picture (PNG) to the clipboard with `wl-copy` |
| `Ctrl+S` | save it as `<original name>-edited.png` (`-2`, `-3`… when taken) in the screenshot folder: the settings app's `shot-dir`, else `~/Pictures/Screenshots` |
| `Esc` | drop the text being typed, else close |

The line under the toolbar says where the picture was saved, or what failed.

In a narrower window the toolbar gets smaller instead of cutting buttons off: under 1100 px the tools show only their
symbols (name and key in a tooltip), under 700 px Copy and Save too, and whatever still does not fit wraps onto
another line.

## How it works

| File | Does |
|---|---|
| `shapes.rs` | Shapes in picture pixels, the colours, the undo/redo history |
| `render.rs` | Draws the shapes into the picture with tiny-skia (lines, arrows, boxes), cosmic-text (text) and a box blur; crops; PNG in and out (image, tiny-skia) |
| `fit.rs` | Fits the picture into the window and maps points between window and picture |
| `app.rs` | The window: toolbar, the picture, and a canvas over it for the shape being dragged, the text being typed and the crop frame |
| `output.rs` | The screenshot folder, the file name, saving and `wl-copy` |
| `style.rs` | Colours, font and button styles from the settings app |

The picture shown is the one `render.rs` makes for saving, minus the crop (shown as a frame), so what is shown is what is
saved. It is drawn again after each kept shape; the shape being dragged is drawn by the canvas, in its own state, so a
drag only redraws the canvas. The picture is a widget of its own under the canvas because inside one canvas iced draws
pictures over lines.

## Building

```bash
cargo build --release --locked
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
install -Dm755 target/release/dots-annotate ~/.local/bin/dots-annotate
```

`dots.sh setup` does the build and install and links the desktop entry. Dependencies besides iced (`image`,
`tiny-skia`, `cosmic-text`) are already in the settings app's tree; the icons are `apps/icons`, shared with it.
