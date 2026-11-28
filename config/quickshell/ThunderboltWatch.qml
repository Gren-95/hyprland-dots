// Runs scripts/thunderbolt.sh watch, which notifies when a Thunderbolt
// device is plugged in that bolt does not allow on its own. The script
// exits 3 on a machine without a Thunderbolt controller or without bolt and
// is left at that; any other end (bolt restarted) starts it again.
// Instantiated once in shell.qml.
import QtQuick
import Quickshell
import Quickshell.Io

Scope {
    Process {
        id: watch
        running: true
        command: ["bash", Paths.scripts + "/thunderbolt.sh", "watch"]
        onExited: exitCode => { if (exitCode !== 3) again.start(); }
    }
    Timer {
        id: again
        interval: 10000
        onTriggered: watch.running = true
    }
}
