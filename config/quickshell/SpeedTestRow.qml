// The speed test of the network flyout: its two footer buttons and its
// state. "Speed test" runs `speedtest-cli --simple`; `statusText` is
// "Testing…" meanwhile, then the last result ("↓ 123 Mbit/s  ↑ 23 Mbit/s
// · 12 ms  · just now") until the next run, also while the flyout is
// closed; closing the flyout does not stop a run. "speedtest.net" opens the
// site in the browser; without speedtest-cli only that button is shown.
import QtQuick
import QtQuick.Layouts
import Quickshell
import Quickshell.Io

RowLayout {
    id: st
    // Keyboard highlight, set by the flyout: "run", "web" or "".
    property string highlight: ""
    signal hovered(string key)

    property bool installed: false
    property bool running: false
    // The last result: { ping, down, up } (numbers, any may be missing) and
    // when it was taken, or failed: true.
    property var result: null
    property real resultAt: 0
    property real now: Date.now()

    function run() {
        if (!installed || running) return;
        running = true;
        // Cmd waits for the output to be read and also ends a run that could
        // not start (speedtest-cli removed since the check).
        Cmd.run(["speedtest-cli", "--simple"], (ok, out) => {
            const parsed = st.parse(out);
            const any = parsed.ping !== undefined || parsed.down !== undefined || parsed.up !== undefined;
            st.result = ok && any ? parsed : { failed: true };
            st.resultAt = Date.now();
            st.now = st.resultAt;
            st.running = false;
            if (!ok) check.running = true;
        });
    }
    function openWeb() {
        Quickshell.execDetached(["xdg-open", "https://www.speedtest.net"]);
    }
    // "Ping: 12.345 ms" / "Download: 123.45 Mbit/s" / "Upload: 23.45 Mbit/s"
    function parse(text) {
        const out = {};
        for (const line of text.split("\n")) {
            const m = /^(Ping|Download|Upload):\s*([0-9.]+)/.exec(line.trim());
            if (m) out[{ Ping: "ping", Download: "down", Upload: "up" }[m[1]]] = parseFloat(m[2]);
        }
        return out;
    }
    readonly property bool failed: !running && !!result && !!result.failed
    readonly property string statusText: running ? "Testing…" : resultText()
    function resultText() {
        if (!result) return "";
        if (result.failed) return "Speed test failed";
        const speeds = [];
        if (result.down !== undefined) speeds.push("↓ " + Math.round(result.down) + " Mbit/s");
        if (result.up !== undefined) speeds.push("↑ " + Math.round(result.up) + " Mbit/s");
        const parts = speeds.length > 0 ? [speeds.join("  ")] : [];
        if (result.ping !== undefined) parts.push(Math.round(result.ping) + " ms");
        parts.push(now - resultAt < 60000 ? "just now" : Qt.formatTime(new Date(resultAt), "HH:mm"));
        return parts.join("  · ");
    }

    Process {
        id: check
        running: true
        command: ["sh", "-c", "command -v speedtest-cli"]
        onExited: (code) => st.installed = code === 0
    }
    // Moves "just now" on to the time of the test.
    Timer {
        interval: 30000
        repeat: true
        running: st.result !== null
        onTriggered: st.now = Date.now()
    }

    spacing: Theme.spacing.md

    component FooterButton: Rectangle {
        id: fb
        property string label: ""
        property bool highlighted: false
        property bool enabledNow: true
        signal clicked()
        signal entered()
        implicitWidth: fbText.implicitWidth + 24
        implicitHeight: 30
        radius: 8 * Theme.radiusScale
        color: fbMa.containsMouse && enabledNow ? Theme.bgActive : Theme.bgInset
        border.color: highlighted ? Theme.fg : Theme.border
        border.width: highlighted ? 2 : 1
        Text {
            id: fbText
            anchors.centerIn: parent
            text: fb.label
            textFormat: Text.PlainText
            color: fb.enabledNow ? Theme.fgMuted : Theme.disabled
            font.family: Theme.font
            font.pixelSize: Theme.fontSize.sm
        }
        MouseArea {
            id: fbMa
            anchors.fill: parent
            hoverEnabled: true
            cursorShape: fb.enabledNow ? Qt.PointingHandCursor : Qt.ArrowCursor
            onClicked: if (fb.enabledNow) fb.clicked()
            onContainsMouseChanged: if (containsMouse) fb.entered()
        }
    }

    FooterButton {
        visible: st.installed
        label: "Speed test"
        enabledNow: !st.running
        highlighted: st.highlight === "run"
        onClicked: st.run()
        onEntered: st.hovered("run")
    }
    FooterButton {
        label: "speedtest.net"
        highlighted: st.highlight === "web"
        onClicked: st.openWeb()
        onEntered: st.hovered("web")
    }
}
