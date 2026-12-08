// The one place that decides "idle inhibited, and why". Stay Awake (manual
// toggle, plus media / AC power per settings), media playing, a fullscreen
// window or a Claude Code session at work hold one ScreenSaver inhibitor
// (scripts/idle-inhibit-hold.sh). dots-sessiond provides ScreenSaver and keeps
// its idle steps off while any hold is in place; locking before sleep goes on
// working. Claude Code reports its sessions through hooks
// (scripts/claude-activity.sh).
// Instantiated once in shell.qml as idleService; QuickActions' Stay Awake tile
// and StatusIndicators observe the same state.
import QtQuick
import Quickshell
import Quickshell.Io
import Quickshell.Hyprland
import Quickshell.Services.Mpris
import Quickshell.Services.UPower

Scope {
    id: svc

    // The user's Stay Awake toggle. Persisted, so a config reload keeps it.
    readonly property bool manual: settingsStore.idleStayAwake

    readonly property bool anyPlaying: {
        const list = (Mpris.players && Mpris.players.values) || [];
        return list.some(p => p && p.playbackState === MprisPlaybackState.Playing);
    }
    readonly property bool onAC: !UPower.onBattery

    readonly property bool wantInhibit: manual
        || (settingsStore.idleInhibitOnMedia && anyPlaying)
        || (settingsStore.idleInhibitOnPower && onAC)
    // Any workspace has a fullscreen window. Quickshell keeps the workspace
    // objects current from Hyprland's events.
    readonly property bool fullscreenActive:
        Hyprland.workspaces.values.some(w => w.lastIpcObject && w.lastIpcObject.hasfullscreen === true)

    // Claude Code sessions currently working, reported by claude-activity.sh.
    property int claudeSessions: 0

    // Also held while media plays, a window is fullscreen, or Claude Code is
    // working, whatever the Stay Awake settings say.
    readonly property bool wantHold: wantInhibit || anyPlaying || fullscreenActive || claudeSessions > 0
    property bool holding: false
    readonly property string holdReason: manual ? "manual"
        : (settingsStore.idleInhibitOnMedia && anyPlaying) ? "media playing"
        : (settingsStore.idleInhibitOnPower && onAC) ? "on AC power"
        : anyPlaying ? "media playing"
        : fullscreenActive ? "fullscreen" : "Claude working"

    readonly property bool effectiveInhibited: holding
    // Stay Awake proper (the toggle or its media / AC rules), for the bar.
    readonly property bool stayAwake: holding && wantInhibit
    readonly property string reason: holding ? holdReason : ""

    function toggleManual() {
        settingsStore.idleStayAwake = !manual;
        // User intent applies at once, also when it lets go.
        if (!wantHold) { holdOff.stop(); holding = false; }
    }

    // The hold starts at once but lets go 2 s late, so a track skip or a
    // brief pause does not churn it.
    onWantHoldChanged: {
        if (wantHold) { holdOff.stop(); holding = true; }
        else holdOff.restart();
    }
    Timer { id: holdOff; interval: 2000; onTriggered: svc.holding = false }
    onHoldingChanged: holdProc.running = holding

    // The claude-activity.sh hooks call this through `qs ipc call claude active`.
    IpcHandler {
        target: "claude"
        function active(count: int): void { svc.claudeSessions = count; }
    }
    // Read the sessions already working when Quickshell starts, and drop ones
    // whose Stop hook never came (a crashed session) while any is counted.
    Process { id: pruneProc; command: ["bash", Paths.scripts + "/claude-activity.sh", "prune"] }
    Timer {
        running: svc.claudeSessions > 0
        interval: 60000
        repeat: true
        onTriggered: pruneProc.running = true
    }
    Component.onCompleted: {
        if (wantHold) holding = true;
        pruneProc.running = true;
    }

    Process {
        id: holdProc
        command: ["bash", Paths.scripts + "/idle-inhibit-hold.sh", "idle-service", svc.holdReason]
        // The holder only exits when killed or its bus connection fails; try again.
        onExited: if (svc.holding) holdRetry.restart()
    }
    Timer { id: holdRetry; interval: 5000; onTriggered: if (svc.holding) holdProc.running = true }
}
