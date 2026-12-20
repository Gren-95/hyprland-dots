hl.env("XCURSOR_SIZE", "24")
hl.env("HYPRCURSOR_SIZE", "24")
hl.env("HYPRCURSOR_THEME", "Adwaita")
hl.env("XCURSOR_THEME", "Adwaita")
hl.env("QT_QPA_PLATFORMTHEME", "hyprqt6engine")
hl.env("QML_IMPORT_PATH", os.getenv("HOME") .. "/.local/lib64/qt6/qml")
hl.env("CARGO_HOME", os.getenv("HOME") .. "/.local/share/cargo")
hl.env("BUN_INSTALL", os.getenv("HOME") .. "/.local/share/bun")
hl.env("NPM_CONFIG_USERCONFIG", os.getenv("HOME") .. "/.config/npm/npmrc")
hl.env("PYTHON_HISTORY", os.getenv("HOME") .. "/.local/state/python/history")

-- ~/.local/bin (the settings app, upi, user installs) for everything Hyprland
-- starts: the launcher's desktop entries run plain command names. Added once,
-- so a config reload does not stack copies.
local local_bin = os.getenv("HOME") .. "/.local/bin"
local path = os.getenv("PATH")
if not (":" .. path .. ":"):find(":" .. local_bin .. ":", 1, true) then
    hl.env("PATH", local_bin .. ":" .. path)
end

-- Silence Quickshell's per-desktop-entry parse warnings — they come from

-- system .desktop files we don't ship (some use non-standard `\$` escapes

-- in Exec=) and can't fix. Keeps the qslog readable.
hl.env("QT_LOGGING_RULES", "quickshell.desktopentry.warning=false")

hl.on("hyprland.start", function()
    hl.exec_cmd("bash ~/.config/scripts/restart.sh")
end)

-- Immich + Jellyfin sync are scheduled via cron, toggleable from Quick Actions.

-- See dots-sessiond sync (apps/sessiond).

-- Auto-switch power profile on AC plug/unplug: dots-sessiond does it and runs
-- as a systemd user unit (share/systemd/user/dots-sessiond.service), restarted by
-- restart.sh, so it is not launched here.

-- Keep Nautilus resident so file-manager windows open in ~0.2s instead of ~2s

-- (cold D-Bus activation of the GTK4 app is the slow part; the service isn't

-- GNOME-session-managed on Hyprland, so nothing keeps it alive otherwise).
hl.on("hyprland.start", function()
    hl.exec_cmd("/usr/bin/nautilus --gapplication-service")
end)
