# 0056 – Figuren als Standard

- **Status:** vorgeschlagen
- **Datum:** 2026-12-27
- **Phase:** 3b (Issue #210)
- **Ergänzt:** 0054 (Figuren und Animationen), 0034 (Darstellung)

## Kontext

Peter hat die elf Figuren gebaut, mit ihnen gemessen und sie im laufenden Spiel angesehen
(2026-12-27, Commit b621575). Das Ziel für die Bildrate hält in allen vier Gate-Szenen, am
knappsten mit 68,2 FPS im 1-%-Tief statt der nötigen 55 (`docs/perf/m3.md`). Bis dahin waren
Kapseln der Standard und Figuren nur mit `--figuren` zu sehen.

**Festgelegt (Peter, 2026-12-27):**

- **Niemand läuft.** „Ab und zu fangen sie plötzlich an zu sprinten. Das sieht etwas seltsam
  aus. Sie machen riesen Schritte und es wirkt einfach blöd.“
- **Niemand hält Gerät in der Hand.** „Es gibt Charaktere die tragen eine Pistole in der Hand!“
- **Sitzen ist abgenommen:** „Das sitzen passt da muss man nix machen.“
- **Normales Gehen ist abgenommen:** „Das normale gehen sieht super aus. Sie bleiben nicht hängen
  oder so.“
- Insgesamt: „Also der Gesamteindruck ist ganz gut.“

## Entscheidung

**1. Figuren, sobald es sie gibt.** `city_view` liest beim Start `assets/figures/`, auch für
Aufnahmen und `--messen`.

- `--kapseln` zeigt alle Bewohner als Kapseln und liest nichts. `--figuren` bleibt gültig und
  bewirkt nichts, damit alte Befehle weiter gehen. Beide zusammen ergeben Kapseln.
- **Ohne eine einzige lesbare Figur** läuft die Ansicht genau wie bisher ohne die Option: Es gibt
  dann weder die Ressource noch das Plugin der Figuren. Schon ein leerlaufendes Plugin ändert
  einzelne Pixel an Schriftkanten.
- **Fehlt etwas oder ist es defekt,** sagt der Start, was, und nennt genau einmal
  `./scripts/build-figures.sh`. Das ist kein Fehler, der Exit-Code bleibt. Bei `--messen` steht der
  Hinweis einmal vor der ersten Szene.

**2. Kapseln zählen nicht fürs Gate.** Sie sind billiger als Figuren. Steht in einer Gate-Szene auch
nur ein Outfit nicht bereit, lautet das Urteil „zählt nicht für das Gate (Bewohner als Kapseln)“,
wie bei Möbeln und Türen. Der Exit-Code ändert sich dadurch nicht.

**3. Gehen in jedem Tempo.** Wer unterwegs ist, zeigt `Walk_Loop`. Bei 1× sind es höchstens
1,75 Durchläufe je Sekunde, also 210 Schritte je Minute. Darüber rutschen die Füße.

- Bis 2,43 m/s (Männer) und 2,64 m/s (Frauen) passen die Schritte genau, denn ein Durchlauf ist
  1,392 und 1,511 m lang. Bis 2,4 m/s wurde auch vorher gegangen, und so hat Peter es
  abgenommen.
- Gemessen an einem Morgen in `mini` (Di ab 06:30, fünf Minuten bei 1×, alle auf echten Wegen,
  Schrittlängen aus Peters Bau): In 17,3 % der bewegten Bilder ist jemand schneller als die Grenze.
  Gerutscht wird auf 68 von 2721 m (2,5 %). Der Median ist 1,98 m/s, das Höchste 3,58 m/s.
- Beim Gleiten und bei 5× bleibt die Grenze 3 Durchläufe je Sekunde, ab 20× die feste Pose.
- `Jog_Fwd_Loop` entfällt in Leser und Bau. GLBs, die ihn noch enthalten, liest die Ansicht
  weiter. **Umgekehrt nicht:** Ein Stand von vor dieser Entscheidung braucht den Clip und zeigt mit
  neu gebauten Figuren nur Kapseln.

**4. Das Bauskript lässt Gerät weg.** Es zerlegt jedes Teil in zusammenhängende Stücke, denn die
Pistole kann auch im Mesh der Haut stecken. Ein Stück fällt weg, wenn eins gilt:

- Es hängt starr an einem einzigen Knochen einer Hand (mindestens 99 % Gewicht), und an der anderen
  Hand gibt es kein Gegenstück (gespiegelte Lage, Punktzahl bis 5 % verschieden).
- Teil, Mesh oder Material trägt ein Waffenwort als ganzes Wort (`pistol`, `handgun`, `rifle` …).

Hut, Haare und Ohrringe hängen am Kopf und bleiben, ebenso Handschuhe an beiden Händen. Im
Zweifel wird das Stück gebaut und als Hinweis genannt. Der Bericht nennt je Figur alle Teile und
alles Weggelassene mit Grund (`assets/README.md`).

**5. Kniende hebt die Ansicht an.** In Peters Bau steckt beim Knien (`Fixing_Kneeling`) bei allen
elf Outfits etwas im Boden, 3,5 bis 13,6 cm tief. Die Beine sind je Outfit verschieden dick, der Clip
ist für alle derselbe.

- Beim Laden misst die Ansicht je Outfit an 16 Stellen des Clips den tiefsten Punkt von Knie,
  Füßen und vorderem Fuß. Sie hebt die Figur, bis das Bein auf dem Boden liegt, aber nur so weit,
  dass weder der vordere Fuß noch das Knie mehr als 3 cm Luft bekommt. Es gilt der kleinste Wert
  aller Stellen.
- Hände und Oberkörper messen nicht mit, steigen aber um denselben Betrag. Bei Kunstfiguren mit 8 cm
  Anhebung liegt die Hand am Herd näher an der Oberkante und am Bett höher über der Decke; beides
  sieht weiter nach Reparieren aus.
- Die Anhebung blendet mit dem Knien ein und aus, jeder andere Clip bleibt auf seiner Höhe.
- Das wirkt auch bei schon gebauten Figuren. Wie viel es an Peters Figuren bringt, ist nicht
  bekannt: Steht der vordere Fuß dort schon richtig, bleibt das Knie bei den meisten Outfits
  einige Zentimeter im Boden.

**6. Liegen bleibt, wie es ist.** Der Bau meldet für `LayToIdle` 5,1 bis 12,7 cm unter dem Boden.
Das ist der tiefste Punkt im ganzen Clip samt Aufstehen, gezeigt wird nur das erste Bild. Außerdem
liegt die Figur im Bett, nicht auf dem Boden: Ihr Ursprung ist 0,58 m hoch, die Decke 0,51 m.

## Was der Bau aus Notiz 0054 beantwortet

| Punkt | Antwort |
| --- | --- |
| Bildrate mit Figuren | Gate gehalten |
| Füße im Sitzen | Sohlen 0,6 bis 1,0 cm über dem Boden |
| „Tiefer sitzen?“, 5 bis 6 cm Luft am Polster | bleibt so (Peter) |
| Schrittlänge beim Gehen | 1,392 m (Männer), 1,511 m (Frauen) |
| „Laufen ab 2,4 m/s?“ | entfällt (Peter) |
| Sohlen beim Stehen und Gehen | im Rahmen, sonst wäre der Bau abgebrochen; beim Gehen bis 3,4 cm im Boden, erlaubt sind 4 cm |
| Aussehen insgesamt | „ganz gut“ (Peter), bis auf Laufen und Pistole |

**Offen bleiben:**

- Treffen die Hände der echten Figuren Theke, Regal und Wasserhahn?
- Wie sieht das Knien an echten Figuren aus? `masse_der_figuren` (`city_view`) nennt die Maße je
  Outfit, sobald sie gebaut sind.
- Liegende Kunstfiguren ragen mit dem Oberkörper durch die Wand am Kopfende. Ob das an den
  Kunstfiguren liegt, deren Ursprung an den Füßen ist, oder auch bei echten vorkommt, zeigt nur ein
  Blick von der anderen Seite der Wand.

## Vorläufig, Fragen an Peter

Gebaut ist jeweils die Empfehlung.

1. **Zählt eine Messung mit Kapseln oder fehlenden Figuren fürs Gate?** Empfehlung: nein, wie bei
   den Möbeln.
2. **Knien: höchstens 3 cm Luft unter dem vorderen Fuß und unter dem Knie,** auch wenn dann der
   andere von beiden noch einsinkt? Wäre bei `woman_punk` der vordere Fuß der tiefste Punkt
   (13,6 cm, Knie 8,8 cm), stiege sie nur 11,8 cm, und der Fuß bliebe 1,8 cm im Boden.
   Empfehlung: ja. Schweben fällt mehr auf als Einsinken.
3. **Liegen unverändert lassen,** bis Bilder stören? Empfehlung: ja.
4. **`--kapseln` und `--figuren` zusammen ergeben Kapseln,** ohne Fehler? Empfehlung: ja.
5. **Höchstens 1,75 Durchläufe je Sekunde beim Gehen?** Mehr wirkt wie Wirbeln, weniger rutscht
   öfter. Empfehlung: so lassen und bei 1× am Morgen in einer Wohnung ansehen.
6. **Reicht die Regel für Gerät in der Hand?** Sie ist nur an Kunstfiguren geprüft. Eine Waffe
   mit weichen Gewichten und ohne Waffenwort bliebe, mit Hinweis. Wäre sie auch noch mit dem Körper
   verwachsen, bliebe sie ohne Hinweis. Empfehlung: ja, der nächste Bericht nennt alle Teile.
7. **Eine Uhr oder ein Ring** starr an nur einer Hand fiele ebenfalls weg und stünde im Bericht.
   Empfehlung: hinnehmen, bis es vorkommt.
8. **Darf der Spike `spikes/npc_animation` weg?** Empfehlung: ja, in einem eigenen PR. Clips
   übertragen, Sitzen und Liegen haben `scripts/figures` und `city_view::figures` übernommen, seine
   Ergebnisse stehen in Notiz 0054. Kein Code, Skript oder CI-Schritt braucht ihn. Auf ihn verweisen
   `assets/LICENSES.md` (vier Tabellenzeilen und der letzte Absatz), `spikes/README.md`, Notiz 0054
   und der Umsetzungsplan; das wäre dabei anzupassen. In `figures/seats.rs` und seinen Tests steht
   nur in Kommentaren, dass Maße aus dem Spike stammen.

## Alternativen

- **Figuren weiter nur mit `--figuren`:** Dann sähe sie nur, wer die Option kennt.
- **Fehler ohne Figuren:** Die GLBs liegen nicht im Repository. CI und ein frischer Klon hätten
  nie welche.
- **Laufclip behalten, erst ab höherem Tempo:** Er ist für 6,5 bis 7,0 m/s gemacht. So schnell ist
  niemand, die Schritte wären immer zu groß.
- **Gehen ohne Grenze:** Bei 3,58 m/s wären es bei Männern 2,6 Durchläufe je Sekunde.
- **Ganze Teile weglassen statt Stücke:** träfe keine Pistole, die im Mesh der Haut steckt.
- **Voll anheben beim Knien:** Steht der vordere Fuß richtig, schwebte er dann um den ganzen Betrag.
- **Feste Werte je Outfit oder Beine per IK:** Das eine gälte nur für diesen Bau, das andere ist nicht
  klein.

## Folgen

- **Einmal neu bauen** (`./scripts/build-figures.sh`), damit die Pistolen verschwinden. Alles andere
  gilt auch für die vorhandenen GLBs.
- **Der Start liest die Figuren immer.** Mit den Kunstfiguren kostet das rund 60 ms, dazu kommt das
  Messen fürs Knien: Bis zum ersten Bild dauerte es im Median 4,56 statt 4,44 s (je 7 Starts,
  ausgelastete Maschine). Mit den echten ist es nicht gemessen.
- **Folgepunkt für die Simulation:** Manche Wege sind sehr schnell, vor allem morgens in der
  Wohnung, zum Beispiel 11,97 m in 3,35 s. Die Simulation gibt jeder Kante eine feste Dauer, die weder
  Möbel noch die Lage der Plätze kennt. Bis 3,6 m/s ist das erlaubt (Notiz 0037). Die Ansicht kann
  daran nichts ändern.
- Simulation, Hashes und Bilder ohne GLBs ändern sich nicht.
- **Nur an Kunstfiguren geprüft:** das Knien, das Weglassen von Gerät, schnelles Gehen im Bild und
  die Startzeit.

## Nachtrag 2026-12-31: Figuren dürfen etwas halten

**Festgelegt (Peter, 2026-12-31):** „Klar dürfen Figuren etwas halten“. „Niemand hält Gerät in der
Hand“ oben meint damit nur noch, was aus dem Figurenpaket kommt, also die Pistolen. Das Bauskript
lässt sie weiter weg. Was Figuren stattdessen tragen, hängt die Ansicht selbst an (Notiz 0079).
