.pragma library
// Ranking of the launcher's apps for a search (Spotlight.qml). Plain
// JavaScript with no QML types, so tests/launcher-rank.test.js can run it
// under node.
//
// An app ({name, genericName, comment, keywords, command}) is ranked by the
// best place the search is found, best first:
//   0  the whole name, the program it runs, or one of its keywords
//      ("code" runs Visual Studio Code: /usr/share/code/code)
//   1  the start of its name
//   2  the start of a word in its name, of its program or of a keyword
//   3  inside its name ("code" in "Gcode Viewer")
//   4  only in its generic name, comment or keywords
// Apps of one rank keep alphabetical order.

const EXACT = 0;
const NAME_START = 1;
const WORD_START = 2;
const IN_NAME = 3;
const ELSEWHERE = 4;

// Lower-case words of `text`, split at spaces and punctuation.
function words(text) {
    return String(text || "").toLowerCase().split(/[\s\-_.,:;()\/+&'"]+/).filter(w => w.length > 0);
}

// The program an app runs: the last part of its command's first word
// ("/usr/share/code/code %F" runs "code").
function program(app) {
    const command = app.command;
    const first = command && command.length > 0 ? String(command[0]) : "";
    return first.split("/").pop().toLowerCase();
}

function keywords(app) {
    const list = app.keywords;
    const out = [];
    if (!list) return out;
    for (let i = 0; i < list.length; i++) out.push(String(list[i]).toLowerCase());
    return out;
}

// The rank of `app` for the search `query`, or -1 when it does not match.
function rank(app, query) {
    const q = String(query || "").trim().toLowerCase();
    if (!q) return EXACT;
    const name = String(app.name || "").toLowerCase();
    const prog = program(app);
    const keys = keywords(app);
    if (name === q || prog === q || keys.indexOf(q) >= 0) return EXACT;
    if (name.startsWith(q)) return NAME_START;
    if (words(name).some(w => w.startsWith(q)) || (prog && prog.startsWith(q)) || keys.some(k => k.startsWith(q)))
        return WORD_START;
    if (name.includes(q)) return IN_NAME;
    const elsewhere = [app.genericName, app.comment].concat(keys).map(t => String(t || "").toLowerCase());
    if (elsewhere.some(t => t.includes(q))) return ELSEWHERE;
    return -1;
}

// The apps that match `query`, best first; every app by name when empty.
function sorted(apps, query) {
    const ranked = [];
    for (let i = 0; i < apps.length; i++) {
        const r = rank(apps[i], query);
        if (r >= 0) ranked.push({ app: apps[i], rank: r });
    }
    ranked.sort((a, b) => a.rank - b.rank || String(a.app.name || "").localeCompare(String(b.app.name || "")));
    return ranked.map(r => r.app);
}
