# Türen und Fenster
@tags Tür, Fenster, Öffnung, Anschlag, Band
@context arch.door arch.window sel:opening mod.distribute
@commands arch.door arch.window mod.distribute mod.change_type arch.opening
@see walls openings_shafts families

Türen und Fenster werden in Wände eingesetzt; die Wandöffnung und ihre Schichten werden automatisch erzeugt und folgen dem Element beim Verschieben.

## steps
1. `DO` ([[cmd:arch.door]]) oder `WN` ([[cmd:arch.window]]) eingeben.
2. In der Optionsleiste einen Typ wählen (Breite, Höhe, Brüstung) oder einen aus der Bibliothek laden - [[topic:families]].
3. Mit dem Cursor über eine Wand fahren: Die Vorschau rastet entlang der Wandachse ein und zeigt einen Fehler, wenn das Element nicht passt (außerhalb der Wand, oberhalb, Überlappung mit einem anderen).
4. `Space` - Seite wechseln, `F` - Band wechseln.
5. Zum Einsetzen klicken. Oder eine Zahl eingeben und `Enter` drücken: Sie ist der Abstand vom dem Cursor nächsten Wandende zur Kante der Öffnung.
6. Eine Reihe gleicher Fenster mit [[cmd:mod.distribute]] (`DB`) platzieren: Tür oder Fenster wählen, Anzahl eingeben, `Enter`; `Space` schaltet zwischen gleichmäßiger Teilung / Schrittweite um.

## keys
- `DO` - Tür, `WN` - Fenster
- `Space` - Seite, `F` - Band
- `DB` - entlang der Wand verteilen

## tips
- Den Typ der Auswahl mit `CY` ändern ([[cmd:mod.change_type]]).
- Eine gewählte Tür zeigt temporäre Bemaßungen; auf eine Zahl klicken und einen neuen Wert eingeben.
- „Lage in der Wand“ in den Eigenschaften einer Tür oder eines Fensters legt die Einbautiefe und den Wandanschlag vor dem Rahmen fest; die Tiefe lässt sich auch im Grundriss ziehen. Ist keine gestufte Öffnung möglich, wird der Grund angezeigt.
- „Bauteil wechseln…“ in den Eigenschaften einer gewählten Tür, eines Fensters oder einer Familie setzt das Element in ein anderes Trägerbauteil: das neue anklicken und `Enter` drücken; `Esc` bricht ab.
