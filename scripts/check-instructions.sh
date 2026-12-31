#!/usr/bin/env bash
# Rechnet die Simulation deutlich mehr als bisher? (Issue #262, Notiz 0072)
#
# Zählt die Instruktionen für einen Spieltag mit cachegrind und vergleicht sie mit dem Sollwert.
# Die Zahl schwankt nicht mit der Last der Maschine, hängt aber von der glibc ab: Der Sollwert
# gilt für den Runner der CI, lokal weicht sie um einige Prozent ab. Rot wird es nur bei mehr
# Arbeit als erlaubt; weniger ist ein Hinweis, den Sollwert zu senken.
#
# Aufruf: scripts/check-instructions.sh <Programm city_headless, Profil ci>
#
# Ist die Mehrarbeit gewollt: die gemeldete Zahl in scripts/instructions.txt eintragen und im
# Pull Request begründen. Die Zahl steht im Log der CI.
set -euo pipefail

LIMIT_PERCENT=10
cd "$(dirname "$0")/.."
binary=${1:?Aufruf: scripts/check-instructions.sh <Programm city_headless, Profil ci>}
target=$(grep -v '^#' scripts/instructions.txt)

log=$(mktemp)
trap 'rm -f "$log"' EXIT
# Ohne Cache-Simulation; das Profil je Funktion wird nicht gebraucht.
if ! result=$(valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null \
    --log-file="$log" "$binary" \
    --scenario scenarios/last_300.ron --copies 5 --days 1 --perf days 2>/dev/null); then
    echo "FEHLER: Der Lauf unter cachegrind ist gescheitert:"
    cat "$log"
    exit 1
fi
count=$(sed -nE 's/.*I +refs: +([0-9,]+).*/\1/p' "$log" | tr -d ,)
runs=$(sed -nE 's/.*"schedule_runs":([0-9]+).*/\1/p' <<<"$result")
if ! [[ $count =~ ^[0-9]+$ && $target =~ ^[0-9]+$ && $runs =~ ^[0-9]+$ ]]; then
    echo "FEHLER: Zahl nicht lesbar (Instruktionen „$count“, Sollwert „$target“, Schedule-Läufe „$runs“)"
    exit 1
fi

change=$(awk -v c="$count" -v t="$target" 'BEGIN { printf "%+.1f", (c / t - 1) * 100 }')
echo "Instruktionen: $count, Sollwert $target, Änderung $change %"
echo "Schedule-Läufe: $runs, je Lauf $((count / runs)) Instruktionen, $(getconf GNU_LIBC_VERSION)"

if ((count * 100 > target * (100 + LIMIT_PERCENT))); then
    echo "::error::Ein Spieltag rechnet $change % mehr als der Sollwert, erlaubt sind $LIMIT_PERCENT %." \
        "Gewollt? Dann $count in scripts/instructions.txt eintragen und im Pull Request begründen."
    exit 1
elif ((count * 100 < target * (100 - LIMIT_PERCENT))); then
    echo "::notice::Ein Spieltag rechnet $change % gegenüber dem Sollwert." \
        "Bitte $count in scripts/instructions.txt eintragen, sonst verdeckt die Luft den nächsten Rückfall."
fi
