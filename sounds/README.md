# Eigene Ansagen

Liegt hier eine Datei `aufzeichnung.wav`, spielt der SBC sie vor aufgezeichneten Gesprächen ab – statt der mitgelieferten Ansage (`conf/sounds/aufzeichnung.wav`, synthetische Stimme).

Format: WAV, Mono, 8 kHz oder 16 kHz, 16 Bit. Umwandeln zum Beispiel mit:

```bash
ffmpeg -i meine-ansage.m4a -ar 8000 -ac 1 -sample_fmt s16 sounds/aufzeichnung.wav
```

Danach FreeSWITCH neu starten (Einstellungen › Übernehmen). WAV-Dateien in diesem Ordner werden nicht ins Repo übernommen.
