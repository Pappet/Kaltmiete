# Umsetzungsplan bis zum MVP

- **Stand:** 2026-12-09, freigegeben; ergänzt 2026-12-16 um Pfand sammeln
  (2.15, 3.12, 4.15; Abschnitt 7)
- **Grundlage:** `docs/projektplan.md` (Projektplan 2.0); der Schnitt ist in
  `docs/decisions/0003-mvp-schnitt.md` festgehalten
- **Regel:** Wo dieser Plan nichts sagt, gilt der Projektplan. Wo er bewusst
  abweicht, steht es in der Schnitt-Tabelle unten.

## 1. Was das MVP ist

> **Der Spieler lebt in First-Person als Mieter in einem kleinen Graubox-Viertel
> mit rund 30 Bewohnern mit eigenem Alltag, verdient Geld, zahlt Miete, übersteht
> Verfall und Mahnungen – und kann am Ende ein heruntergekommenes Haus kaufen,
> eine Wohnung instand setzen und an einen simulierten Bewohner vermieten.**

Das MVP soll die Kernfrage des Projekts beantworten: *Trägt der Loop
„Alltag mit Reibung → Geld → Eigentum“ in einer lebendigen Simulation?* Dafür
braucht es Breite im Loop, aber wenig Breite im Inhalt.

Das MVP hat **zwei Stufen**, damit der Umfang nicht ausufert:

| Stufe | Gate | Inhalt |
| --- | --- | --- |
| **MVP-Mieter** | Ende Meilenstein M4 | Überleben als Mieter: Job, Miete, Bedürfnisse, Verfall, Schlaf im Zeitraffer, Speichern |
| **MVP-Vermieter** | Ende Meilenstein M5 | Erstes Haus kaufen, eine Wohnung reparieren und vermieten |

Läuft der Aufwand aus dem Ruder, wird das MVP bei **MVP-Mieter** erklärt und
M5 wird regulärer Teil von Phase 5.

### Abnahmekriterien MVP-Mieter

- [ ] Ein neues Spiel startet in der Bruchbude; der Spieler kann in First-Person
      durch Wohnung, Treppenhaus, Straße, Bäckerei und Kiosk gehen.
- [ ] Bewohner gehen sichtbar (als Kapseln mit Tätigkeitsbeschriftung) ihrem
      Tagesplan nach; jede ihrer Entscheidungen ist im Viertel-Monitor mit
      Kandidaten und Teilscores erklärbar.
- [ ] „Einkaufen mit Kasse“ funktioniert für NPCs und den Spieler; ein Abbruch
      in jedem Schritt gibt die Ware genau einmal zurück.
- [ ] Der Spieler hat eine feste Stelle (Aushilfe in der Bäckerei), deren Schicht
      aktiv (Kassieren) oder im Autopilot gespielt werden kann.
- [ ] Schlafen läuft im Zeitraffer bis zur Weckzeit und endet bei Ereignissen.
- [ ] Ein automatisierter Testspieler (Autopilot, headless) überlebt 14 Spieltage
      nur durch eigene Arbeit und zahlt jede Miete.
- [ ] Der Autopilot-Testspieler sammelt headless einen Spieltag lang Pfandflaschen
      (aufheben, Mülleimer durchsuchen, tragen, in der Wohnung lagern) und gibt sie
      am Automaten ab; jede Auszahlung an seine Haushaltskasse entspricht auf den
      Cent dem Pfandwert der abgegebenen Gegenstände. Ein NPC-Flaschensammler
      sammelt im selben Viertel. Im Spieltest (4.14) werden
      Aufheben, Ablegen, Wegwerfen und Abgeben einmal von Hand gespielt.
- [ ] Wer die Miete nicht zahlt, durchläuft Mahnung, Kündigung und Räumung und
      landet in der Notunterkunft; Tafel und Gelegenheitsjobs ermöglichen den
      Wiedereinstieg.
- [ ] Die kaputte Heizung der Startwohnung führt zu Auskühlung und Erkältung;
      der Vermieter-NPC lässt sie (langsam) reparieren.
- [ ] Speichern und Laden ergeben denselben Zustands-Hash wie ein Lauf ohne
      Speichern; Autosave jeden Spieltag.
- [ ] Ein manueller Spieltest über 3 Spieltage (verteilt auf mehrere Sitzungen)
      ist ohne Absturz oder Sackgasse möglich.
- [ ] 60 FPS im Graubox-Viertel auf dem Windows-PC (RTX 3060).

### Abnahmekriterien MVP-Vermieter

- [x] Ein Makler-Angebot für ein heruntergekommenes Haus mit 3 Wohnungen
      erscheint, sobald der Spieler genug Eigenkapital hat. *Beleg:* Test `hauskauf`
      (abgenutzt auch am Kauftag, Seeds 1–8) und `balance_mvp` (Angebot, sobald das Geld
      reicht), Notizen 0106 und 0093. *Festgelegt (Peter, 2027-01-02):* Haus C startet
      abgenutzt.
- [x] Mit dem beschleunigten Balancing-Profil (`balance_mvp.ron`) führt ein
      Testdurchlauf vom Mieter zum Eigentümer dieses Hauses mit mindestens einer
      vermieteten Wohnung. *Beleg:* Test `mieter_zum_vermieter`, Seeds 1–8 (Notiz 0104).
- [x] Defekte in der eigenen Wohnung bzw. im eigenen Haus lassen sich selbst
      reparieren (automatisch) oder per Handwerker-Auftrag beheben.
      *Festgelegt (Peter, 2027-01-02):* So gebaut reicht es: im eigenen Haus beides, in der
      Mietwohnung meldet der Spieler den Mangel dem Vermieter.
- [x] Inserat → Bewerber → Mietvertrag → wöchentliche Mieteinnahme läuft ohne
      manuelle Eingriffe; der Mieter ist ein normaler Bewohner mit Job.
      *Festgelegt (Peter, 2027-01-02):* Inserieren und Auswählen macht der Spieler selbst, danach
      läuft alles von allein.
- [x] Ein vernachlässigter Mangel senkt die Zufriedenheit des Mieters bis zum
      Auszug; ein behobener nicht. *Beleg:* Tests `hauspflege` und `mieter`, Seeds 1–5
      (Notizen 0103 und 0100).
- [x] Geld-Erhaltung über ein Spieljahr (56 Spieltage) headless bestätigt. *Beleg:*
      `mini_56_tage`, mit dem Spieler als Vermieter `vernachlaessigtes_haus` und
      `gepflegtes_haus`, alle in CI (Notiz 0103).

### Ausdrücklich nicht im MVP

Echte Grafik aus Blender · Content-Editor ·
Viertelplaner und Generator · Replay-Viewer und Live-Kopplung des Monitors ·
LOD 1 und weiche LOD-Übergänge · ORCA-Ausweichen · freier Platzierungsmodus ·
Renovierung mit Materialstufen · Wetter, Schnee, Jahreszeitenwechsel (feste
Jahreszeit Spätherbst) · alle
Status-Effekte außer Erkältung und Erschöpfung · Bankkredit (das erste Haus wird
über ein festes Makler-Angebot mit vorgegebener Finanzierung gekauft, siehe
Abbruchkriterien im Projektplan) · Handel und Trödelladen (Pfand sammeln gehört
dagegen zum MVP) · Pendeljob für den Spieler · Einbruch und Diebstahl · Gewicht
beim Tragen, Werfen und Physik loser Gegenstände · Pfandbon · Audio · Telefon als
eigenes Gerät (im MVP ein einfaches Overlay mit Nachrichtenliste).

## 2. Schnitt über die Phasen des Projektplans

Grundsatz: **Breite schneiden, Verträge nicht.** Der Interaktionsvertrag, die
Intent-Schnittstelle, die Determinismus-Regeln und der Trait `NavBackend`
bleiben exakt wie im Projektplan. Vereinfachungen leben hinter diesen
Schnittstellen, damit MVP-Code nicht weggeworfen werden muss.

| Phase | Punkt | MVP | Anmerkung |
| --- | --- | --- | --- |
| 0 | Workspace, CI, Pinning | **ja** | erledigt (CI grün seit a07a559, lokaler Start #2) |
| 0 | Spike Raum-Zeit-Skala | **ja** | in M3 am Graubox-Gehweg; es gilt vorerst 1:15 (Notiz 0038) |
| 0 | Spike Navigation | **ersetzt** | MVP nutzt die Rückfallebene des Plans: eigenes Raster-Backend `city_nav_grid` für rechtwinklige Räume; der Backend-Vergleich folgt nach dem MVP |
| 0 | Spike Blender-Import | **verschoben** | MVP-Gebäude sind Graubox aus RON-Grundrissen |
| 0 | Spike First-Person | **ja** | in M3 |
| 0 | Spike NPC-Animation | **ja** | erledigt (`spikes/npc_animation`, Notiz 0054) |
| 0 | Spike Query-Determinismus | **ja** | erledigt (`city_sim::determinism`) |
| 1 | Bedürfnisse, Tagesplan, Utility-AI, Reservierungen, Haushalte | **ja** | |
| 1 | Mini-Viertel | **geändert** | 30 NPCs in 3 Mietshäusern wie im Plan, aber ohne Eckkneipe; dafür Gemeindezentrum (Tafel, Notunterkunft) und Maklerbüro als Ladenfläche |
| 1 | Monitor v1 | **ja** | eingebettet |
| 1 | Lasttest 300 Agenten | **ja** | Messung, kein Optimieren |
| 2a | Tasks mit Kompensation, Mehrpersonen-Interaktion (Kasse) | **ja** | |
| 2a | Konten, Löhne, Bestände, Lieferungen, Außenwelt | **ja** | |
| 2a | Raumklima und Heizung | **reduziert** | eine Temperatur pro Raum; das MVP spielt in einer festen Jahreszeit (Spätherbst) mit fester Tageskurve der Außentemperatur aus `balance.ron` |
| 2a | Wetter, Schnee | **nein** | |
| 2a | Verschleiß und Defekte, Handwerker | **reduziert** | nur Heizung, Wasserhahn, Herd, Bett |
| 2a | Gegenstände mit Ort, Tragen, Pfand | **reduziert** | Getränke mit Pfand nur im Kiosk, ein Pfandautomat, öffentliche Mülleimer, Stadtreinigung als System ohne Agent, Flaschensammler; Größenklassen statt Gewicht; Auszahlung ohne Bon; das Phase-2a-Kriterium „Flaschensammler“ ist kein eigenes M2-Gate-Kriterium (2.15) |
| 2a | Randfall-Regeln 1–3 | **ja** | Ladenschluss, Haushalt, Tafel/Sozialleistung |
| – | Randfall-Regel 4 (Spieler als Störfaktor) | **reduziert** | Reservierungen des Spielers verfallen nach 30 Echtsekunden Inaktivität; NPCs gleiten am Spieler vorbei (keine Agent-Kollision im MVP); Diebstahl ist nicht möglich: nehmbar sind nur herrenlose und eigene Gegenstände |
| – | Randfall-Regel 5 (Türen, Innenraumlicht) | **reduziert** | Türblätter ohne Kollision, öffnen beim Betreten des Portals; abgeschlossene Wohnungstüren über den Portal-Zustand; Licht an bei Belegung und Dunkelheit, ohne Energiekosten; keine Engstellen-Reservierung |
| 2a | Gebäude-Validator | **reduziert** | Regeln für RON-Grundrisse (erreichbar, Slots frei) |
| 2b | Mietverträge, Miete, Mahnwesen, Räumung | **ja** | |
| 2b | Marktmiete, Mietminderung, Zufriedenheit | **reduziert** | Zufriedenheit aus Defekten und Temperatur |
| 2b | Status-Effekte | **reduziert** | Erkältung, Erschöpfung |
| 2b | Zuzug und Bewerber | **reduziert** | einfacher Bewerber-Generator aus der Außenwelt (M5) |
| 2b | Content-Editor | **nein** | |
| 3a | Graubox-Viertel, Brücke, Kapseln, First-Person, Türen | **ja** | Graubox statt Baukasten |
| 3a | Navmesh, Engstellen, Festhänger-Erkennung | **reduziert** | Raster-Backend, Festhänger-Stufen 1 und 4 |
| 3a | Laufzeit-Kachelaktualisierung | **nein** | keine Möbelverschiebung im MVP |
| 3b | Figuren, Animation, Materialstufen | **teilweise** | Figuren und Animation ja, direkt nach M2 (Peter, 2026-12-24, Issue #210). Figuren sind der Standard, sobald sie gebaut sind (Notiz 0056), das Gate hält damit. Bewohner stehen, gehen, sitzen und liegen und zeigen, was sie tun (essen, kochen, reparieren …). Auf Sofa und Toilette setzen sie sich und stehen wieder auf. Weiter weg haben sie weniger Dreiecke. Offen: Hände und Knien an den echten Figuren ansehen. Materialstufen nicht |
| 4 | Spieler-Agent, HUD, Bedürfnisse, Konto, Mietvertrag | **ja** | |
| 4 | Aktive Ausführung | **reduziert** | nur Kassieren aktiv, alles andere automatisch |
| 4 | Wege zum Geld | **reduziert** | feste Stelle Bäckerei, Gelegenheitsjobs am Schwarzen Brett, Pfand sammeln |
| 4 | Zeitraffer, Autopilot | **ja** | |
| 4 | LOD 0/1/2 | **reduziert** | zwei Stufen ohne LOD 1, siehe Abschnitt 2.1 |
| 4 | Einschwingen beim Spielstart | **nein** | Das neue Spiel beginnt am Montag um 07:00 ohne sieben Tage Vorlauf (Notiz 0060); vorläufig, Frage an Peter |
| 4 | Speichern und Laden | **reduziert** | Version 1, Ladebericht nur für fehlende Objekte |
| 4 | Replays | **reduziert** | Intent-Log und Hash-Abgleich, kein Viewer |
| 5 | Immobilienmarkt, Kauf | **reduziert** | ein festes Angebot |
| 5 | Kredit | **reduziert** | feste Makler-Finanzierung |
| 5 | Vermietung | **ja** | eine Wohnung reicht fürs Gate |
| 5 | Renovierung, Platzierungsmodus | **nein** | nur Reparatur von Defekten |
| 5 | Zielgröße, Viertelplaner | **nein** | |

### 2.1 LOD und Zeitfaktor im MVP

Ohne LOD 1 gilt im MVP diese vereinfachte Fassung der Tabelle „LOD-Fokus und
Zeitfaktor“ aus dem Projektplan. Die LOD-Zuweisung hängt weiterhin nur von
Intents ab (`PlayerPose`, `SetFocus`, `SetTimeScale`).

| Zeitfaktor | LOD-Regel im MVP | Darstellung |
| --- | --- | --- |
| 1× | LOD 0 im Gebäude jedes Fokuspunkts (alle Stockwerke) und draußen bis 35 m um ihn (zurück erst ab 45 m), höchstens 80 Agenten; sonst LOD 2, auch andere Gebäude im Umkreis (Notiz 0040) | volle Darstellung mit Kapseln |
| 5× und 20× (Warten, automatische Interaktion, Autopilot) | alle Agenten LOD 2, auch der Spieler-Agent | Zeitraffer-Ansicht: Kapseln stehen im aktuellen Raum, Uhr läuft sichtbar |
| 120× (Schlafen) | alle Agenten LOD 2 | Schlafblende mit Uhr |

Nur so greift beim Schlafen der Ereignissprung: Er setzt voraus, dass kein
Agent in LOD 0 ist. Ab 5× steuert ohnehin die Simulation den Spieler-Agenten,
deshalb darf auch er abstrakt laufen. Beim Zurückschalten auf 1× wird nach den
Aufstufungs-Regeln des Projektplans aufgestuft.

## 3. Meilensteine

Größen relativ wie im Projektplan (klein, mittel, groß); Termine erst nach den
Messungen aus M1. Jede Aufgabe ist einzeln testbar und endet mit grüner CI.

**Kennzeichnung der Aufgaben:**

- **[H]** headless prüfbar: Tests, Szenarien, Monitor-Logik; kann vollständig
  mit Claude Code in der Cloud-Sitzung umgesetzt und in CI geprüft werden.
- **[P]** braucht Peters Rechner: Fenster, Eingabe, Spielgefühl, FPS-Messung.
  Code entsteht in der Cloud, Abnahme lokal.
- **[B]** Blender- oder Asset-Arbeit (im MVP kaum).

```
M0 Fundament ─► M1 Headless-Viertel ─┬─► M2 Wirtschaft & Verfall ─┬─► M4 Spieler als Mieter ─► M5 Vermieter-Schnitt
                                     └─► M3 Begehbares Viertel ───┘   (MVP-Mieter)              (MVP-Vermieter)
```

M3 kann parallel zu M2 beginnen, sobald M1 steht: Es braucht Orte, Agenten und
Intents, aber noch keine Wirtschaft. Deshalb prüft das M3-Gate nur
Ein-Schritt-Interaktionen aus M1; „Einkaufen mit Kasse“ in 3D (braucht 2.1–2.3)
wird erst am M4-Gate abgenommen.

---

### M0 – Fundament abschließen (klein)

Ziel: Phase-0-Gate in der MVP-Fassung.

| Nr. | Aufgabe | Art |
| --- | --- | --- |
| 0.1 | ~~CI auf GitHub grün sehen~~ – erledigt: `main` (a07a559) grün, Workspace-Job mit Cache unter 2 Minuten | [H] |
| 0.2 | ~~`city_view` und `city_monitor` lokal starten (Windows), Ergebnis in `docs/compat.md`~~ – erledigt (#2) unter Fedora 43 statt Windows; Windows-Prüfung nicht mehr Teil des Gates | [P] |
| 0.3 | ~~Entscheidung 0003 (dieser Schnitt) annehmen~~ – erledigt | – |
| 0.4 | ~~Entscheidung 0004: Navigation im MVP über `city_nav_grid`~~ – erledigt | – |
| 0.5 | ~~Entscheidung 0005: Grafikstil im MVP = Graubox~~ – erledigt | – |
| 0.6 | ~~Intent-Typen in `city_core` und Intent-Puffer mit Tick-Stempel in `city_sim`~~ – erledigt (#3) | [H] |

**Gate:** CI grün, beide Programme laufen lokal (geprüft unter Fedora 43, siehe
`docs/compat.md`), Entscheidungen 0003 bis 0005 angenommen.

---

### M1 – Headless-Viertel (mittel)

Ziel: 30 Bewohner leben headless eine Woche lang plausibel; der Monitor erklärt
jede Entscheidung. Entspricht Phase 1 des Projektplans.

| Nr. | Aufgabe | Art |
| --- | --- | --- |
| 1.1 | ~~Orts-Hierarchie (Viertel, Gebäude, Einheit, Raum, Außenwelt) als RON-Schema in `city_content`; Laden in `PlaceGraph`~~ – erledigt (#4) | [H] |
| 1.2 | ~~Mini-Viertel `content/districts/mini.ron`: Haus A (6 Wohnungen, darunter die Bruchbude des Spielers), Haus B (6 Wohnungen, Maklerbüro im Erdgeschoss), Haus C (3 Wohnungen, eine leer; wird in M5 verkauft), Bäckerei, Kiosk (auch Werkzeug und Ersatzteile), Gemeindezentrum mit Tafel und Notunterkunft, Straße, Tram, Außenwelt. 13 NPC-Haushalte mit zusammen 30 Personen~~ – erledigt (#5); Werkzeug und Ersatzteile im Kiosk folgen mit M2 (Notiz 0010) | [H] |
| 1.3 | ~~Objekttypen und Ein-Schritt-Interaktionen in RON (Bett, Toilette, Dusche, Herd, Kühlschrank, Wasserhahn, Sofa, Theke) nach dem Vertragsschema des Plans~~ – erledigt (#6) | [H] |
| 1.4 | ~~Dringlichkeitskurven der Bedürfnisse als Stützpunkte in RON; Schlaf regeneriert Energie~~ – erledigt (#7) | [H] |
| 1.5 | ~~Rollen und Tagespläne: Bäcker, Verkäufer, Pendler, Rentner, arbeitslos; Wochentage~~ – erledigt (#8) | [H] |
| 1.6 | ~~Ereignisgetriebener Scheduler (LOD-2-Heap mit `next_wake`) und Ereignissprung auf dieser Basis~~ – erledigt (#9) | [H] |
| 1.7 | ~~Utility-AI: Kandidaten aus Smart-Object-Werbung, Teilscores, Persönlichkeit; `DecisionLog` außerhalb des Hash~~ – erledigt (#10) | [H] |
| 1.8 | ~~Ausführung abstrakter Bewegung über den Ortsgraph (Reisedauer aus Kantenkosten)~~ – erledigt (#11) | [H] |
| 1.9 | ~~Reservierungen von Slots, sequentiell nach ID aufgelöst; proptest „kein Slot doppelt belegt“~~ – erledigt (#12) | [H] |
| 1.10 | ~~Haushalte und Bewohner-Generierung aus Seed (Namen, Persönlichkeit, Rolle, Wohnung)~~ – erledigt (#13) | [H] |
| 1.11 | ~~`city_headless`: Kennzahlen-Report (JSON/CSV), Szenario-Erwartungen als Prüfungen, `--scenario`~~ – erledigt (#14) | [H] |
| 1.12 | ~~Snapshot-Tests (`insta`) für die Tagesabläufe von drei NPCs~~ – erledigt (#15) | [H] |
| 1.13 | Monitor v1: Zeitleiste, Agentenliste, Gantt-Tagesablauf, Bedürfnisverläufe, Entscheidungsprotokoll – [H] erledigt (#16), lokale Abnahme offen | [H] Logik / [P] Abnahme |
| 1.14 | ~~Lasttest 300 Agenten × 14 Spieltage, Ergebnis in `docs/perf/m1.md`~~ – erledigt (#17), Windows-Messung offen | [H] |

**Gate:** 7 Spieltage ohne steckende Agenten · Szenario-Erwartungen der
Phase-1-Systeme grün · Determinismus-Test grün · Monitor zeigt Kandidaten und
Teilscores · Lasttest dokumentiert.

---

### M2 – Wirtschaft und Verfall (mittel bis groß)

Ziel: Geld fließt, Dinge gehen kaputt, Miete ist fällig. Reduzierte Fassung von
Phase 2a und 2b.

| Nr. | Aufgabe | Art |
| --- | --- | --- |
| 2.1 | Task-Schicht: Schritte, Bindings, Kompensationen, Kosten- und Dauerschätzung | [H] |
| 2.2 | Mehrpersonen-Interaktion und Warteschlange an der Kasse; Unterbrechungen mit Priorität | [H] |
| 2.3 | Inventar mit Eigentümern; Ware im Laden, Bezahlen, Rückgabe bei Abbruch – umgesetzt (#49, Notiz 0025), mit Brotkauf und Kühlschränken im Mini-Viertel (zusammen mit O11 und dem Personalessen im Arbeitsblock, Entscheidungen E1–E3). Der zweite Stehtisch im Kiosk gegen den Abbruch nach dem Bezahlen (O25, E4) kam als eigener PR; der Wochen-Test verlangt `pantry.store` seitdem nur auf einem der Seeds 1–3 (Notiz 0025) | [H] |
| 2.4 | Konten (Person, Haushalt, Betrieb, Außenwelt), Löhne wöchentlich, Lieferungen; proptest Geld-Erhaltung | [H] |
| 2.5 | Betriebe mit Öffnungszeiten, Personal, Beständen; Randfall-Regel 1 (Ladenschluss) – umgesetzt (#51, Notiz 0026): Bäckerei und Kiosk als Betriebe mit Kundenfenster nach Personal, Bestand, Lieferung bzw. Backen, Laufkundschaft und Ladenschluss; `ClosingTime(15)` in `mini_7_tage` und `last_300`. Offen: Kürzen einer laufenden Pflicht-Interaktion bei der Freigabe und ob Spieler das Personal halten (Notiz 0026) | [H] |
| 2.6 | Randfall-Regeln 2 (Haushalts-Koordination) und 3 (Sozialleistung, Tafel, Notunterkunft) – umgesetzt (#52, Notiz 0027): Kochen verbraucht Vorrat aus dem Kühlschrank, Einkauf `groceries` am Kiosk, Haushaltsaufgaben Einkauf und Tafel mit genau einer Zuständigen (Verteilung um 04:00, offene Aufgaben nach (Ankunft, `AgentId`)), Tafel ohne Personal als Warenzufluss, Notunterkunft auch bei fehlendem oder kaputtem Bett bzw. Bad (`HomelessOrLacking`), Startwerte und Rollen je Wohnung im Szenario; Szenario „Ohne Geld, 14 Tage“ als Release-Test in CI. Offen: verfallene Aufgaben in Pendler-Haushalten, Rückfall Tafel → Kiosk bei einer Person (Notiz 0027). Nachtrag #105 (Notiz 0032): Hungerfalle und verfallene Aufgaben in Pendler-Haushalten erledigt (Ausschluss nach der Frist nur für die Neuverteilung, Wiedervorlage untätiger Zuständiger, Kiosk `groceries` Ziel 160, Einkauf nur an Fenstertagen mit Deckung bis zum nächsten; `CriticalNeeds` für Hunger und Energie in `last_300`) | [H] |
| 2.7 | Raumklima: Temperatur pro Raum, Heizung als Smart Object, Auskühlung gegen die feste Außentemperatur-Kurve aus `balance.ron` | [H] |
| 2.8 | Verschleiß und Defekte (Heizung, Wasserhahn, Herd, Bett); Rolle Handwerker mit Aufträgen – umgesetzt (#54, Notiz 0028; 2.8a #107 Mechanik, 2.8b Verhalten): Zustand in Tausendsteln mit Verschleiß je Nutzung und Tag, Ausfallwurf aus einem Strom je Objekt, Defekt mit Meldung bei der Aktionswahl, Eigentümer-Politik mit Frist (2 h/8 h/20 h), Handwerksbetrieb in der Außenwelt mit Festpreis, Handwerker in `a_flat_5` mit Auftrags-Task, `Order`/`CancelOrder`, Wasser in der Notunterkunft; Kennzahlen, `RepairTime` und die Szenarien `maengel_7_tage`, `maengel_14_tage`, `heizung_reparatur` in CI. Offen: Rückfall bei kaputtem Herd über den Sonntag. Ausfälle über 56 Tage sind mit 2.12 gemessen (Notiz 0048) | [H] |
| 2.9 | Mietverträge, wöchentliche Miete, Mahnwesen bis Räumung, NPC-Eigentümer als Vermieter – umgesetzt (#55, Notiz 0031): Vertrag mit Kautionskonto je NPC-Haushalt, Miete montags 08:00 mit Rest von 150 € je Mitglied, Rückstand mit täglicher Nachzahlung, Wohnkostenanteil, Mahnung, zweite Mahnung mit Gebühr, Kündigung und Räumung mit den Fristen aus dem Plan, Auszug in die Außenwelt (auch für 2.10); Mietkennzahlen, `RentOnTime` und die Szenarien `mini_14_tage` und `zahlungsunfaehiger_mieter` als Release-Tests in CI. Offen: Vertrag des Spielers (4.x), sichtbarer Auszug mit Weg | [H] |
| 2.10 | Zufriedenheit (Defekte, Temperatur), Mietminderung ab Tag 3, Auszug – umgesetzt (#56, Notiz 0047): Wert von 0 bis 100 je Mietvertrag, täglich ab 04:00 aus Pflichtobjekten, kühler Wachzeit und Reaktionszeit; Minderung tageweise (Heizung 40 %, Wasser und Herd 20 %) bei der nächsten Fälligkeit; Kündigung durch den Mieter nach sieben Tagen unter 25, Auszug eine Woche später; Kennzahlen, `RentReduction` und die Szenarien `vernachlaessigter_mangel` und `behobener_mangel` mit Release-Test in CI. Offen: Marktmiete, Sauberkeit und weitere Einflüsse (M5), Meldungen an den Spieler als Vermieter (5.5) | [H] |
| 2.11 | Status-Effekte Erkältung (aus Kälte) und Erschöpfung; Wirkung auf Abbauraten und Arbeitsfähigkeit – umgesetzt (#57, Notiz 0045): Erkältung nach 8 h unter 16 °C mit 1,25-fachem Energie-Abbau, langsamere Heilung bei der Arbeit, Krankmeldung ab Intensität 0,7 (Betrieb plant ohne Kranke, Lohnausfall für Pendler), Erschöpfung mit doppeltem Schlafanteil in der Aktionswahl; Kennzahlen im Report, Gate-Szenario `heizungsausfall` mit Release-Test in CI. Offen: Arbeitsqualität ohne Wirkung bis M4 (4.6, 4.7), vorläufige Festlegungen für Peter (Notiz 0045) | [H] |
| 2.12 | Balancing-Profil `content/balance.ron`; Wirtschafts-Jahreslauf (56 Tage) in CI – umgesetzt (#58, Notiz 0048): Gewichte und Schwellen der Aktionswahl, Vorlauf der Haushaltsaufgaben und Geduld in `balance.ron`, jeder Wert mit Einheit und Wertebereich, unbekannte Felder werden abgelehnt; Erwartung `Band` (Geldwachstum je Woche, Räumungen, Auszüge von Mietern, Betriebstage im Minus); Jahresläufe `mini_56_tage` und `mini_56_tage_gebraucht` in CI, gemessen über 72 Seeds; Laufzeit in `docs/perf/m2.md`. Die Geldmenge wächst um rund 116 % je Spieljahr, das Ziel von ±10 % ist ohne Geldsenke (M5) nicht erreichbar. Offen: Handwerker ohne Mahlzeit in der Schicht (1 von 72 Seeds mit gebrauchter Einrichtung), Auszug des einzigen Handwerkers, „Neues Leergut“ (2.15) nur in `mini_56_tage`, dort 1 von 72 Seeds durch Zufall rot (Notiz 0048, Frage 9), Messung am PC, vorläufige Festlegungen für Peter (Notiz 0048) | [H] |
| 2.13 | ~~Validator für RON-Grundrisse und Content (Erreichbarkeit, Slots, Referenzen) in CI~~ – erledigt (#59, Notiz 0020) | [H] |
| 2.14 | Monitor: Wirtschaft, Gebäude mit Zuständen und Defekten, Mietverträge, Warnungen – [H] umgesetzt (#60, Notiz 0049): Ansichten WIRTSCHAFT (Konten, Flüsse, Betriebe, Mieteinnahmen je Eigentümer, Erhaltungs-Ampel), VERTRÄGE (Miete, Minderung, Rückstand, Mahnstufe, Kündigung, Räumung oder Auszug), GEBÄUDE (Temperaturen, Objektzustand, Mängel und Aufträge, Zufriedenheit mit Teilfaktoren, Ereigniskette mit Miete und Erkältung) und WARNUNGEN (sieben Arten mit Beginn und Ende), Status-Effekte in Filter und Verlauf der Bewohner, Start mit `--tab` und `--unit`; Tests mit den Szenarien `zahlungsunfaehiger_mieter`, `heizungsausfall` und `vernachlaessigter_mangel`. Offen: lokale Abnahme, vorläufige Festlegungen für Peter (Notiz 0049) | [H] / [P] |
| 2.15 | Gegenstände in der Welt und Pfand, in drei Teilen: (A) lose Gegenstände, Tragkapazität, Aufheben und Ablegen, Räumen durch die Stadtreinigung – umgesetzt (#79, Notiz 0046): sechs Interaktionen `item.*`, Reservierung von Gegenständen, Größen und Handplätze, Kennzahlen loser Gegenstände; (B) Pfand – umgesetzt (#79, Notiz 0046): Getränke mit Pfand im Kiosk für Laufkundschaft und Bewohner, Leergut-Regel nach Persönlichkeit, Pfandautomat, öffentliche Mülleimer, Kennzahlen und die Erwartungen „Pfanddeckung“ und „Neues Leergut“. (C) Flaschensammler – umgesetzt (#79, Notiz 0046): Rolle ohne Lohn mit zwei Schichten am Tag, Runde zum am längsten nicht besuchten Außenbereich, Einlösen am Automaten, Kennzahlen je Sammler, Erwartung „Ertrag des Sammlers“ und das Szenario `pfand_7_tage` mit Release-Test in CI; gemessen 52 bis 64 € je Woche | [H] |

**Gate:** „Einkaufen mit Kasse“ mit Abbruch in jedem Schritt · Heizungsausfall
bis zur Reparatur kausal korrekt, inklusive Erkältung · zahlungsunfähiger
NPC-Mieter durchläuft Mahnwesen und Räumung · Geld-Erhaltung über 56 Spieltage ·
alle Szenario-Erwartungen der vorhandenen Systeme grün.

2.15 hat kein eigenes Gate-Kriterium. Es folgt auf 2.5 und kommt möglichst vor
2.12, damit der Jahreslauf die Pfandströme enthält. Ist es vor dem Gate fertig,
gehören seine Erwartungen zu den „vorhandenen Systemen“, und `mini_56_tage` muss
mit ihnen grün sein.

---

### M3 – Begehbares Graubox-Viertel (mittel)

Ziel: Das Mini-Viertel aus M1 ist in 3D begehbar, die NPCs bewegen sich darin.
Reduzierte Fassung von Phase 3a.

| Nr. | Aufgabe | Art |
| --- | --- | --- |
| 3.1 | Graubox-Generator: Wände, Böden, Türöffnungen, Treppen aus den RON-Grundrissen (Rastermaß 0,5 m); erzeugt Render-Meshes und Kollider – 3.1a umgesetzt (Notiz 0033): Crate `city_graybox` mit Böden, Wänden und Türöffnungen, Podesttreppen, Decken mit Aussparung, Lückenfüllern und Dach, `insta`-Snapshot der Box-Liste; `city_view` zeigt das leere Viertel ohne Decken mit Stockwerk-Schnitt, Flugkamera, Kamerapunkten und `--headless --screenshot`. 3.1b umgesetzt (Notiz 0035): Grundfläche je Objekttyp und optionale Pose je Objekt im Content, automatische Platzierung an den Wänden in `city_graybox` (213 Posen in `mini`, davon 31 aus dem Content), Validator-Regeln 5 und 10 aus der Geometrie in `city_headless --validate`, Kollider-Beschreibung mit Rampen statt Stufen und statische Avian-Kollider; `city_view` zeigt Möbel als Quader mit Vorderkante, Slot-Marker (`N`) und Kollider (`G`). Seit #207 stehen dort die Modelle aus `assets/` (Notiz 0055), auch für die Türblätter, ohne GLB oder mit `--kaesten` die Quader; dazu Kulisse ohne Funktion (Notizen 0075, 0083 und 0090) und Schichtmaterial auf allen Flächen (Notiz 0069). Stockwerk 3,0 m ist festgelegt (Peter, 2026-12-21, F4, Notiz 0033); mit Möbel- und Türmodellen gemessen am 2026-12-26 (`docs/perf/m3.md`). Vorläufig, Fragen an Peter: H-Schild auf dem Dach, Leuchtendes immer an, Sitzende stecken im Sofa, grobe Schatten, Messung mit Quadern zählt nicht. Offen: Peters Urteil zum Aussehen (#207) | [H] Geometrie-Tests / [P] Ansicht |
| 3.2 | `city_nav_grid`: Raster-Navigation pro Raum hinter `NavBackend`, deterministisch; Portale = Türen – umgesetzt (Notiz 0036): Crate `city_nav_grid` mit Zellraster 0,1 m in ganzen mm, Erosion mit Scheibe, A\* mit festem Tie-Break, Glättung über Supercover-Sichtlinie und `nearest_walkable`; `city_graybox::nav_input` liefert je Ort eine Kachel mit Schwellen, Treppenrampen und Podest sowie die Portalpunkte (Treppe oben als festes Stück); Abnahmetests auf `mini` mit Möbeln, Bau aller Kacheln (heute 76) im Release ≈ 10 ms, unter Last bis 21 ms (Ziel < 50 ms). P1–P3, der Restabstand und die 50-ms-Grenze in CI sind bestätigt (Peter, 2026-12-22) | [H] |
| 3.3 | Brücke in `city_view`: Simulation als Bevy-Ressource, feste Ticks pro Frame nach Zeitfaktor, Interpolation, Events → Render-Entities – umgesetzt (Notiz 0034): `city_view` lädt Content und Szenario, rechnet `SimWorld` als Ressource mit ganzzahligem Akku in `Update` (nicht `FixedUpdate`), Tasten 1–5 senden `SetTimeScale`, Leertaste pausiert, Max in 8-ms-Stücken; Start mit `--beobachter` Di 03:30 bei 5×, sonst im Spiel (4.1); Figur, ohne gebaute Modelle Kapsel, je `AgentId` als Render-Entity; `--shots` mit Serie „Bäcker-Morgen“ (`crates/city_view/shots/m3.txt`); Tests `clockwork_counts_ticks`, `bridge_ticks_match_headless`. Von Peter abgenommen (2026-12-24, #118). Offen: Aufnahmen in CI nach F3 (`drain_task_events` brauchte 3.4 nicht, der Körper folgt dem Zustand) | [P] |
| 3.4 | NPCs als Kapseln mit Blickrichtung und Tätigkeitsbeschriftung; Bewegung in LOD 0 über `city_nav_grid` – vorgezogen mit 3.3: Kapseln mit Nase und Rollenfarbe, Beschriftung „Vorname · Tätigkeit“ (Bevy-UI, bis 40 m, verdeckt durch Wände) in LOD 2 über `city_scene`. Seit #210 sind es animierte Figuren, Kapseln nur noch ohne gebaute Modelle oder mit `--kapseln` (Notizen 0054 und 0056). Vorarbeit #115 (Notiz 0039): Wegkosten über Außenabschnitte von höchstens 22 m (Straße in drei, Hof in zwei Abschnitten) und Treppen mit der Lauflänge der Podesttreppe (6,5 m je Stockwerk); nachkalibriert mit Wasserhahn und Toilette im Kiosk-Lager (Schichtzeit der Verkäufer aus Haus B). Bewegung in LOD 0 umgesetzt (Notiz 0037): Körper in ganzen mm (`Body`, `LegPath`) auf Wegen aus `city_nav_grid` durch Türen, über Treppen, zum Slot und in der Schlange; die Ankunft bestimmt weiter die Simulation (Ablauf gleich LOD 2, Hashes ohne LOD 0 unverändert), Tempo-Klemme 32 bis 120 mm je Tick (bei 1:15 sind das 0,96–3,60 m/s); vorläufig, Frage an Peter: Untätige gehen vom Slot zum Standpunkt und blicken dort wie in LOD 2, Quader mit Steh-Slot im Inneren (Dusche, Haltestelle) sind durchscheinend; `city_headless --nav grid`, Abnahmetests `city_headless/tests/lod0.rs` (alle 160 Kanten 0,78–2,47 m/s, bei 1:12 gemessen). Wer in LOD 0 kommt, entscheidet 3.5. Serie „Bäcker-Morgen“ in LOD 0: `crates/city_view/shots/m3-lod0.txt` (20 Bilder). Seit #158 hält vor der Tür, wer nicht hinein darf. Offen: die vorläufigen Lesarten, Peters Abnahme des Umkehrens (#158) | [H] Bewegung / [P] Ansicht |
| 3.5 | Zwei LOD-Stufen nach Abschnitt 2.1 mit Auf- und Abstufen; Wechsel nur aus Intents (`PlayerPose`, `SetFocus`, `SetTimeScale`); Hash-Test über einen Zeitfaktor-Wechsel – in der Simulation umgesetzt (Notiz 0040): Zuweisung je Tick aus Pose, Fokus und Zeitfaktor, Spanne 35/45 m, Budget 80, Aufstufen am Slot und mitten auf der Kante, kein Ereignissprung mit Fokus; Intents in Szenarien, `city_headless --replay`, Kennzahlen im Bericht, Stufe je Agent im Monitor. Abnahmetests `city_headless/tests/lod_fokus.rs` (Kamerafahrt 04:00–08:00 mit Wechsel auf 5× und zurück: zwei volle Läufe, ein Sprunglauf und das Replay mit gleichen Hashes). In `city_view` liegt der Fokus am Auge des Spielers, beim Beobachter am Verfolgten oder dort, wo er hinsieht; das Overlay zeigt die Zahl der Bewohner in LOD 0. Vorläufig, Frage an Peter: Ein Haus wechselt erst beim Betreten und ohne Spanne an der Wand, das Maß „unter 1 m“ beim Aufstufen unterwegs, spätes Aufstufen kurz vor der Ankunft, Fokus am Blickpunkt statt unter der Kamera | [H] |
| 3.6 | Festhänger-Erkennung Stufen 1 (Ausweichpunkt) und 4 (Neuplanung/Abbruch); Stufe 3 (Durchgleiten) ist im MVP der Normalfall, weil Agenten nicht miteinander kollidieren – umgesetzt (Notiz 0042): Unerreichbare Ziele werden höchstens 1 m versetzt, Festhänger (Ersatzstrecke, Abgleich, über 360 Ticks zu spät) gezählt und mit Ort im Monitor gezeigt, Untätige weichen in LOD 0 auf freie Ruhepunkte mit 0,6 m Abstand aus. Wer nach einem Abbruch auf der Kante nichts zu tun hat, geht nach höchstens 48 Ticks heim (1,6 s bei 1×). Szenario `lod0_3_tage` mit `NoUnreachable` und `NoStuckBodies` in CI, auf den Seeds 1–36 erfüllt. Stufe 4 bleibt die der Simulation (Notiz 0008). Kein Wächter und kein Abbruch aus LOD 0 (von Peter festgelegt). Vorläufig, Frage an Peter: Zähler außerhalb des Hashs, Abstand der Untätigen | [H] |
| 3.7 | First-Person-Controller mit Avian in `city_physics` (Treppen, Türrahmen); Pose → `PlayerPose`-Intent – umgesetzt (Notiz 0041): Kapsel 0,6 × 1,75 m mit 1,875 / 3,75 m/s, `Tab` oder `--fp`, je Tick eine Pose bei 1×, Gelände mit Kollider; Lauf-Tests ohne Fenster über alle 7 Treppen und 61 Öffnungen von `mini`; `--record DATEI` schreibt die Fahrt für `city_headless --replay` auf. Wände um die Treppen statt eines Absturzes an Treppenloch und Podest (Peter, 2026-12-22, Notiz 0033). Von Peter abgenommen, mit aufgezeichneter und ohne Abweichung nachgespielter Fahrt (2026-12-24, #122) | [P] |
| 3.8 | Raycast-Interaktion mit Fadenkreuz und Kontexthinweis; Türen öffnen – Hinweis und Türblätter umgesetzt (Notizen 0035 und 0041): In First-Person nennt das Fadenkreuz bis 2 m das Möbel, im Spiel mit allem, was der Spieler damit tun kann (4.2); die 61 Türen von `mini` gehen vor Bewohnern auf und danach zu, ohne Einfluss auf ihren Ablauf. Der Spieler öffnet und schließt sie seit Notiz 0068 mit `E`, geschlossene halten ihn auf; Ladentüren zur Straße gehen von selbst auf. Seit #207 zeigen sie je Art ein Modell (Wohnungstür, Zimmertür, Tür mit Glas; Notiz 0055). Vorläufig, Frage an Peter: Tempo und Aussehen der Türen, Türblätter sperren den Hinweis, auch die mit Glas. Zugangssperren umgesetzt (Notiz 0043): Der Spieler kommt nur hinein, wo er als Mieter der Bruchbude hinein darf (höchstens 22 der 61 Türen sind zu, mit dem Zugang des Spieler-Agenten neu gemessen); mit Spieler seit 4.1 immer an (Peter, 2026-12-21), `--locks` und `K` entfallen. Vorläufig, Frage an Peter: Hinaus kommt er überall, und eine gesperrte Tür kann noch kurz offen aussehen. Türen und Sperren von Peter abgenommen (2026-12-24, #123) | [P] |
| 3.9 | Beobachterkamera (Bevy-Flugkamera) und Debug-Overlay (Ticks, LOD, Agent unter Fadenkreuz) – vorgezogen: Flugkamera mit Kamerapunkten (3.1a), Folgekamera `folge:NAME` und Overlay mit Uhr, Zeitfaktor, Zählern, Tick und FPS (3.3), Zahl der Bewohner in LOD 0 (3.7). Seit #124 mit Bildrate (Mittel und 1-%-Tief über 10 s) und Festhängern; die Werte öffnet `F7`, die Tastenliste `H`, Aufteilung von Peter abgenommen (2026-12-23); der Bewohner unter der Maus oder im Fadenkreuz bekommt ein Feld (Rolle, LOD, Task, nächster Ort, Ziel) und seinen Weg als Linie, `F` folgt ihm. Messung der Bildrate vorbereitet: `city_view --messen` fährt die vier Gate-Szenen und eine mit allen in LOD 0 je 60 s ab und schreibt eine Tabelle (`docs/compat.md`). Festgelegt (Peter, 2026-12-22): Das 1-%-Tief ist das Mittel der langsamsten 1 % aller Bilder; das Notebook darf das Gate vorläufig erfüllen, die Messung am PC folgt bis zum MVP; gemessen wird mit festem Licht und Schatten, Tageslicht später zusätzlich. Vorläufig, Frage an Peter: Eine Szene, deren Fenster nie den Fokus bekam, zählt mit Vermerk. Vorläufig, Fragen an Peter: `V` statt `F` für ein Stockwerk tiefer, Platz und Wortlaut des Felds, Farbe der Linie, `L` schaltet Feld und Linie mit den Namen ab, Zeigen am Touchpad, der Zeiger zählt beim Folgen bis 2 s nach einer Bewegung. Gemessen am 2026-12-23 auf Peters Notebook (Radeon 890M, 2880 × 1800): alle vier Gate-Szenen erfüllt, 1-%-Tief 69 bis 117 FPS, mit allen Bewohnern in LOD 0 113 (`docs/perf/m3.md`). Von Peter abgenommen (2026-12-24, #124). Offen: Messung am PC (4.14) | [P] |
| 3.10 | Spike Raum-Zeit-Skala am Graubox-Gehweg: 1:10, 1:12, 1:15; Entscheidung 0038 – verglichen im Spiel (Notiz 0038): `city_view --x1 20\|24\|30` und Taste `X`, Verhältnis und Gehtempo im Overlay, Testweg in `docs/compat.md`. Festgelegt (Peter, 2026-12-23), vorerst: Bei 1× gilt 1:15, also 30 Ticks je Echtsekunde, Gehen 1,875 m/s, Rennen 3,75 m/s; die Simulation bleibt, wie sie ist. Vorläufig, Fragen an Peter: 5×, 20× und 120× sind Vielfache davon, `--x1` und `X` bleiben vorerst. Der Blick mit Animationen ist erfolgt, das Gehtempo bleibt (Peter, 2026-12-24, Notiz 0054) | [P] |
| 3.11 | Tageslicht: Sonnenstand nach Uhrzeit, Innenräume abgedunkelt – Fenster in den Außenwänden und Tageslichtanteil je Raum umgesetzt (Issue #126, Notiz 0033): 119 Fenster in 62 von 65 Räumen von `mini`, nur in der Ansicht als Löcher mit Scheiben. Sonnenbahn, Regel für das Raumlicht und die Zuordnung der Flächen zu Räumen stehen als reine Funktionen (Notizen 0033 und 0034). In der Ansicht umgesetzt (Notiz 0044): Sonne mit Schatten, Himmel und Raumlicht folgen der Uhr; `--licht fest` und Taste `T` zeigen das Arbeitslicht, Serie `shots/licht.txt`, `--messen licht`. Festgelegt (Peter, 2026-12-22): Standard ist Tageslicht mit rund 10 % Restlicht in der Nacht, Schlafende zählen nicht als Belegung, Raumlicht an unter 150 ‰. Vorläufig, Frage an Peter: Datum, Breite und Mittag um 12:00, Tafel und Maklerbüro als Läden, Ladenlicht nach Öffnungszeiten, Licht auf Treppen, Tageslichtanteil außerhalb der Simulation, alle Farben und Helligkeiten, Überblenden der Lampen und ihr Nachleuchten im Zeitraffer (Issue #196), Arbeitslicht bei „Max“, längerer Schatten verborgener Dächer. Von Peter im Fenster abgenommen (2026-12-23). Gemessen: 4 bis 5 % langsamer im Mittel, im 1-%-Tief kein Unterschied (`docs/perf/m3.md`) | [P] |
| 3.12 | Umgesetzt (#127, Notizen 0089 und 0092): Lose Gegenstände als Props an ihrer Simulations-Pose (Modelle aus `assets/sources/props/clutter`), im Fadenkreuz mit Kontexthinweis; Pfandautomat mit dem Modell aus #81 (`props/shop/deposit_machine`). LOD 0: NPCs gehen zur Pose eines Gegenstands und legen vor den Füßen ab; ungültige Posen (Möbel, Türöffnung) werden deterministisch auf den nächsten gültigen Punkt versetzt. Nach 2.15 und 3.4, nicht im M3-Gate | [H] LOD 0 / [P] Ansicht |

**Gate:** Der Morgen eines Bäckers (aufstehen, Bad, Weg zur Bäckerei, Arbeit
an der Theke) ist mit Kapseln in 3D nachvollziehbar und in First-Person
begehbar · 3 Spieltage ohne Abbruch wegen „Ziel unerreichbar“ · Determinismus
mit aufgezeichneter Kamerafahrt und Zeitfaktor-Wechsel grün · 60 FPS ·
Zeitfaktor entschieden (vorerst 1:15, Peter, 2026-12-23).

---

### M4 – Spieler als Mieter → **MVP-Mieter** (groß)

Ziel: Das Spiel ist als Mieter spielbar. Reduzierte Fassung von Phase 4.

| Nr. | Aufgabe | Art |
| --- | --- | --- |
| 4.1 | Spieler-Agent in der Simulation: Bedürfnisse, Status-Effekte, Inventar, Konto, Mietvertrag der Bruchbude; Startausstattung aus `balance.ron` – umgesetzt (Notiz 0050): Agent mit eigenem Haushalt, Kasse, Vorrat und Bedürfnissen über das Szenario-Feld `player`, Ort aus der Pose, Szenario `spieler_8_tage`; ohne das Feld bleiben alle Hashes gleich. Mietvertrag der Bruchbude mit Miete, Mahnung und Räumung wie bei allen, Status-Effekte wie bei allen, lesende Schnittstelle für die Ansicht. `city_view` beginnt ohne Optionen als Spieler am Montag 07:00 in der Wohnung, mit seinem Zugang an den Türen; `--beobachter` zeigt das Viertel ohne ihn, Messungen und Aufnahmen laufen ohne ihn, außer Serien mit der Zeile `spieler`. Handeln in der Ansicht: 4.2. Offen: Peters Rundgang (#163). Vorläufig, Frage an Peter: 250 € und 3 Portionen zum Start, Sozialleistung ohne Wohnkostenanteil, die KI kündigt nie für ihn, keine Folge leerer Bedürfnisse | [H] |
| 4.2 | Spieler-Interaktionen über denselben Vertrag; automatischer Modus für alle – umgesetzt (Notiz 0050): `ChooseInteraction` läuft als Task mit einem Schritt über denselben Vertrag, Intent `AbortInteraction`, Antwort mit Grund (`drain_player_events`), Auswahl für das Fadenkreuz (`player_options`); Kochen braucht eine Zutat. Einkaufen mit Kasse: Ware nehmen, anstehen, bezahlen, Rückgabe genau einmal bei Abbruch, Weggehen, Ladenschluss und Untätigkeit; `CompleteInteraction` für die aktive Ausführung; Preis und Dauer in der Auswahl. In der Ansicht wählt er am Möbel im Fadenkreuz mit `E`, `Q` und `F`, mit Preis, Dauer, Grund, Fortschritt und Meldungen; eine Fahrt nur mit Tasten spielt `city_headless` ohne Abweichung nach. Bilder: Serie `crates/city_view/shots/spieler.txt` (9 Bilder). Vorläufig, Frage an Peter: Tasten, 1× beim Anstehen, eine neue Wahl ersetzt die laufende nicht, Weggehen bricht ab, Warten am Tresen wie ein Bewohner | [H] |
| 4.3 | HUD: Uhrzeit, Geld, Bedürfnisse, aktive Interaktion mit Fortschritt; Overlay mit Nachrichten (Mahnung, Lohn, Defekt) – umgesetzt (Notiz 0057, Lohn und Schicht Notiz 0063). Simulation (Teil A): Postfach als Zustand mit acht Arten, Intents `ReportDefect` und `MarkMessagesRead`, lesende Schnittstelle, `landlord_a` „sparsam“ (20 h), Szenario `heizung_startwohnung` für Kriterium 9 in CI. Anzeige (Teil B): Bedürfnisse als Balken, Status-Effekte mit Restdauer, Einblendung bei neuer Post, Postfach auf `P` mit Miete und „Mangel melden“, ganz mit der Tastatur; Entwicklerzeilen nur hinter `F7`. Bilder: Serie `crates/city_view/shots/anzeige.txt` (10 Bilder). Offen: Peters Abnahme an einem Spieltag. Vorläufig, Frage an Peter: Taste `P`, Balken statt Zahlen, Schwellen für knapp und kritisch, melden von überall, höchstens 50 Nachrichten, mehr Erkältungen im gebrauchten Viertel und selten eine Reparatur nach mehr als 72 h | [P] |
| 4.4 | Zeitraffer: Warten (bis 20×), Schlafen (bis 120× mit Ereignissprung), automatisches Ende bei Ereignissen – umgesetzt (Notiz 0059): Intent `SetLapse` mit Ziel oder Wecker; er endet auf den Tick genau am Ziel, bei Mahnung, Kündigung, Räumung, Defekt in der Wohnung, vor der Schicht, am Ende einer Tätigkeit und bei einem kritischen Bedürfnis; im Autopilot nur bei Post, Defekt, Ziel und Schicht. In der Ansicht Kasten „Warten“ auf `R` und „Schlafen“ mit `E` am Bett, der Grund steht unter dem Kompass. Bilder: Serie `crates/city_view/shots/zeitraffer.txt` (6 Bilder). Issue von Peter zum Schließen freigegeben (2026-12-31). Vorläufig, Frage an Peter: Schwelle für kritische Bedürfnisse, Weckzeit 07:00, Tasten, welche Post ihn beendet, 120× nur im Schlaf | [H] Regeln / [P] Gefühl |
| 4.5 | Autopilot: NPC-AI steuert den Spieler-Agenten; Testspieler headless – Autopilot umgesetzt (Teil A, Notiz 0058): Intent `SetAutopilot`, Entscheidungen wie ein Bewohner ohne Arbeit, Umschalten mitten im Tun, Körper in LOD 0, Szenario `autopilot_8_tage`, Monitor; in der Ansicht Taste `O`, Tätigkeit unter der Uhr, die Kamera folgt dem Körper. Bilder: Serie `crates/city_view/shots/autopilot.txt`. Testspieler umgesetzt (Teil B, Notiz 0065): Ohne Stelle bewirbt sich der Autopilot in der Bäckerei, nach eigener Kündigung nicht mehr; Szenario `testspieler` (15 Tage, Seeds 1–3) lebt von Lohn und Gelegenheitsjobs und zahlt beide Mieten, auch allein mit der Stelle, dazu drei Erwartungen an den Spieler und seine Kennzahlen im Report. Offen: Peters Abnahme (springt nicht, erklärt sich im Monitor). Vorläufig, Frage an Peter: Taste `O`, was ihn ausschaltet, `Tab` schaltet nichts um, freier Blick, er kündigt die Wohnung nie | [H] |
| 4.6 | Feste Stelle als Aushilfe in der Bäckerei: Bewerbung, Schichtplan, Lohn, Verwarnung bei Fehlzeit – umgesetzt (Notiz 0063): bewerben und kündigen an der Theke, Mo–Fr 07:00–13:00, Lohn nach Anwesenheit montags 08:00, drei Verwarnungen, dann sieben Tage Sperre; Personalrechte nur um die Schicht herum; unbesetzt ändert die Stelle nichts, die Laufkundschaft der Bäckerei steigt auf 290 € am Tag. Autopilot geht zur Schicht, der Zeitraffer hält davor und zum Beginn. Vorlagen `bewerbung` und `schichtbeginn`, Szenario `aushilfe_8_tage` in CI. Bilder: Serie `crates/city_view/shots/stelle.txt`. Issue von Peter zum Schließen freigegeben (2026-12-31). Der Bonus kam mit 4.7, die Vertretung mit 4.8. Vorläufig, Frage an Peter: alle Zahlen, Lohn gegen Sozialleistung, Anwesenheit im ganzen Betrieb, Verwarnungen verfallen nicht | [H] |
| 4.7 | Aktives Kassieren: Artikel scannen, Wechselgeld; Ergebnis innerhalb der Vertragsgrenzen – umgesetzt: Teil A, der Prototyp (Notiz 0061), und Teil B, die Schicht mit Lohnbonus (Notiz 0076). Vorlage `scenarios/start/kasse_uebernehmen.ron` gibt dem Spieler Theke 1 im Kiosk; scannen, Betrag nennen, Wechselgeld mit den Pfeiltasten, `K` gibt ab, ohne Zeitlimit, die Schlange wartet (Notiz 0066, aus Peters Spieltest), der Rest läuft mit 20× nach. Gebucht wird immer der Preis. Bilder: Serie `crates/city_view/shots/kasse.txt`. In der Schicht bringt richtiges Wechselgeld bis zu 10 % mehr Lohn, ohne Abzug, mit `K` oder Autopilot keinen Bonus (festgelegt, Peter, 2026-12-31). Offen: Peters Abnahme mit zehn Kunden und je einer Schicht von Hand und im Autopilot (#169). Vorläufig, Frage an Peter: Rückgeld wird angezeigt, Abzüge, Tasten, Personal ablösen | [P] |
| 4.8 | Gelegenheitsjobs am Schwarzen Brett (Kisten schleppen, kleine Reparatur) – Teil A umgesetzt (Notiz 0064): Brett im Gemeindezentrum, von 04:00 bis 20:00 höchstens ein Job jeder Art, nur für den Spieler; sechs Kisten vor dem Kiosk ins Lager (nur Verpackung, die Lieferung läuft wie bisher), ein gemeldeter leichter Mangel statt des Handwerkers, je 20 € sofort, eigene Zeile `gelegenheitsjobs` im Report. Ohne Spieler bleibt jeder Hash gleich. Autopilot nimmt Jobs an, die Schicht geht vor. Vorlage `kistenjob`, Szenario `gelegenheitsjobs_8_tage` in CI. Bilder: Serie `crates/city_view/shots/jobs.txt`. Seit Notiz 0066 nimmt der Spieler Kisten von Hand sofort auf; Brett, Regal und Kisten haben Modelle. Teil B umgesetzt (Notiz 0094): Fällt das ganze Personal eines Betriebs durch Krankheit oder Auszug aus, kommt eine Tagesaushilfe aus den Arbeitslosen; der Spieler kann die Schicht am Brett übernehmen. Zeilen `vertretung_schichten` und `vertretung_lohn_cent` im Report, Szenario `vertretung_28_tage` in CI, ohne Ausfall bleibt jeder Hash gleich. Offen: Peters Abnahme. Vorläufig, Frage an Peter: alle Zahlen, Kisten als Verpackung, welche Mängel als klein gelten, keine Folgen fürs Nichtkommen | [H] |
| 4.9 | Spieler-Mahnwesen, Räumung, Notunterkunft, Tafel – „keine Sackgassen“ – umgesetzt (Notiz 0070): Rückstand im Postfach zahlen, volle Zahlung rettet die Wohnung bis zur Räumung (festgelegt, Peter, 2026-12-31); danach Notunterkunft, Tafel mit fertigen Portionen, Jobs, eigene Sachen im Karton und die alte Wohnung wieder mieten am Schwarzen Brett. Szenario `raeumung_spieler` (Kriterium 8) in CI, Vorlage `tag_vor_der_raeumung`. Offen: Peters Abnahme (#171). Vorläufig, Frage an Peter: fünfzehn Punkte in Notiz 0070 | [H] |
| 4.10 | Speichern/Laden (`city_save`, Version 1), Autosave pro Spieltag, Rundreise-Test – Teil A umgesetzt (Notiz 0051): Speicherstand Version 1 mit dem ganzen Zustand, `city_headless` speichert, setzt fort und legt je Spieltag einen Autosave auf drei Plätze, Rundreise über alle Szenarien in CI. Teil B umgesetzt (Notiz 0074): `city_view` hat Startmenü mit Namen, Schnellspeichern (`F8`), Liste der Stände (`F9`), Menü (`F10`), Autosave je Spieltag und Ladebericht; Schließen speichert (festgelegt, Peter, 2026-12-31). Offen: Peters Abnahme (#172). Vorläufig, Frage an Peter: vierzehn Punkte in Notiz 0074, dazu drei in Notiz 0051 | [H] |
| 4.11 | Intent-Log und Replay-Abgleich über Zustands-Hashes (ohne Viewer) – umgesetzt (Notiz 0071): Start aus dem Speicherstand, Abweichung auf den Tick, Fehlerpaket; `city_view` schreibt im Spiel immer mit, ab jedem Stand ein Protokoll. `--record` setzt noch keine dichten Hashes. Vorläufig, Frage an Peter: neun Punkte in Notiz 0071 | [H] |
| 4.12 | Tagesrückblick nach dem Schlafen (Einnahmen, Ausgaben, Ereignisse) – umgesetzt (Notiz 0062): Summen je Art im Kontenbuch, von Aufwachen zu Aufwachen nach zusammen mindestens vier Stunden Schlaf, höchstens einmal je Tag und frühestens um 04:00 (Notiz 0066), jede Buchung und jede Nachricht in genau einem Rückblick, der letzte nach dem Auszug. In der Ansicht eine Seite, die Zeit steht, jede Taste schließt; im Postfach `B` zum Nachlesen und `U` zum Abschalten. Bilder: Serie `crates/city_view/shots/rueckblick.txt` (2 Bilder). Issue von Peter zum Schließen freigegeben (2026-12-31). „Nächste Schicht“ steht seit 4.6 darin. Vorläufig, Frage an Peter: Grenze vier Stunden, ganze Seite, Tasten, nicht im Autopilot | [P] |
| 4.13 | Szenario-Start „Tag 5, 18:00“ zum schnellen Testen einzelner Situationen – umgesetzt (Notiz 0060): Feld `start` im Szenario, das Viertel rechnet ohne den Spieler bis dahin, dann zieht er mit Geld, Vorrat, Bedürfnissen, Status-Effekten, Rückstand mit Mahnstufe, Ort und Autopilot aus dem Szenario ein; ein Startweg für Runner und Ansicht, auch für das neue Spiel. Neun Vorlagen (eine zum Kassieren, Notiz 0061, zwei zur Stelle, Notiz 0063) in `scenarios/start/`. Die Stelle ist ein Startwert (`job`). Issue von Peter zum Schließen freigegeben (2026-12-31). Vorläufig, Frage an Peter: Bedürfnisse am ersten Morgen, volle Miete nach spätem Start, `--day` verschiebt den Einzug | [H] |
| 4.14 | Spieltest-Protokoll (3 Spieltage), Befunde in `docs/playtests/` – vorbereitet: Ablauf, Checkliste, Gate-Tabelle und Vorprobe auf den Seeds 1–10 in `docs/playtests/README.md`. Offen: Peters Spieltest, die Handproben und die Messung auf dem Windows-PC | [P] |
| 4.15 | Pfand sammeln als Spieler – umgesetzt: Teil A, die Regeln (Notiz 0081), und Teil B, die Ansicht (Notiz 0089); offen ist Peters Handprobe: Intent `UseItem` (Aufheben, Ablegen mit Ablagepose, Wegwerfen, Umlagern zwischen Hand und Tasche), Mülleimer durchsuchen, Leergut in der eigenen Wohnung lagern, Pfandautomat; gehaltener Gegenstand vor der Kamera; Autopilot sammelt Pfand; ein NPC-Flaschensammler in `mini.ron`; Szenario mit Sammler und Autopilot-Sammler: Anteil des Spielers am Leergut mindestens 40 % | [H] Regeln / [P] Gefühl |

**Gate:** alle Abnahmekriterien **MVP-Mieter** (Abschnitt 1).

---

### M5 – Vermieter-Schnitt → **MVP-Vermieter** (mittel)

Ziel: Der Schritt vom Mieter zum Eigentümer ist einmal vollständig spielbar.

| Nr. | Aufgabe | Art |
| --- | --- | --- |
| 5.1 | Maklerbüro (aus M1) mit festem Angebot für Haus C: Kaufpreis und vorgegebene Finanzierung (feste Wochenrate) – umgesetzt (Notiz 0093, dort auch die Aufteilung von M5 in Pull Requests): Angebot per Post und am Aushang, sobald 1.320 € in der Kasse sind; 4.000 € Kaufpreis, 1.000 € Anzahlung, 8 % Nebenkosten, dann 30 Wochen zu 100 € an den Verkäufer. Nach der dritten offenen Rate geht das Haus ohne Restschuld zurück. Vorlage `start/makler.ron`. Vorläufig, Frage an Peter: acht Punkte in Notiz 0093 | [H] |
| 5.2 | Eigentumsübergang: bestehende Mietverträge, Konten, Grundsteuer – umgesetzt (Notiz 0093): Verträge, Rückstände, Kautionsanspruch und offene Mängel gehen mit dem Kauf über, ab dem nächsten Montag fließen Miete, Nebenkosten, Grundsteuer und Rate. Ohne Spieler bleibt jeder Hash gleich. Szenario `hauskauf_29_tage` in CI | [H] |
| 5.3 | Reparatur in eigenen Gebäuden: selbst (automatisch, Werkzeug und Ersatzteil aus dem Kiosk) oder Handwerker-Auftrag – umgesetzt (Notiz 0097): Mängel kommen als Post, im Postfach wählt er den Handwerker, der danach eine Rechnung mit drei Tagen Frist schreibt, oder `J` für selbst. Leere Wohnungen darf er betreten und findet Mängel dort nur selbst. Der Autopilot bestellt, sobald das Geld reicht. Neun Punkte festgelegt (Peter, 2027-01-01), zwei vorläufig, siehe Notiz 0097 | [H] |
| 5.4 | Inserat, Bewerber-Generator aus der Außenwelt, Auswahl im Nachrichten-Overlay, Mietvertrag, Einzug – umgesetzt (Notiz 0098): Der Spieler inseriert leere Wohnungen in seinem Haus, täglich melden sich 0 bis 4 Haushalte, nach der Zusage zieht einer am Montag um 18:00 ein und zahlt Kaution und erste Woche. Szenario `vermietung_29_tage` in CI. Im Spiel öffnet `M` Wohnungen und Bewerber im Vergleich. Alle Fragen dazu sind entschieden | [H] / [P] |
| 5.5 | Mängelmeldungen der Mieter an den Spieler; Mietminderung und Auszug bei Vernachlässigung – umgesetzt (Notizen 0097 und 0100): Meldung, Minderung, Warnung vor dem Auszug, Kündigung und Auszug kommen als Post. Die Regeln sind die von Notiz 0047. Test `mieter` in CI, fünf Seeds über sechs Wochen. Zwei Punkte festgelegt (Peter, 2027-01-01), zwei vorläufig, siehe Notiz 0100 | [H] |
| 5.6 | Beschleunigtes Profil `content/balance_mvp.ron` (erstes Haus in rund 7 Spieltagen) – umgesetzt (Notiz 0099): Es ändert nur die Anzahlung (0 statt 1.000 €), der Testspieler kauft auf den Seeds 1–8 an Tag 8. Wählen mit `--balance mvp` oder im Szenario; Szenario `balance_mvp_29_tage` in CI. Was von den Mieten bleibt, zählt gegen die Sozialleistung (Test `leistung`). Anzahlung, Nebenjobs und Anrechnung hat Peter am 2027-01-01 festgelegt | [H] |
| 5.7 | Szenario „Vom Mieter zum Vermieter“ headless mit Autopilot und beschleunigtem Profil – umgesetzt (Notiz 0104): `mieter_zum_vermieter_36_tage` in CI, dazu ein Test auf den Seeds 1–8. Ab Spielstart ohne Haus: Kauf an Tag 8, Einzug in C3 an Tag 15, eine Reparatur auf Rechnung, vier Mieten. Kauf, Inserat und Zusage stehen in `intents`, der Autopilot entscheidet sie nicht | [H] |
| 5.8 | Szenario „Vernachlässigtes Haus“ und „Gepflegtes Haus“ – umgesetzt (Notiz 0103): 56 Tage mit demselben Haus und derselben kaputten Heizung. Vernachlässigt kündigt der Mieter an Tag 12 und zieht an Tag 19 aus, gepflegt bleibt er. Beide Szenarien und Test `hauspflege` in CI, Seeds 1–5. Ohne Stelle kostet Vernachlässigung nur 173 €; so lassen (Peter, 2027-01-02) | [H] |
| 5.9 | Spieltest der Kauf- und Vermietungsstrecke ab Szenario-Start | [P] |

**Gate:** alle Abnahmekriterien **MVP-Vermieter** (Abschnitt 1).

## 4. Querschnitt in allen Meilensteinen

- **Determinismus:** Jede neue Mechanik kommt mit Hash-Test; Systeme mit
  reihenfolgeabhängigen Ergebnissen arbeiten zweiphasig und sortiert nach ID.
- **Szenario-Erwartungen:** Die festen Erwartungen des Projektplans werden in
  `city_headless` als Prüfungen umgesetzt, sobald das betroffene System existiert.
- **Erhaltung:** Geld bewegt nur die Buchungsfunktion, Gegenstände nur die
  Ortsfunktion. Geld- und Warenerhaltung gelten für jede neue Mechanik und werden
  über Zähler im Zustand geprüft, nicht über Debug-Protokolle.
- **Monitor zuerst:** Jede neue Mechanik bekommt eine Ansicht oder Kennzahl im
  Monitor, bevor sie in 3D sichtbar wird.
- **Benchmarks:** `cargo bench -p city_sim` ab M1 bei jedem Meilenstein,
  Ergebnisse in `docs/perf/`.
- **Spieltage sind teuer:** Ein Spieltag dauert 1,6 Echtstunden. Abnahmen in
  Spielzeit laufen deshalb headless mit Autopilot; manuelle Spieltests nutzen
  Szenario-Starts (4.13) und Speicherstände.

## 5. Arbeitsweise mit Claude Code

1. Pro Meilenstein wird die Aufgabenliste als GitHub-Issues angelegt (ein Issue
   pro Aufgabe, Label `M1` … `M5`, `[H]`/`[P]`). Cloud-Sitzungen erreichen
   GitHub über die REST-API (`gh api`), nicht über GraphQL.
2. Eine Aufgabe = ein Branch = ein Pull Request mit grüner CI.
3. [H]-Aufgaben setzt Claude Code vollständig in der Cloud um; [P]-Aufgaben
   werden in der Cloud implementiert und kompiliert und von Peter lokal abgenommen.
4. Architekturentscheidungen als Notiz in `docs/decisions/`.
5. Am Gate: Abnahmekriterien abhaken, Profiling, `docs/compat.md` und diesen
   Plan aktualisieren.

## 6. Risiken mit Blick auf das MVP

| Risiko | Gegenmaßnahme im MVP |
| --- | --- |
| Umfang wächst | Nicht-Ziel-Liste oben; zweistufiges Gate; neue Ideen in `docs/ideen.md` |
| Wirtschaft kippt | Geld-Erhaltung als proptest ab M2; Jahreslauf in CI; Tafel und Sozialleistung als Netz |
| Raster-Navigation reicht nicht für 3D | Nur rechtwinklige Graubox-Räume im MVP; `NavBackend` erlaubt späteren Tausch |
| Spielgefühl erst spät prüfbar | M3 parallel zu M2 starten; Kassieren als erste aktive Interaktion früh prototypen |
| Abnahmen kosten Echtzeit | Autopilot-Testspieler, Szenario-Starts, beschleunigtes Balancing-Profil |
| Fensterprogramme nur lokal prüfbar | [P]-Aufgaben klein halten, Logik dahinter headless testbar machen |

## 7. Getroffene Entscheidungen

Am 2026-12-09 freigegeben:

| Entscheidung | Ergebnis |
| --- | --- |
| MVP-Schnitt wie oben | angenommen (Entscheidung 0003) |
| Navigation im MVP | `city_nav_grid` als eigene Rasterlösung (0004) |
| Grafikstil im MVP | Graubox; endgültiger Stil nach dem MVP (0005) |
| Kauf des ersten Hauses | festes Makler-Angebot mit vorgegebener Finanzierung statt Bankkredit (Teil von 0003) |
| Einstieg in M3 | parallel zu M2, sobald M1 abgenommen ist |

Am 2026-12-16 ergänzt:

| Entscheidung | Ergebnis |
| --- | --- |
| Pfand sammeln im MVP | aufgenommen: Simulation in M2 (2.15), Darstellung in M3 (3.12), Spieler in M4 (4.15); Handel und Trödelladen bleiben draußen. Verbindlich ist die Schnitt-Tabelle (Entscheidung 0003) |

Am 2027-01-01 ergänzt (Peter):

| Entscheidung | Ergebnis |
| --- | --- |
| Neue Orte nach dem MVP | ja, nach dem Vermieter-Teil (M5); zuerst die Kneipe |
| Hausbesetzer: Leute wohnen wild in leeren Gebäuden, vielleicht auch der Spieler | nach der Kneipe; zuerst ein kurzes Konzept mit Vorschlägen zum Auswählen, vorher wird nichts gebaut |
| Leitstil | Berlin in den 90ern: etwas modernere Technik, aber altbackener Stil. Gilt für alles Neue; Einzelheiten in `docs/sculta-assets.md`, Abschnitt 3 |
