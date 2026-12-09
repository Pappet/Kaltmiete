# 0005 – Grafikstil im MVP: Graubox

- **Status:** angenommen
- **Datum:** 2026-12-09
- **Phase:** 0

## Kontext

Die offene Entscheidung „Grafikstil“ empfiehlt einen stilisierten Look mit
Material-Parametern für Verfall. Content-Aufwand ist eines der größten Risiken.
Das MVP (Entscheidung 0003) soll den Spieler-Loop prüfen, nicht die Grafik.

## Entscheidung

- Gebäude werden im MVP als Graubox aus den RON-Grundrissen erzeugt (Wände, Böden,
  Türöffnungen, Treppen, Rastermaß 0,5 m). Möbel und Smart Objects sind einfache
  Grundkörper mit Beschriftung; NPCs sind Kapseln.
- Die Blender-Pipeline (`city_import`) und der endgültige Grafikstil werden nach
  dem MVP entschieden; die Empfehlung „stilisiert“ aus dem Projektplan bleibt
  der Ausgangspunkt.

## Alternativen

- **Blender-Gebäude ab M3:** realistischer Eindruck, aber Content-Arbeit vor der
  Frage, ob der Loop trägt.
- **CC0-Assets ohne eigenen Stil:** uneinheitlich, erzeugt Nacharbeit.

## Folgen

- Grundrisse in RON sind die einzige Quelle für Geometrie im MVP; später erzeugt
  `city_import` dieselben Daten aus Blender.
- Spielgefühl-Tests im MVP bewerten Mechanik und Tempo, nicht Atmosphäre.
