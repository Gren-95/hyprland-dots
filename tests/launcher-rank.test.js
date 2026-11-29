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
