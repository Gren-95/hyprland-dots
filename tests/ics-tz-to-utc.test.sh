#!/bin/bash
# Tests config/scripts/ics-tz-to-utc.py. Run: bash tests/ics-tz-to-utc.test.sh
set -u

REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SCRIPT="$REPO/config/scripts/ics-tz-to-utc.py"
failures=0

convert() { printf '%b' "$1" | python3 "$SCRIPT"; }

check() {
    local name=$1 expected=$2 actual=$3
    if [[ $actual == "$expected" ]]; then
        echo "ok   $name"
    else
        echo "FAIL $name: expected '$expected', got '$actual'"
        failures=$((failures + 1))
    fi
}

check "a TZID time becomes UTC" "DTSTART:20260105T150000Z" \
    "$(convert 'DTSTART;TZID=America/New_York:20260105T100000')"
check "summer time uses the summer offset" "DTEND:20260705T140000Z" \
    "$(convert 'DTEND;TZID=America/New_York:20260705T100000')"
check "every EXDATE value is converted" "EXDATE:20260105T150000Z,20260112T150000Z" \
    "$(convert 'EXDATE;TZID=America/New_York:20260105T100000,20260112T100000')"
check "other parameters are kept" "RECURRENCE-ID;RANGE=THISANDFUTURE:20261221T010000Z" \
    "$(convert 'RECURRENCE-ID;TZID=Asia/Tokyo;RANGE=THISANDFUTURE:20261221T100000')"
check "an all-day date is left alone" "DTSTART;VALUE=DATE;TZID=Europe/Berlin:20260105" \
    "$(convert 'DTSTART;VALUE=DATE;TZID=Europe/Berlin:20260105')"
check "an unknown zone is left alone" "DTSTART;TZID=W. Europe Standard Time:20260105T100000" \
    "$(convert 'DTSTART;TZID=W. Europe Standard Time:20260105T100000')"
check "a UTC time is left alone" "DTSTART:20260105T100000Z" \
    "$(convert 'DTSTART:20260105T100000Z')"
check "a folded line is joined and converted" "DTSTART:20260105T090000Z" \
    "$(convert 'DTSTART;TZID=Europe/Ber\r\n lin:20260105T100000')"
check "other lines pass through" "SUMMARY;TZID=x:Meeting\n--boundary--" \
    "$(convert 'SUMMARY;TZID=x:Meeting\n--boundary--' | sed -z 's/\n/\\n/g')"

if [[ $failures -ne 0 ]]; then
    echo "$failures failed"
    exit 1
fi
echo "all passed"
