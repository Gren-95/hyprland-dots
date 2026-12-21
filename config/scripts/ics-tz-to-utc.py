#!/usr/bin/env python3
"""Rewrite ICS date-times that name a time zone (TZID=...) as UTC.

Reads ICS text on stdin and writes it to stdout with every DTSTART, DTEND,
DUE, EXDATE, RDATE and RECURRENCE-ID value that carries a TZID parameter
converted to UTC ("...Z") and the TZID dropped. Everything else, including
the feed boundary lines IcsCalendar.qml puts between feeds, passes through.

Quickshell's JavaScript engine has no Intl, so IcsParse.js cannot apply a
TZID itself; it reads a bare date-time as local time. Doing the conversion
here, with the system time zone database, makes those events land at the
right hour. A TZID the database does not know (for example a Windows zone
name) is left as it was.
"""

import re
import sys
from datetime import datetime, timezone
from zoneinfo import ZoneInfo, ZoneInfoNotFoundError

DATE_PROPERTIES = ("DTSTART", "DTEND", "DUE", "EXDATE", "RDATE", "RECURRENCE-ID")
PROPERTY_LINE = re.compile(r"^(?P<name>[A-Za-z-]+)(?P<params>(?:;[^:]*)?):(?P<value>.*)$")
LOCAL_DATE_TIME = re.compile(r"^\d{8}T\d{6}$")


def unfold(text):
    """Join folded continuation lines (a line break followed by a space or tab)."""
    return re.sub(r"\r?\n[ \t]", "", text)


def split_params(params):
    return [p for p in params.split(";") if p]


def zone_of(params):
    for param in params:
        key, _, value = param.partition("=")
        if key.upper() == "TZID":
            try:
                return ZoneInfo(value.strip('"'))
            except (ZoneInfoNotFoundError, ValueError):
                return None
    return None


def to_utc(value, zone):
    if not LOCAL_DATE_TIME.match(value):
        return value
    local = datetime.strptime(value, "%Y%m%dT%H%M%S").replace(tzinfo=zone)
    return local.astimezone(timezone.utc).strftime("%Y%m%dT%H%M%SZ")


def convert_line(line):
    match = PROPERTY_LINE.match(line)
    if not match or match["name"].upper() not in DATE_PROPERTIES:
        return line
    params = split_params(match["params"])
    if any(p.upper() == "VALUE=DATE" for p in params):
        return line
    zone = zone_of(params)
    if zone is None:
        return line
    values = ",".join(to_utc(v, zone) for v in match["value"].split(","))
    kept = [p for p in params if not p.upper().startswith("TZID=")]
    return match["name"] + "".join(";" + p for p in kept) + ":" + values


def main():
    text = unfold(sys.stdin.read())
    lines = text.split("\n")
    sys.stdout.write("\n".join(convert_line(line.rstrip("\r")) for line in lines))


if __name__ == "__main__":
    main()
