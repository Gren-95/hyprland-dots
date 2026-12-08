// Automatic keyboard backlight from the ambient light sensor (Displays in
// the settings app: auto-kbd-backlight). The light comes from
// autoBrightness, which runs monitor-sensor. The backlight turns on below a
// threshold and off above it, with a margin on each side so it does not
// flicker at the edge. Light sensors differ in calibration, so the threshold
// is learned: switching it on puts the threshold on the far side of the
// light of that moment, so the backlight stays as it is; turning it on or
// off by hand moves the threshold past the light of that moment, so the
// change holds until the light changes clearly. The level used when on is
// the last one set by hand. Switching it off forgets both.
//
// Nothing is written or learned while the user is idle (the idle dim turns
// the backlight off then) and for a moment after, nor right after a suspend.
// Instantiated once in shell.qml as autoKbdBacklight; Osd asks `writing`.
import QtQuick
import Quickshell
import Quickshell.Io
import Quickshell.Wayland

Scope {
    id: kb

    readonly property bool wanted: settingsStore.autoKbdBacklight && Backlight.kbDev !== ""
    property bool writing: false

    // Margin around the threshold, in tenfold steps of light.
    readonly property real margin: 0.15
    readonly property real lux: autoBrightness.lux

    // { t: threshold as log10(lux + 1), level: brightness when on }, or null.
    property var learned: null
    property bool loaded: false
    property int max: 0
    property int raw: -1                // last brightness seen in sysfs
    property real graceUntil: 0
    property real lastTick: 0

    function lightX(l) { return Math.log(Math.max(l, 0) + 1) / Math.LN10; }

    // The user's backlight `level` at light x: the threshold goes past x
    // by twice the margin, on the side that keeps this state.
    function learn(x, level) {
        const on = level > 0;
        const keep = kb.learned ? kb.learned.level : kb.max;
        kb.learned = { t: on ? x + 2 * kb.margin : x - 2 * kb.margin, level: on ? level : keep };
        store.setText(JSON.stringify(kb.learned));
    }

    function anchor() {
        if (!kb.wanted || !kb.loaded || kb.learned !== null) return;
        if (kb.lux < 0 || kb.raw < 0 || kb.max <= 0) return;
        kb.learn(kb.lightX(kb.lux), kb.raw > 0 ? kb.raw : 0);
    }

    function forget() {
        kb.learned = null;
        store.setText("null");
    }

    onWantedChanged: {
        if (!wanted && loaded) forget();
        if (wanted) anchor();
    }
    onLuxChanged: anchor()
    onRawChanged: anchor()
    onMaxChanged: anchor()
    onLoadedChanged: anchor()

    FileView {
        id: store
        path: Quickshell.statePath("kbd-backlight.json")
        atomicWrites: true
        printErrors: false
        onLoaded: {
            try {
                const l = JSON.parse(text());
                kb.learned = l && isFinite(l.t) && isFinite(l.level) ? l : null;
            } catch (e) {
                kb.learned = null;
            }
            kb.loaded = true;
        }
        onLoadFailed: {
            kb.learned = null;
            kb.loaded = true;
        }
    }

    IdleMonitor {
        id: idle
        enabled: kb.wanted
        timeout: 10
        respectInhibitors: true
        onIsIdleChanged: if (!isIdle) kb.graceUntil = Date.now() + 3000
    }

    FileView {
        path: Backlight.kbDev ? "/sys/class/leds/" + Backlight.kbDev + "/max_brightness" : ""
        onLoaded: kb.max = parseInt(text()) || 0
    }
    FileView {
        id: level
        path: kb.wanted ? "/sys/class/leds/" + Backlight.kbDev + "/brightness" : ""
        watchChanges: true
        onFileChanged: reload()
        onLoaded: {
            const r = parseInt(text());
            if (!isFinite(r) || r < 0 || r === kb.raw) return;
            const seen = kb.raw >= 0;
            kb.raw = r;
            // A change by hand (keys, the power popup): the user's state for
            // this light.
            if (seen && !kb.writing && !idle.isIdle && Date.now() >= kb.graceUntil
                    && kb.lux >= 0 && kb.learned !== null)
                kb.learn(kb.lightX(kb.lux), r);
        }
    }

    Timer {
        interval: 3000
        repeat: true
        running: kb.wanted
        onTriggered: {
            const now = Date.now();
            if (kb.lastTick > 0 && now - kb.lastTick > 3 * interval) kb.graceUntil = now + 4000;
            kb.lastTick = now;
            // The keyboard's own key (Fn+F10) changes the light in the
            // firmware without a change event on brightness: read it here.
            level.reload();
            if (kb.learned === null || kb.lux < 0 || kb.raw < 0 || idle.isIdle || now < kb.graceUntil || kb.writing) return;
            const x = kb.lightX(kb.lux);
            const want = x < kb.learned.t - kb.margin ? kb.learned.level
                : x > kb.learned.t + kb.margin ? 0 : kb.raw;
            if (want === kb.raw) return;
            kb.writing = true;
            Quickshell.execDetached(["brightnessctl", "-q", "--device=" + Backlight.kbDev, "set", String(want)]);
            settle.restart();
        }
    }
    Timer {
        id: settle
        interval: 700
        onTriggered: kb.writing = false
    }
}
