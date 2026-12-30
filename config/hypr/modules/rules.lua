-- ## WINDOW RULES ###

-- Zoom menu window
hl.window_rule({
    match = {
        class = "zoom",
        title = "(menu window)",
    },
    stay_focused = true,
})

-- Suppress maximize event for all windows
hl.window_rule({
    match = {
        class = ".*",
    },
    suppress_event = "maximize",
})

-- Prevent focus on empty, floating, non-fullscreen, non-pinned XWayland windows
hl.window_rule({
    match = {
        class = "^$",
        title = "^$",
    },
    no_focus = true,
})

-- (slurp window rules removed: slurp runs as a wlr_layer_shell surface, not a
-- toplevel, so window rule matchers never matched. slurp manages its own
-- overlay.)

-- Picture-in-Picture (Firefox "Picture-in-Picture", Brave "Picture in picture"):
-- float, pin to all workspaces, don't steal focus, default 16:9 480x270 that
-- keeps its ratio when resized, no border or blur, parked near the top-right
-- corner when it opens (drag it elsewhere afterwards).
hl.window_rule({
    match = {
        title = "^(Picture-in-Picture|Picture in picture|PiP)$",
    },
    float = true,
    pin = true,
    no_initial_focus = true,
    size = "480 270",
    keep_aspect_ratio = true,
    border_size = 0,
    move = "(monitor_w-window_w-40) (monitor_h*0.04)",
    no_blur = true,
})

-- Browsers open a small "... is sharing your screen" control window during a
-- screen share. Park it on the special workspace instead of tiling it.
hl.window_rule({
    match = {
        title = ".*is sharing.*",
    },
    workspace = "special silent",
})

-- XWayland video bridge
hl.window_rule({
    match = {
        class = "^(xwaylandvideobridge)$",
    },
    opacity = "0.0 override",
    no_anim = true,
    no_initial_focus = true,
    max_size = "1 1",
    no_blur = true,
    no_focus = true,
})

-- GNOME Calendar
hl.window_rule({
    match = {
        title = "^(Calendar)$",
    },
    float = true,
    pin = true,
    size = "400 400",
    move = "39% 12%",
})

-- GNOME apps
hl.window_rule({
    match = {
        class = "^(org\\.gnome\\.)",
    },
    rounding = 12,
    decorate = false,
})

-- Force tiled
hl.window_rule({
    match = {
        class = "^(gnome-control-center)$",
    },
    tile = true,
})
hl.window_rule({
    match = {
        class = "^(nm-connection-editor)$",
    },
    tile = true,
})

-- Force floating
hl.window_rule({
    match = {
        class = "^(blueman-manager)$",
    },
    float = true,
})
hl.window_rule({
    match = {
        class = "^(xdg-desktop-portal)$",
    },
    float = true,
    center = 1,
})
hl.window_rule({
    match = {
        class = "^(zoom)$",
    },
    float = true,
})
-- The screenshot editor opens at the picture's size (apps/annotate).
hl.window_rule({
    match = {
        class = "^(dots-annotate)$",
    },
    float = true,
    center = 1,
})

-- The media player opens at the size of the video.
hl.window_rule({
    match = {
        class = "^(unreel)$",
    },
    float = true,
    center = 1,
})

-- Dialogs that should never tile: audio mixer, polkit prompts, file pickers.
hl.window_rule({
    match = {
        class = "^(org\\.pulseaudio\\.pavucontrol|pavucontrol|polkit-gnome-authentication-agent-1|org\\.kde\\.polkit-kde-authentication-agent-1)$",
    },
    float = true,
    center = 1,
})
hl.window_rule({
    match = {
        title = "^(Open File|Open Folder|Save As|Save File|Select Folder|Choose Files?)$",
    },
    float = true,
    center = 1,
})

-- Drop-down terminal (scripts/scratchpad.sh, Super+X) on special:scratchpad.
hl.window_rule({
    match = {
        class = "^(scratchpad)$",
    },
    float = true,
    size = "1100 600",
    center = 1,
})

-- WinApps windows: tile, open on workspace 9. Matches the per-app /wm-class
-- names AND the full-desktop "Microsoft Windows" session. Tiling is safe;
-- NEVER fullscreen a WinApps/sdl-freerdp window: SDL grabs the keyboard in
-- fullscreen and locks the Hyprland session (no keyboard grab while tiled).
-- suppress_event = fullscreen ignores the app's own fullscreen requests so
-- the RDP window can't put itself into the session-locking state.
hl.window_rule({
    match = {
        class = "^Microsoft (Word|Excel|PowerPoint|Outlook|OneNote|Publisher|Access|Windows)$",
    },
    workspace = "9",
    tile = true,
    suppress_event = "fullscreen",
})

-- Proton/Wine desktop tools (MO2, BodySlide, xEdit/SSEEdit, Creation Kit, etc.)

-- run as native-Wayland toplevels (class = the .exe name). Under dwindle they

-- tile and squish the layout — and so do their modal dialogs/popups. Float

-- every wine ".exe" window so tools and their popups appear at natural size.

-- The actual game is class steam_app_* (fullscreen rule below), so it's not

-- matched here; the skyrim*.exe fullscreen safety covers Proton-Wayland naming.
hl.window_rule({
    match = {
        class = ".*\\.exe$",
    },
    float = true,
    center = 1,
})

-- Some wine dialogs (e.g. BodySlide's "Batch Build" / "Processing Outfits")

-- map at a near-zero size then resize, and Hyprland keeps the tiny float size,

-- so they open as a squished sliver. Floor their size so they can't collapse.
hl.window_rule({
    match = {
        class = ".*\\.exe$",
    },
    min_size = "520 420",
})
hl.window_rule({
    match = {
        class = "^(skyrimse\\.exe|skyrimselauncher\\.exe|skyrimvr\\.exe)$",
    },
    fullscreen = true,
})

-- Skyrim runs borderless with its own vsync (SSE Display Tweaks EnableVSync=true),
-- so it blocks in Present() waiting for a frame callback. Hyprland stops sending
-- those to windows on a hidden workspace, so switching away froze the game with no
-- way back. Keep rendering it while it's not visible (misc:render_unfocused_fps)
-- so the callbacks keep arriving and it can never stall.
hl.window_rule({
    match = {
        class = "^(skyrimse\\.exe|skyrimvr\\.exe)$",
    },
    render_unfocused = true,
})

-- Decorations
hl.window_rule({
    match = {
        class = "^(zen)$",
    },
    decorate = false,
})

-- Steam games (Proton-wrapped) — force fullscreen so they don't open

-- small / windowed when the game itself doesn't apply its mode.
hl.window_rule({
    match = {
        class = "^(steam_app_.*)$",
    },
    fullscreen = true,
})

-- Gaming: lower input lag inside fullscreen apps. `immediate on` requires

-- general:allow_tearing = true (set in general.lua); tearing only happens

-- inside fullscreen apps, the desktop stays vsynced.

-- (Hyprland 0.55.1 doesn't accept `idleinhibit` as a window rule — Wayland

-- fullscreen apps that need to prevent sleep should request the

-- org.freedesktop.ScreenSaver inhibit themselves. Quickshell IdleService

-- does that for media playback and for fullscreen windows.)
hl.window_rule({
    match = {
        fullscreen = 1,
    },
    immediate = true,
})
