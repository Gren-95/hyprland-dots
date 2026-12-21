// Unit tests for config/quickshell/IcsParse.js. Run: node --test tests/
const test = require("node:test");
const assert = require("node:assert");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");

// IcsParse.js is a QML JavaScript library: drop the ".pragma library" line
// and evaluate the rest into a sandbox.
function loadIcs() {
    const file = path.join(__dirname, "..", "config", "quickshell", "IcsParse.js");
    const src = fs.readFileSync(file, "utf8").replace(/^\.pragma library\s*$/m, "");
    const sandbox = { Date, Math, parseInt, isFinite, Number, Set, Object };
    vm.createContext(sandbox);
    vm.runInContext(src, sandbox);
    return sandbox;
}
const Ics = loadIcs();

function cal(...events) {
    return ["BEGIN:VCALENDAR", ...events.flat(), "END:VCALENDAR"].join("\r\n");
}

test("event title and description ignore nested VALARM", () => {
    const text = cal([
        "BEGIN:VEVENT", "DTSTART:20261120T090000Z", "DTEND:20261120T100000Z",
        "SUMMARY:Standup", "DESCRIPTION:Daily sync",
        "BEGIN:VALARM", "ACTION:EMAIL", "SUMMARY:Alarm notification",
        "DESCRIPTION:This is an event reminder", "END:VALARM",
        "LOCATION:Room 1", "END:VEVENT",
    ]);
    const evs = Ics.parseFeed(text, 0);
    assert.strictEqual(evs.length, 1);
    assert.strictEqual(evs[0].summary, "Standup");
    assert.strictEqual(evs[0].description, "Daily sync");
    assert.strictEqual(evs[0].location, "Room 1");
});

test("all-day event is marked all day", () => {
    const evs = Ics.parseFeed(cal(["BEGIN:VEVENT", "DTSTART;VALUE=DATE:20261120", "SUMMARY:Holiday", "END:VEVENT"]), 2);
    assert.strictEqual(evs[0].allDay, true);
    assert.strictEqual(evs[0].calIndex, 2);
});

const day = (y, m, d) => new Date(y, m - 1, d);
const starts = evs => evs.map(e => e.start.toISOString().slice(0, 10));
const FAR = new Date(2030, 0, 1).getTime();
const FROM = new Date(2026, 0, 1).getTime();

function recurring(lines) {
    return Ics.parseFeed(cal(["BEGIN:VEVENT", "UID:r1", "SUMMARY:Meet", ...lines, "END:VEVENT"]), 0);
}

test("weekly rule with COUNT expands to that many occurrences", () => {
    const evs = Ics.expandRecurrences(recurring(["DTSTART:20261102T090000", "DTEND:20261102T100000", "RRULE:FREQ=WEEKLY;COUNT=3"]), FROM, FAR);
    assert.deepStrictEqual(Array.from(evs).map(e => e.start.getDate()), [2, 9, 16]);
    assert.strictEqual(evs[1].end.getHours(), 10);
});

test("weekly BYDAY with UNTIL and EXDATE", () => {
    const evs = Ics.expandRecurrences(recurring([
        "DTSTART:20261102T090000", "RRULE:FREQ=WEEKLY;BYDAY=MO,WE;UNTIL=20261111T235959Z",
        "EXDATE:20261104T090000"]), FROM, FAR);
    assert.deepStrictEqual(Array.from(evs).map(e => e.start.getDate()), [2, 9, 11]);
});

test("monthly last Friday", () => {
    const evs = Ics.expandRecurrences(recurring(["DTSTART:20261127T120000", "RRULE:FREQ=MONTHLY;BYDAY=-1FR;COUNT=3"]), FROM, FAR);
    assert.deepStrictEqual(Array.from(evs).map(e => [e.start.getMonth() + 1, e.start.getDate()]), [[11, 27], [12, 25], [1, 29]]);
});

test("daily with interval stops at the window end", () => {
    const evs = Ics.expandRecurrences(recurring(["DTSTART:20261201T080000", "RRULE:FREQ=DAILY;INTERVAL=2"]), FROM, new Date(2026, 11, 7, 23).getTime());
    assert.deepStrictEqual(Array.from(evs).map(e => e.start.getDate()), [1, 3, 5, 7]);
});

test("yearly birthday all-day", () => {
    const evs = Ics.expandRecurrences(recurring(["DTSTART;VALUE=DATE:20000315", "RRULE:FREQ=YEARLY"]), FROM, FAR);
    assert.deepStrictEqual(Array.from(evs).map(e => e.start.getFullYear()), [2026, 2027, 2028, 2029]);
    assert.ok(evs.every(e => e.allDay && e.start.getMonth() === 2 && e.start.getDate() === 15));
});

test("a moved instance replaces its original occurrence", () => {
    const text = cal(
        ["BEGIN:VEVENT", "UID:m1", "SUMMARY:Sync", "DTSTART:20261102T090000", "RRULE:FREQ=WEEKLY;COUNT=3", "END:VEVENT"],
        ["BEGIN:VEVENT", "UID:m1", "SUMMARY:Sync (moved)", "RECURRENCE-ID:20261109T090000", "DTSTART:20261110T140000", "END:VEVENT"]);
    const evs = Ics.expandRecurrences(Ics.parseFeed(text, 0), FROM, FAR).sort((a, b) => a.start - b.start);
    assert.deepStrictEqual(Array.from(evs).map(e => [e.start.getDate(), e.summary]), [[2, "Sync"], [10, "Sync (moved)"], [16, "Sync"]]);
});

test("occurrences before the window are dropped", () => {
    const evs = Ics.expandRecurrences(recurring(["DTSTART:20200106T090000", "RRULE:FREQ=WEEKLY"]), new Date(2026, 10, 1).getTime(), new Date(2026, 10, 15).getTime());
    assert.ok(evs.length === 2 && evs.every(e => e.start.getMonth() === 10));
});

test("a cancelled event is skipped", () => {
    const text = cal(
        ["BEGIN:VEVENT", "UID:c1", "SUMMARY:Gone", "DTSTART:20261120T090000Z", "STATUS:CANCELLED", "END:VEVENT"],
        ["BEGIN:VEVENT", "UID:c2", "SUMMARY:Kept", "DTSTART:20261120T100000Z", "STATUS:CONFIRMED", "END:VEVENT"]);
    const evs = Ics.expandRecurrences(Ics.parseFeed(text, 0), FROM, FAR);
    assert.deepStrictEqual(Array.from(evs).map(e => e.summary), ["Kept"]);
});

test("a cancelled override hides its original occurrence and is not shown itself", () => {
    const text = cal(
        ["BEGIN:VEVENT", "UID:x1", "SUMMARY:Sync", "DTSTART:20261102T090000", "RRULE:FREQ=WEEKLY;COUNT=3", "END:VEVENT"],
        ["BEGIN:VEVENT", "UID:x1", "SUMMARY:Sync", "RECURRENCE-ID:20261109T090000", "DTSTART:20261109T090000", "STATUS:CANCELLED", "END:VEVENT"]);
    const evs = Ics.expandRecurrences(Ics.parseFeed(text, 0), FROM, FAR).sort((a, b) => a.start - b.start);
    assert.deepStrictEqual(Array.from(evs).map(e => e.start.getDate()), [2, 16]);
});

test("a time with TZID is read in that zone, not in local time", () => {
    const start = line => Ics.parseFeed(cal(["BEGIN:VEVENT", line, "END:VEVENT"]), 0)[0].start.toISOString();
    assert.strictEqual(start("DTSTART;TZID=America/New_York:20261120T090000"), "2026-11-20T14:00:00.000Z");
    assert.strictEqual(start("DTSTART;TZID=Europe/Berlin:20260701T090000"), "2026-07-01T07:00:00.000Z");
    assert.strictEqual(start('DTSTART;VALUE=DATE-TIME;TZID="Asia/Tokyo":20261120T090000'), "2026-11-20T00:00:00.000Z");
    // Right after the spring-forward change the zone is already on summer time.
    assert.strictEqual(start("DTSTART;TZID=America/New_York:20260308T030000"), "2026-03-08T07:00:00.000Z");
    assert.strictEqual(start("DTSTART;TZID=America/New_York:20261120T090000Z"), "2026-11-20T09:00:00.000Z");
});

test("an unknown TZID falls back to local time", () => {
    const [e] = Ics.parseFeed(cal(["BEGIN:VEVENT", "DTSTART;TZID=Nowhere/Land:20261120T090000", "END:VEVENT"]), 0);
    assert.strictEqual(e.start.getTime(), new Date(2026, 10, 20, 9).getTime());
});

test("EXDATE and RECURRENCE-ID with TZID line up with a TZID DTSTART", () => {
    const text = cal(
        ["BEGIN:VEVENT", "UID:z1", "SUMMARY:Call", "DTSTART;TZID=America/New_York:20261102T090000",
            "RRULE:FREQ=WEEKLY;COUNT=4", "EXDATE;TZID=America/New_York:20261116T090000", "END:VEVENT"],
        ["BEGIN:VEVENT", "UID:z1", "SUMMARY:Call (moved)", "RECURRENCE-ID;TZID=America/New_York:20261109T090000",
            "DTSTART;TZID=America/New_York:20261109T150000", "END:VEVENT"]);
    const evs = Ics.expandRecurrences(Ics.parseFeed(text, 0), FROM, FAR).sort((a, b) => a.start - b.start);
    assert.deepStrictEqual(Array.from(evs).map(e => [e.start.toISOString(), e.summary]), [
        ["2026-11-02T14:00:00.000Z", "Call"],
        ["2026-11-09T20:00:00.000Z", "Call (moved)"],
        ["2026-11-23T14:00:00.000Z", "Call"]]);
});

test("hourly rule expands on a fixed interval", () => {
    const evs = Ics.expandRecurrences(recurring(["DTSTART:20261201T080000Z", "RRULE:FREQ=HOURLY;INTERVAL=5;COUNT=4"]), FROM, FAR);
    assert.deepStrictEqual(Array.from(evs).map(e => e.start.toISOString()), [
        "2026-12-01T08:00:00.000Z", "2026-12-01T13:00:00.000Z", "2026-12-01T18:00:00.000Z", "2026-12-01T23:00:00.000Z"]);
});

test("an unsupported frequency still shows the event once", () => {
    const evs = Ics.expandRecurrences(recurring(["DTSTART:20261201T080000", "RRULE:FREQ=FORTNIGHTLY"]), FROM, FAR);
    assert.strictEqual(evs.length, 1);
    assert.strictEqual(evs[0].start.getTime(), new Date(2026, 11, 1, 8).getTime());
});

test("a daily event that began years ago still has current occurrences", () => {
    const evs = Ics.expandRecurrences(recurring(["DTSTART:20100101T090000", "RRULE:FREQ=DAILY"]),
        new Date(2026, 11, 1).getTime(), new Date(2026, 11, 3, 23).getTime());
    assert.deepStrictEqual(Array.from(evs).map(e => e.start.getDate()), [1, 2, 3]);
    assert.ok(evs.every(e => e.start.getHours() === 9));
});

test("starting the walk near the window keeps the rule's phase", () => {
    const rules = [
        "FREQ=DAILY;INTERVAL=3", "FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,FR", "FREQ=MONTHLY;INTERVAL=5;BYDAY=2TU",
        "FREQ=MONTHLY;BYMONTHDAY=-1", "FREQ=YEARLY;INTERVAL=2;BYMONTH=6,11", "FREQ=HOURLY;INTERVAL=7"];
    const from = new Date(2026, 10, 1).getTime(), to = new Date(2026, 11, 15).getTime();
    for (const rule of rules) {
        const evs = recurring(["DTSTART:20240615T093000", "DTEND:20240615T103000", "RRULE:" + rule]);
        // from = 0 walks from DTSTART, so it is the reference for the same window.
        const reference = Array.from(Ics.expandRecurrences(evs, 0, to)).map(e => e.start.getTime())
            .filter(t => t + 3600000 >= from);
        const windowed = Array.from(Ics.expandRecurrences(evs, from, to)).map(e => e.start.getTime());
        assert.ok(reference.length > 0, rule);
        assert.deepStrictEqual(windowed, reference, rule);
    }
});

test("COUNT still counts from DTSTART when the window starts later", () => {
    const evs = Ics.expandRecurrences(recurring(["DTSTART:20261101T090000", "RRULE:FREQ=DAILY;COUNT=10"]), new Date(2026, 10, 8).getTime(), FAR);
    assert.deepStrictEqual(Array.from(evs).map(e => e.start.getDate()), [8, 9, 10]);
});

test("a date-only UNTIL includes that whole day", () => {
    const timed = Ics.expandRecurrences(recurring(["DTSTART:20261102T090000", "RRULE:FREQ=DAILY;UNTIL=20261105"]), FROM, FAR);
    assert.deepStrictEqual(Array.from(timed).map(e => e.start.getDate()), [2, 3, 4, 5]);
    const allDay = Ics.expandRecurrences(recurring(["DTSTART;VALUE=DATE:20261102", "RRULE:FREQ=DAILY;UNTIL=20261104"]), FROM, FAR);
    assert.deepStrictEqual(Array.from(allDay).map(e => e.start.getDate()), [2, 3, 4]);
});

test("a month without the day does not end a monthly rule", () => {
    const evs = Ics.expandRecurrences(recurring(["DTSTART:20260131T090000", "RRULE:FREQ=MONTHLY;COUNT=4"]), FROM, FAR);
    assert.deepStrictEqual(Array.from(evs).map(e => [e.start.getMonth() + 1, e.start.getDate()]), [[1, 31], [3, 31], [5, 31], [7, 31]]);
});

test("multi-day all-day event covers every day, end exclusive", () => {
    const [e] = Ics.parseFeed(cal(["BEGIN:VEVENT", "DTSTART;VALUE=DATE:20261120", "DTEND;VALUE=DATE:20261123", "SUMMARY:Trip", "END:VEVENT"]), 0);
    assert.deepStrictEqual([19, 20, 21, 22, 23].map(d => Ics.occursOn(e, day(2026, 11, d))), [false, true, true, true, false]);
});

test("timed event ending at midnight stays on its own day", () => {
    const [e] = Ics.parseFeed(cal(["BEGIN:VEVENT", "DTSTART:20261120T220000", "DTEND:20261121T000000", "END:VEVENT"]), 0);
    assert.strictEqual(Ics.occursOn(e, day(2026, 11, 20)), true);
    assert.strictEqual(Ics.occursOn(e, day(2026, 11, 21)), false);
});

test("all-day event without DTEND lasts one day", () => {
    const [e] = Ics.parseFeed(cal(["BEGIN:VEVENT", "DTSTART;VALUE=DATE:20261120", "END:VEVENT"]), 0);
    assert.strictEqual(Ics.occursOn(e, day(2026, 11, 20)), true);
    assert.strictEqual(Ics.occursOn(e, day(2026, 11, 21)), false);
});

test("feed list reads urls, colours and names, skipping feeds that are off", () => {
    const text = "# work\nhttps://a.example/x.ics #color=teal #name=Work and study\n#off https://b.example/y.ics #name=Old\n\nhttps://c.example/z.ics\n";
    const feeds = Ics.parseFeedList(text);
    assert.strictEqual(feeds.length, 2);
    assert.deepStrictEqual(JSON.parse(JSON.stringify(feeds[0])), { url: "https://a.example/x.ics", color: "teal", name: "Work and study" });
    assert.deepStrictEqual(JSON.parse(JSON.stringify(feeds[1])), { url: "https://c.example/z.ics", color: "", name: "" });
    assert.strictEqual(Ics.parseFeedList("").length, 0);
});
