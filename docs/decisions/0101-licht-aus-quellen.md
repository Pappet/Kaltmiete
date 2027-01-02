# 0101 – Licht aus Quellen: ein Lichtfeld statt einer Helligkeit je Raum

- **Status:** vorgeschlagen; gebaut ist die Messprobe (Schritt 1, nur mit `--lichtfeld`), die Messung steht aus
- **Datum:** 2027-01-01
- **Phase:** 5 (Wunsch von Peter)
- **Ersetzt später:** die Lichttextur aus 0044 und die Lampenzeilen aus 0085
- **Bezug:** 0068 (Lichtschalter), 0069 (Schichtmaterial), 0087 (Tram)

## Kontext

**Wunsch (Peter, 2027-01-01):** Licht soll von Quellen ausgehen und dadurch beleuchten. Laternen,
Schilder, Fernseher, Backofen und Tram sollen wirklich leuchten. Im Treppenhaus sieht man heute
eine harte Grenze zwischen hellem und dunklem Stockwerk. Die Sonne und ihr Glanz auf Nässe bleiben.
Die Bildrate darf nicht leiden.

**Woran es liegt:** Licht ist heute eine Zahl je Raum und Blickrichtung (`daylight::texel`). Eine Lampe
hat keinen Ort. Jedes Stockwerk eines Treppenhauses ist ein eigener Raum, also springt die Helligkeit
genau an der Decke, wenn nur das Erdgeschoss Licht hat auf das 6,9-Fache. Draußen gibt es nur einen
Wert für alles. Laternen, Schilder und die Glut im Ofen sind helle Flächen, die nichts beleuchten; der
Bildschirm des Fernsehers ist nicht einmal hell.

**Spielraum:** Ziel sind 55 FPS im 1-%-Tief, also 18,2 ms je Bild, auf der Radeon 890M in 2880 × 1800. `main`
verfehlt das im Treppenhaus (49,2, PR #343). Mit PR #282 sind es dort 61,6, am knappsten ist die
Übersicht bei „Max“ mit 59,2. **Frei sind dann rund 1,3 ms.**

## Entscheidung

### 1. Ein Lichtfeld: Licht je Ort statt je Raum

Jeder Raum bekommt ein Gitter aus Messpunkten, innen alle 0,25 m, draußen alle 0,5 m. Jeder Punkt
speichert, wie viel Licht aus sechs Richtungen ankommt. Alle Gitter liegen in einer 3D-Textur, der
Shader liest sie mit drei weich gefilterten Zugriffen.

- **Was jede Lampe wohin wirft, steht vorab fest.** Strahlen laufen gegen die echten Wände, Treppen und
  Möbel, dazu zwei Abpraller. Schatten, Lichtkegel und Licht um die Ecke kosten im Spiel nichts mehr.
- **Gespeichert wird je Lampe getrennt.** Das Feld ist die Summe aller Beiträge mal ihrer jetzigen Stärke.
  Geht eine Lampe an, rechnet die Grafikkarte nur die Räume neu, die sie erreicht. Steht alles still,
  rechnet sie nichts.
- **Kein Licht durch Wände.** Jede Fläche liest nur das Gitter ihres Raums. Den Raum kennt sie schon: Er
  steht in ihrer UV für die heutige Textur, die Meshes bleiben also gleich.
- **Keine Kante an offenen Übergängen.** Die Gitter zweier Stockwerke zeigen an der Öffnung dasselbe Licht.
- **Figuren, Möbel und Türen** lesen dasselbe Feld und werden heller, wenn sie an einer Lampe vorbeigehen.
  Im ersten Schritt werfen sie selbst keinen Schatten im Lampenlicht, nur in der Sonne.

Der Himmel steht in einer eigenen Textur, weil er sich den ganzen Tag ändert: je Punkt, wie viel Himmel
durch Fenster und Türen zu sehen ist. Damit wird es am Fenster heller als in der Ecke. Die Sonne mit
ihrem Schatten bleibt, wie sie ist.

### 2. Quellen als Daten

Ein Eintrag je Art in `assets/lights/lights.ron`, gelesen von `city_content`: Form, Farbe, Stärke, Richtung,
Reichweite und wonach sie schaltet. Der Ort kommt aus Kulisse und Möbeln. Nicht unter `content/`, sonst
machte jede Farbkorrektur Spielstände ungültig (wie Notiz 0069, Punkt 6).

| Quelle | Licht | geht an |
| --- | --- | --- |
| Raum- und Treppenlampen | warm, Röhren kühl | wie heute (`Lamps`, Notiz 0068) |
| Straßenlaterne | warmer Kegel auf Gehweg und Fassade | mit der Dunkelheit, wie heute |
| Ladenschild | weicher Schein auf Fassade und Gehweg | im Dunkeln während der Öffnungszeit |
| Fenster mit Licht | fällt nachts auf Gehweg und Hof | mit dem Raum, ohne eigene Regel |
| Backofen | orange Glut auf Boden und Gegenüber | solange gebacken wird |
| Fernseher | bläulich, wechselt langsam | solange jemand schaut |
| Tram | Scheinwerfer und warme Fenster | solange sie im Bild ist |

- **Fernseher:** Er darf nicht flackern. Es gilt die Grenze aus Notiz 0044, höchstens zwei Wechsel über
  20 % je Sekunde, auch im Zeitraffer. Sein Bildschirm braucht ein eigenes Material in `tv.sculta`.
- **Ofen und Fernseher** zeigen heute nicht, ob sie laufen. Das liest die Ansicht aus der laufenden
  Interaktion; die Simulation ändert sich nicht.

### 3. Drei Ergänzungen, wo das Feld nicht reicht

- **Tram:** Sie fährt, lässt sich also nicht vorab rechnen. Sie bekommt wenige echte Bevy-Lampen ohne
  Schatten, so kurz, dass sie keine Hauswand durchdringen. Sie kosten nur, solange sie da ist.
- **Glanz auf Nässe:** Nasse Texel rechnen einen Glanzpunkt der nächsten Laternen und Schilder dazu,
  gedämpft durch das Feld, damit nichts durch Wände glänzt. Trockene Texel überspringen das.
- **Lichthof:** ein weiches, durchscheinendes Bild um Laternen und Schilder. Bevys `Bloom` verlangt ein
  HDR-Bild und mehrere Durchgänge in voller Auflösung, das passt nicht ins Budget.

### 4. Wann gerechnet wird

Der Spike braucht für das ganze Viertel Minuten, zu lang für jeden Start. Das Ergebnis kommt deshalb in
einen Zwischenspeicher unter `assets/cache/`, erkannt an der Prüfsumme von Geometrie und Lampen. Fehlt er,
beginnt das Spiel mit einem groben Feld (rund 5 s auf der CPU) und verfeinert im Hintergrund. Ob das auf die
Grafikkarte wandert, entscheidet Schritt 2.

## Was der Spike zeigt

`spikes/lichtfeld` rechnet mit Wänden, Möbelkästen und Lampen aus `mini`. Links das Licht nach den Regeln
von heute, rechts das Feld. Beides sind Bilder des Spikes, nicht des Spiels; Farben und Stärken sind geraten.

![Links heute, rechts Lichtfeld: Treppenhaus unten, Treppenhaus oben, Backstube, Straße, Gehweg](bilder/0101-lichtfeld.png)

| Gemessen | Ergebnis |
| --- | --- |
| Quellen und Messpunkte | 111 Quellen, 66 Gitter, 804 616 Punkte |
| Sprung zwischen Erdgeschoss und 1. Stock, 62 Stellen im Treppenauge (0,25 m, 96 Strahlen) | heute 6,9-fach, Feld im Mittel 1,03-fach, höchstens 1,68-fach |
| Textur | 19,3 MB |
| Beiträge je Lampe | 39,5 MB, im größten Raum 138 547 |
| Rechenzeit fein (0,25 m, 48 Strahlen) | 167 s auf 4 Kernen, ein zweiter Build lief daneben |
| Rechenzeit grob (0,5 m, 16 Strahlen) | rund 5 s, Sprung damit im Mittel 1,08-fach, höchstens 2,93-fach |

- Mit zufälligen Strahlen je Punkt war das Feld fleckig. Dieselben Strahlen an jedem Punkt beheben das
  weitgehend; an Wänden nahe der Lampe bleiben schwache Schlieren.
- Oben im Treppenhaus bleibt es trotz Licht unten recht dunkel, weil Wände um die Treppe stehen. Dagegen
  hilft das Zeitlicht für das ganze Haus (Frage 1).
- **Nicht geprüft:** Kosten auf einer Grafikkarte, Himmel im Feld, offene Türen, echte Modelle.

## Leistung

Ganz umsonst ist es nicht: Je Bildpunkt kommen drei gefilterte Zugriffe auf eine 3D-Textur dazu, einer auf
die heutige Textur entfällt. Lichtzahl, Schatten und Meshes ändern daran nichts. Deshalb gilt:

- **Budget:** höchstens 0,5 ms je Bild in jeder Gate-Szene, und 55 FPS im 1-%-Tief bleiben erfüllt.
- **Zuerst messen:** Schritt 1 baut nur die Zugriffe ein. Nur Peters Notebook kann das entscheiden.
- **Zu teuer?** Möbel und Figuren lesen das Feld je Ecke statt je Bildpunkt. Reicht auch das nicht, wird
  der Umbau nicht weitergeführt.
- **Rückweg:** Bis zur Abnahme schaltet `--lichtfeld` das neue Licht ein, für Messung und Vergleich.

## Schritte

Jeder Schritt ist ein eigener Pull Request mit Bildern und einer Messung. Start nach #282 und #350, die
dieselben Shader und dieselbe Messung ändern.

| | Inhalt | Fertig, wenn |
| --- | --- | --- |
| 1 | **Messprobe:** grobes Feld, Zugriffe in den Materialien | Mehrkosten gemessen, höchstens 0,5 ms |
| 2 | **Innenräume und Treppenhaus:** Backen, Zwischenspeicher, Schalten, Himmel; `LightMap` entfällt | keine Kante im Treppenauge, kein Licht hinter Wänden, beides als Test |
| 3 | **Straße:** Laternen, Schilder, Licht aus Fenstern, Lichthof | Nacht bleibt so lesbar wie heute |
| 4 | **Geräte:** Ofen, Fernseher | Test zur Blitzgrenze bei allen Tempi |
| 5 | **Glanz auf nassem Boden** | Sonne auf Nässe unverändert |
| 6 | **Tram** | Messung mit Tram in der Übersicht |
| 7 | **Offene Türen:** Licht fällt durch, je nach Stellung | – |

**Messprobe (Schritt 1, gebaut am 2027-01-02).** `--messen feld` misst jede Gate-Szene zweimal, ohne und
gleich danach mit Lichtfeld, und nennt die Mehrkosten je Bild (`docs/compat.md`).

- **Wie geplant:** Gitter, Abstände, Format und Zugriffe auf Bauflächen, Möbeln, Kulisse und Türen. 66 Gitter
  belegen 19 MB, mit Lücken zwischen ihnen ist die Textur 39 MB groß.
- **Gespart:** Eine gerade Fläche liest nur eine Richtung statt drei, denn die anderen zählen dort nicht.
- **Eher zu teuer als zu billig:** Die heutige Lichttextur wird weiter gelesen. Dafür fehlen Figuren,
  Tram, Lampenschirme und das Neurechnen beim Schalten.
- **Der Inhalt ist nur grob:** Lampen hellen ihren eigenen Raum auf, ohne Schatten und ohne Licht durch
  Öffnungen. Die Kante im Treppenhaus bleibt also bis Schritt 2.
- **Gleiche Bilder:** Die Messung läuft mit festem Licht, in dem Lampen nichts beitragen. Beide Bilder
  sind darin gleich, die Zugriffe laufen trotzdem. Zu sehen ist das Feld mit `--licht tag`.

Schritt 2 löst das Treppenhaus. Nach jedem Schritt kann man aufhören und hat ein ganzes Ergebnis.

## Alternativen

- **Echte Bevy-Lampen überall:** ohne Schatten scheinen sie durch Wände, mit Schatten zeichnet jede Lampe die
  Umgebung bis zu sechsmal neu. Bei 111 Quellen aussichtslos.
- **Bevys `IrradianceVolume`:** dieselbe Idee, aber höchstens acht je Bild und ohne Trennung nach Räumen. Bei
  0,2 m dünnen Wänden schiene Licht hindurch. Das Format der sechs Richtungen übernehmen wir.
- **Lightmaps auf den Flächen:** schärfere Schatten, aber nichts für Figuren und Möbel. Sie bräuchten das
  Feld zusätzlich.
- **Licht in Echtzeit verfolgen:** für die integrierte Grafik zu teuer.
- **Nur die Kante im Treppenhaus verwischen:** billig, aber Laternen, Ofen und Fernseher leuchteten weiter nicht.

## Folgen

- Simulation, Hashes, Spielstände und die Prüfsumme des Contents bleiben gleich.
- Lampen zu versetzen oder Wände zu ändern heißt neu rechnen, aber nur für die betroffenen Lampen. Der
  Welt-Editor (#349) braucht dafür eine schnelle Vorschau.
- Notiz 0044 verwarf Lampen wegen der Wände und der Kosten. Beides gilt weiter für echte Lampen, nicht für
  vorab gerechnete.
- Die Helligkeiten aus Notiz 0044 hat Peter nach Bildern festgelegt. Sie müssen neu abgestimmt werden,
  ebenfalls nach Bildern.

## Ausblick: Stromausfall und Taschenlampe

Idee von Peter (2027-01-01): Der Strom fällt aus, und man sucht im Dunkeln den Sicherungskasten. Nicht Teil
dieses Umbaus, aber er soll es nicht verbauen:

- **Stromausfall:** Alle Quellen eines Hauses gehen auf null. Dafür nennt jede Quelle ihr Haus und ob sie
  am Strom hängt. Der Ausfall selbst und der Sicherungskasten gehören in die Simulation und brauchen eine eigene
  Notiz.
- **Taschenlampe:** Sie bewegt sich, steht also nicht im Feld. Sie wäre eine einzelne echte Bevy-Lampe mit
  Schatten an der Kamera. Ihre Kosten sind eigens zu messen.
- **Dunkelheit:** Ohne Lampe soll man Umrisse noch erkennen, sonst findet niemand den Schalter.

## Fragen an Peter

1. **Schaltet das Zeitlicht das ganze Treppenhaus statt nur eines Stockwerks?** Ja, sofort (Peter,
   2027-01-01). Gebaut, Notiz 0068.
2. **Dürfen unbeleuchtete Räume dunkler werden als heute?** Ja, ruhig deutlich (Peter, 2027-01-01), damit
   später auch Taschenlampen nützlich sind. Kommt mit Schritt 2, die Werte nach Vergleichsbildern, höchstens
   das halbe Restlicht von heute. Draußen bleibt es gleich, bis die Laternen leuchten (Schritt 3).
3. **Wann leuchten Ladenschilder?** Im Dunkeln bei offenem Laden (Peter, 2027-01-01), mit Schritt 3.
4. **Mit Schritt 1 beginnen, sobald #282 und #350 zusammengeführt sind?** Ja (Peter, 2027-01-01).
