pragma Singleton
import QtQuick
import Quickshell
import Quickshell.Io

// Firmware power modes power-profiles-daemon leaves out. The kernel's
// platform_profile offers a list (Dell: cool quiet balanced performance);
// power-profiles-daemon uses three of them, its power-saver being
// low-power, else quiet. Cool, and quiet when power-saver is low-power, are
// `extras` here: PowerModule offers them beside the three profiles. Writing
// platform_profile needs root, so `set` asks for the password (pkexec).
// power-profiles-daemon does not notice an extra mode as a change of its
// own, so `leaveTo` steps through another profile when the one picked is
// the one it already thinks is on.
Singleton {
    id: fp

    property var choices: []
    // platform_profile now.
    property string current: ""

    readonly property string saverChoice: choices.indexOf("low-power") >= 0 ? "low-power" : "quiet"
    readonly property var extras: ["quiet", "cool"].filter(c => choices.indexOf(c) >= 0 && c !== saverChoice)
    readonly property bool extraActive: extras.indexOf(current) >= 0

    function set(mode) {
        if (extras.indexOf(mode) < 0) return;
        Quickshell.execDetached(["sh", "-c",
            "printf %s \"$1\" | pkexec tee /sys/firmware/acpi/platform_profile >/dev/null", "sh", mode]);
    }

    // Back to a power-profiles-daemon profile ("performance", "balanced",
    // "power-saver") from an extra mode. `same` is whether the daemon
    // already reports that profile: setting it again would change nothing.
    function leaveTo(profile, same) {
        const other = profile === "balanced" ? "performance" : "balanced";
        Quickshell.execDetached(same
            ? ["sh", "-c", "powerprofilesctl set \"$1\" && powerprofilesctl set \"$2\"", "sh", other, profile]
            : ["powerprofilesctl", "set", profile]);
    }

    FileView {
        path: "/sys/firmware/acpi/platform_profile_choices"
        printErrors: false
        onLoaded: fp.choices = text().trim().split(/\s+/).filter(c => c !== "")
    }
    FileView {
        id: now
        path: "/sys/firmware/acpi/platform_profile"
        printErrors: false
        watchChanges: true
        onFileChanged: reload()
        onLoaded: fp.current = text().trim()
    }
}
