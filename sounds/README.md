# Eigene Ansagen

Dateien hier haben Vorrang vor den mitgelieferten unter `conf/sounds/`:

| Datei | Verwendung |
|---|---|
| `aufzeichnung.wav` | Ansage vor aufgezeichneten Gesprächen (mitgeliefert: «Das nachfolgende Gespräch wird aus Qualitätsgründen aufgezeichnet.», synthetische Stimme «Thorsten» aus [Piper](https://github.com/rhasspy/piper), Stimmdaten CC0) |
| `wartemusik.wav` | Wartemusik, wenn die Gegenseite hält (mitgeliefert: eigens erzeugte Melodie). Bei fremder Musik die Rechte für Wartemusik klären |

Format: WAV, Mono, 8 kHz oder 16 kHz, 16 Bit. Umwandeln zum Beispiel mit:

```bash
ffmpeg -i meine-ansage.m4a -ar 8000 -ac 1 -sample_fmt s16 sounds/aufzeichnung.wav
```

Danach FreeSWITCH neu starten (Einstellungen › Übernehmen). WAV-Dateien in diesem Ordner werden nicht ins Repo übernommen.
