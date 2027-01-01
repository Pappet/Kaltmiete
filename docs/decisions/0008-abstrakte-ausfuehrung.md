# 0008 – Abstrakte Ausführung: Reisen und Abbruch

- **Status:** angenommen
- **Datum:** 2026-12-14
- **Phase:** 1 (M1, Aufgabe 1.8, Issue #11)
- **Ergänzt durch:** 0026 (Zugang zu Verkaufsräumen von Betrieben über das
  Kundenfenster, Weg hinaus nach Ladenschluss), 0021 (mehrere Schritte je Task),
  0024 (Warten, Schlangen, Unterbrechungen)

## Kontext

Die Aktionswahl (#10, Notiz 0007) startete nur Interaktionen im aktuellen
Raum. Für entfernte Ziele fehlten Reisen, Ankunft als Ereignis und ein
definierter Abbruch.

## Entscheidung

- **`CurrentTask`** ersetzt `ChosenTask`. Er enthält Schritt (in M1 immer 0),
  Phase (`Travelling` oder `Interacting`), Start, erwartetes Ende, geplante
  Wegzeit und gehört zum Zustands-Hash.
- **Reisen Kante für Kante:** Jede Ankunft ist eine Weckung. Erst dann wechselt
  `Location`. Die Kosten einer Kante sind die der günstigsten erlaubten Kante
  zwischen den beiden Orten; ihre Summe ist genau `Route::cost_ticks`.
  Bewertung und Ausführung nutzen dieselbe Routenfunktion
  (`PlaceIndex::route`), damit die geschätzte Ankunft der echten entspricht.
- **Zugang beim Betreten:** Sperren und Öffnungszeiten werden für den Ort, den
  der Agent betritt, zum Ankunftszeitpunkt geprüft. Kommt er nicht hinein,
  bleibt er am letzten erreichten Ort und routet ohne diesen Ort neu. Gibt es
  keinen Weg, bricht der Task mit „Ziel unerreichbar“ ab und der Agent wählt
  im Folgetick neu.
  *Nachtrag:* Seit Notiz 0026 (#51) gilt für Verkaufsräume von Betrieben ein
  Prädikat mit Kundenfenster: von außen betreten bis zum letzten Einlass,
  innerhalb der Einheit bewegen immer, Neues beginnen bis zum Ladenschluss.
  Die Wegsuche prüft jede Kante von ihrem Startort aus.
- **Am Ziel** startet die Interaktion direkt über den Vertrag, nicht über eine
  neue Bewertung, denn die Kandidaten stammen vom alten Ort. Scheitert der
  Start (Slot belegt, Bedingung verletzt), ist das ein Abbruch mit Grund.
- **Sperren** (`PlaceLocks`) gehören zum Zustand und fließen in Bewertung und
  Ausführung ein. Sonst würde ein Agent nach dem Abbruch dasselbe gesperrte
  Ziel erneut wählen. Einen Intent zum Auf- und Abschließen gibt es noch
  nicht; bis dahin setzen nur Tests Sperren.
- **`TaskEvents`** (Begonnen, Angekommen, Beendet, Abgebrochen mit Grund) ist
  ein Ringpuffer für Monitor und Report, außerhalb von Hash und Speicherstand,
  geleert über `SimWorld::drain_task_events`.
- **Planblock-Wechsel** unterbrechen weder Reise noch Interaktion
  (Unterbrechungen kommen später).

## Alternativen

- **Ein Ereignis pro Reise statt pro Kante:** Das ist einfacher, aber eine
  unterwegs verschlossene Tür ließe sich nicht am richtigen Ort erkennen.
- **Bei Ankunft neu bewerten:** Die Kandidaten wären vom Startort berechnet,
  und das gewählte Ziel könnte unbegründet wechseln.

## Folgen

- #12 ersetzt die Konfliktauflösung bei Ankunft („Slot belegt“) durch
  Reservierungen vor dem Losgehen (siehe 0009). „Slot belegt“ bei Ankunft
  bleibt nur als Sicherheitsnetz.
- Monitor (#16) und Report (#14) lesen `TaskEvents`.
- Öffnungszeiten von Durchgangsorten gelten beim Betreten. Ein Laden als
  Abkürzung wird nach Ladenschluss umgangen oder führt zum Abbruch.
- **Bekannte Einschränkung:** Die Bewertung routet nur mit statischem Zugang,
  Öffnungszeiten prüft sie nur am Ziel. Führt der einzige Weg durch einen
  geschlossenen Durchgangsort, wählt der Agent das Ziel, bricht nach einer
  Kante ab und wählt es erneut. Die Testviertel haben keine solche
  Topologie. Spätestens mit dem Mini-Viertel (1.2) prüfen; dann bekommt
  `PlaceIndex::route` die Zeit für Zwischenorte.
- Nach einem Umweg folgen erwartetes Ende und geplante Wegzeit dem neuen Weg.
  Ist die übernächste Kante gesperrt, wird ebenfalls ein Umweg gesucht.
- Jeder Ort, der auf einer Reise nicht betreten werden konnte, bleibt für den
  Rest dieser Reise gemieden (`CurrentTask::avoided`, im Hash). So pendelt ein
  Agent nicht zwischen zwei geschlossenen Durchgangsorten, sondern bricht nach
  endlich vielen Umwegen mit „Ziel unerreichbar“ ab. Öffnet ein gemiedener Ort
  während der Reise wieder, nutzt erst der nächste Task ihn.
- **LOD 0 (Notiz 0042):** Umweg und Abbruch laufen dort genauso. Ein Körper ohne
  Weg löst keinen Abbruch aus.
