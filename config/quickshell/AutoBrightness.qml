// Automatic screen brightness from the ambient light sensor (Displays in the
// settings app: auto-brightness). iio-sensor-proxy's monitor-sensor reports
// the light. Light sensors differ a lot in how they are calibrated, so the
// brightness follows points learned from the user instead of a fixed curve:
// switching it on keeps the brightness of that moment as the first point,
// and each brightness change made by hand adds a point at the light of that
// moment. Between points the brightness is interpolated over the logarithm
// of the light; beyond them it rises `slope` points per tenfold light.
// Switching it off forgets the points.
//
// It writes nothing while the user is idle (the idle dim dims then) and for a
// moment after (the idle dim restores the brightness then), nor right after a
// suspend; changes in those moments are not learned either.
// Instantiated once in shell.qml as autoBrightness; Osd asks `writing` so
// these steps show no OSD. AutoKbdBacklight reads `lux` from here, so the
// sensor also runs while only that one is on.
import QtQuick
import Quickshell
import Quickshell.Io
import Quickshell.Wayland

Scope {
    id: root

    readonly property bool wanted: settingsStore.autoBrightness && Backlight.blDev !== ""
    readonly property bool sensorWanted: wanted || (settingsStore.autoKbdBacklight && Backlight.kbDev !== "")
    // A step of ours is being written, or was a moment ago.
    property bool writing: false

    // Brightness points per tenfold light, beyond the learned points.
    readonly property real slope: 24
    readonly property int minPct: 5
    // Smaller differences from the target are left alone, against flicker.
    readonly property int deadband: 3
    // How close (in tenfold steps of light) a new point replaces an old one.
    readonly property real merge: 0.25
    readonly property int maxPoints: 12

    property bool hasSensor: false
    property real lux: -1               // last reading, -1 before the first
    property var points: []             // [{x, b}] by x = log10(lux + 1), b = brightness %
    property bool pointsLoaded: false
    property int blMax: 0
    property int blRaw: -1              // last brightness seen in sysfs
    property real graceUntil: 0         // no writing or learning before this (ms)
    property real lastTick: 0

    function lightX(l) { return Math.log(Math.max(l, 0) + 1) / Math.LN10; }
    function pct(raw) { return root.blMax > 0 ? raw * 100 / root.blMax : -1; }
    function clampPct(b) { return Math.max(root.minPct, Math.min(100, b)); }

    // The learned brightness for light x.
    function target(x) {
        const p = root.points;
        if (p.length === 0) return -1;
        if (x <= p[0].x) return root.clampPct(p[0].b + root.slope * (x - p[0].x));
        const last = p[p.length - 1];
        if (x >= last.x) return root.clampPct(last.b + root.slope * (x - last.x));
        for (let i = 1; i < p.length; i++) {
            if (x <= p[i].x) {
                const a = p[i - 1], c = p[i];
                return root.clampPct(a.b + (c.b - a.b) * (x - a.x) / (c.x - a.x));
            }
        }
        return root.clampPct(last.b);
    }

    // A point at light x and brightness b replaces the points near it and
    // the ones it contradicts (more light with less brightness, or the
    // other way round), so the curve keeps rising.
    function learn(x, b) {
        const kept = root.points.filter(q => Math.abs(q.x - x) >= root.merge
            && !(q.x < x && q.b > b) && !(q.x > x && q.b < b));
        kept.push({ x: x, b: b });
        kept.sort((m, n) => m.x - n.x);
        while (kept.length > root.maxPoints) {
            // Drop the point closest to its neighbour, keeping the ends.
            let drop = 1, gap = Infinity;
            for (let i = 1; i < kept.length - 1; i++) {
                const g = kept[i + 1].x - kept[i - 1].x;
                if (g < gap) { gap = g; drop = i; }
            }
            kept.splice(drop, 1);
        }
        root.points = kept;
        store.setText(JSON.stringify(kept));
    }

    // The first point, when switched on: the brightness of the moment.
    function anchor() {
        if (!root.pointsLoaded || root.points.length > 0) return;
        if (root.lux < 0 || root.blRaw < 0 || root.blMax <= 0) return;
        root.learn(root.lightX(root.lux), root.pct(root.blRaw));
    }

    function forget() {
        root.points = [];
        store.setText("[]");
    }

    onWantedChanged: {
        if (!wanted && pointsLoaded) forget();
        if (wanted) anchor();
    }
    onLuxChanged: anchor()
    onBlRawChanged: anchor()
    onPointsLoadedChanged: anchor()

    FileView {
        id: store
        path: Quickshell.statePath("brightness-points.json")
        atomicWrites: true
        printErrors: false
        onLoaded: {
            try {
                const p = JSON.parse(text());
                root.points = Array.isArray(p) ? p.filter(q => isFinite(q.x) && isFinite(q.b)) : [];
            } catch (e) {
                root.points = [];
            }
            root.pointsLoaded = true;
        }
        onLoadFailed: {
            root.points = [];
            root.pointsLoaded = true;
        }
    }

    // monitor-sensor buffers its output on a pipe, hence stdbuf; LC_ALL=C
    // keeps the decimal point a point.
    Process {
        id: sensor
        running: root.sensorWanted
        command: ["env", "LC_ALL=C", "stdbuf", "-oL", "monitor-sensor", "--light"]
        stdout: SplitParser {
            onRead: line => {
                const has = line.match(/Has ambient light sensor \(value: ([0-9.]+)/);
                const changed = line.match(/Light changed: ([0-9.]+)/);
                if (has || changed) {
                    root.hasSensor = true;
                    root.lux = parseFloat((has || changed)[1]);
                } else if (line.indexOf("No ambient light sensor") !== -1) {
                    root.hasSensor = false;
                }
            }
        }
        // iio-sensor-proxy restarted, or monitor-sensor failed: try again.
        onExited: if (root.sensorWanted) restart.start()
    }
    Timer {
        id: restart
        interval: 5000
        onTriggered: if (root.sensorWanted && !sensor.running) sensor.running = true
    }

    IdleMonitor {
        id: idle
        enabled: root.wanted
        timeout: 10
        respectInhibitors: true
        onIsIdleChanged: if (!isIdle) root.graceUntil = Date.now() + 3000
    }

    FileView {
        path: Backlight.blDev ? "/sys/class/backlight/" + Backlight.blDev + "/max_brightness" : ""
        onLoaded: root.blMax = parseInt(text()) || 0
    }
    FileView {
        path: root.wanted ? "/sys/class/backlight/" + Backlight.blDev + "/brightness" : ""
        watchChanges: true
        onFileChanged: reload()
        onLoaded: {
            const raw = parseInt(text());
            if (!isFinite(raw) || raw < 0 || raw === root.blRaw) return;
            const seen = root.blRaw >= 0;
            root.blRaw = raw;
            // A change by hand: the user's brightness for this light.
            if (seen && !root.writing && !idle.isIdle && Date.now() >= root.graceUntil
                    && root.lux >= 0 && root.points.length > 0)
                root.learn(root.lightX(root.lux), root.pct(raw));
        }
    }

    Timer {
        interval: 3000
        repeat: true
        running: root.wanted
        onTriggered: {
            const now = Date.now();
            // A long gap means the machine slept: dots-sessiond restores
            // the brightness in a moment (its after-sleep step).
            if (root.lastTick > 0 && now - root.lastTick > 3 * interval) root.graceUntil = now + 4000;
            root.lastTick = now;
            if (!root.hasSensor || root.lux < 0 || idle.isIdle || now < root.graceUntil || root.writing) return;
            const want = Math.round(root.target(root.lightX(root.lux)));
            const have = root.pct(root.blRaw);
            if (want < 0 || have < 0 || Math.abs(want - have) < root.deadband) return;
            ramp.from = have;
            ramp.to = want;
            ramp.step = 0;
            root.writing = true;
            ramp.start();
        }
    }

    // A change in a few small steps, so it is not a jump.
    Timer {
        id: ramp
        property real from: 0
        property real to: 0
        property int step: 0
        readonly property int steps: 8
        interval: 90
        repeat: true
        onTriggered: {
            step += 1;
            const value = Math.round(from + (to - from) * step / steps);
            Quickshell.execDetached(["brightnessctl", "-q", "set", value + "%"]);
            if (step >= steps) {
                stop();
                settle.restart();
            }
        }
    }
    // The last step's sysfs change arrives after brightnessctl ends.
    Timer {
        id: settle
        interval: 700
        onTriggered: root.writing = false
    }
}
