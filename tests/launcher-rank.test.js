// Unit tests for config/quickshell/LauncherRank.js. Run: node --test tests/
const test = require("node:test");
const assert = require("node:assert");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");

// LauncherRank.js is a QML JavaScript library: drop the ".pragma library"
// line and evaluate the rest into a sandbox.
function load() {
    const file = path.join(__dirname, "..", "config", "quickshell", "LauncherRank.js");
    const src = fs.readFileSync(file, "utf8").replace(/^\.pragma library\s*$/m, "");
    const sandbox = { String };
    vm.createContext(sandbox);
    vm.runInContext(src, sandbox);
    return sandbox;
}
const Rank = load();

const vscode = {
    name: "Visual Studio Code",
    genericName: "Text Editor",
    comment: "Code Editing. Redefined.",
    keywords: ["vscode"],
    command: ["/usr/share/code/code", "%F"],
};
const gcode = {
    name: "Gcode Viewer",
    genericName: "Gcode Viewer",
    comment: "View 3D printer G-code toolpaths",
    keywords: ["gcode", "3d printing", "toolpath"],
    command: ["/usr/local/bin/gcode-viewer", "%f"],
};
const codeblocks = { name: "Code::Blocks", command: ["codeblocks"] };
const kate = { name: "Kate", genericName: "Text Editor", comment: "Edit code", command: ["kate"] };

const names = list => Array.from(list, a => a.name);

test("the program an app runs beats a name with the text inside a word", () => {
    assert.deepStrictEqual(names(Rank.sorted([gcode, vscode], "code")), ["Visual Studio Code", "Gcode Viewer"]);
});

test("ranks exact, name start, word start, inside, elsewhere", () => {
    assert.strictEqual(Rank.rank(vscode, "code"), 0);
    assert.strictEqual(Rank.rank(vscode, "vscode"), 0);
    assert.strictEqual(Rank.rank(codeblocks, "code"), 1);
    assert.strictEqual(Rank.rank(vscode, "stud"), 2);
    assert.strictEqual(Rank.rank(gcode, "code"), 3);
    assert.strictEqual(Rank.rank(kate, "code"), 4);
    assert.strictEqual(Rank.rank(kate, "zzz"), -1);
    assert.deepStrictEqual(names(Rank.sorted([kate, gcode, codeblocks, vscode], "code")), [
        "Visual Studio Code",
        "Code::Blocks",
        "Gcode Viewer",
        "Kate",
    ]);
});

test("an empty search lists every app by name", () => {
    assert.deepStrictEqual(names(Rank.sorted([vscode, kate, gcode], "  ")), ["Gcode Viewer", "Kate", "Visual Studio Code"]);
});

test("apps without a command or keywords still rank", () => {
    assert.strictEqual(Rank.rank({ name: "Steam Game" }, "game"), 2);
    assert.strictEqual(Rank.rank({ name: "Files", command: [] }, "files"), 0);
});

// Entries as `settings index` prints them.
const defaultApps = { kind: "section", title: "Default apps", place: "Services", words: "browser terminal editor mail", args: ["-p", "services", "--section", "Default apps"] };
const services = { kind: "panel", title: "Services", place: "Settings", words: "background daemons startup", args: ["-p", "services"] };
const defaultCamera = { kind: "setting", title: "Default camera", place: "Camera · Cameras", words: "", args: ["-p", "camera", "--setting", "camera-default"] };
const barPanel = { kind: "panel", title: "Bar", place: "Settings", words: "panel top modules", args: ["-p", "bar"] };
const barHeight = { kind: "setting", title: "Height", place: "Bar · Bar", words: "", args: ["-p", "bar", "--setting", "bar-height"] };
const toastSound = { kind: "setting", title: "Sound", place: "Notifications · Toasts", words: "", args: ["-p", "notifications", "--setting", "notif-sounds"] };
const soundPanel = { kind: "panel", title: "Sound", place: "Settings", words: "audio volume speakers", args: ["-p", "sound"] };
const about = { kind: "panel", title: "About", place: "Settings", words: "system version default reset", args: ["-p", "about"] };
const settingsList = [about, services, defaultCamera, barPanel, barHeight, toastSound, soundPanel, defaultApps];
const titles = list => Array.from(list, e => e.title);

test("settings: typing default finds the Default apps section first", () => {
    // About has "default" among its keywords, but titles come first.
    assert.deepStrictEqual(titles(Rank.settingsSorted(settingsList, "default", 5)), ["Default apps", "Default camera", "About"]);
    assert.deepStrictEqual(titles(Rank.settingsSorted(settingsList, "browser", 5)), ["Default apps"]);
});

test("settings: ranks title, its start, a word, inside, words, panel keywords", () => {
    assert.strictEqual(Rank.settingRank(soundPanel, "sound"), 0);
    assert.strictEqual(Rank.settingRank(defaultApps, "def"), 1);
    assert.strictEqual(Rank.settingRank(defaultApps, "apps"), 2);
    assert.strictEqual(Rank.settingRank(defaultCamera, "ult cam"), 3);
    assert.strictEqual(Rank.settingRank(defaultApps, "term"), 4);
    assert.strictEqual(Rank.settingRank(services, "daemons"), 5);
    assert.strictEqual(Rank.settingRank(barHeight, "bar height"), 6);
    // Where it is alone does not find it.
    assert.strictEqual(Rank.settingRank(defaultApps, "services"), -1);
});

test("settings: several words find a setting by its title and place", () => {
    assert.deepStrictEqual(titles(Rank.settingsSorted(settingsList, "bar height", 5)), ["Height"]);
    assert.deepStrictEqual(titles(Rank.settingsSorted(settingsList, "height bar", 5)), ["Height"]);
    assert.deepStrictEqual(titles(Rank.settingsSorted(settingsList, "bar nonsense", 5)), []);
});

test("settings: a panel comes before a setting of the same name, and the list is capped", () => {
    assert.deepStrictEqual(titles(Rank.settingsSorted(settingsList, "sound", 5)), ["Sound", "Sound"]);
    assert.strictEqual(Rank.settingsSorted(settingsList, "sound", 5)[0].kind, "panel");
    assert.strictEqual(Rank.settingsSorted(settingsList, "s", 2).length, 2);
});

test("settings: an empty search lists none", () => {
    // The list comes from the sandbox, so compare its length, not the array.
    assert.strictEqual(Rank.settingsSorted(settingsList, " ", 5).length, 0);
});
