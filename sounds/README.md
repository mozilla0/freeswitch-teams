# Eigene Ansagen

**Deutsch** · [English](README.en.md)

Dateien hier gelten, wenn in den Einstellungen «Eigene Datei» gewählt ist und in der Weboberfläche keine hochgeladen wurde. Liegt hier eine Datei und ist nichts eingestellt, wird sie wie bisher verwendet.

| Datei | Verwendung |
|---|---|
| `aufzeichnung.wav` | Eigene Ansage vor aufgezeichneten Gesprächen, wenn «Stimme der Ansage» auf «Eigene Datei» steht und in der Weboberfläche keine hochgeladen wurde. Einfacher: direkt in der Weboberfläche hochladen |
| `wartemusik.wav` | Eigene Wartemusik, wenn «Musikstück» auf «Eigene Datei» steht und in der Weboberfläche keine hochgeladen wurde. Einfacher: direkt in der Weboberfläche hochladen. Bei fremder Musik die Rechte für Wartemusik klären |

Format: WAV, Mono, 8 kHz oder 16 kHz, 16 Bit. Umwandeln zum Beispiel mit:

```bash
ffmpeg -i meine-ansage.m4a -ar 8000 -ac 1 -sample_fmt s16 sounds/aufzeichnung.wav
```

Danach FreeSWITCH neu starten (Einstellungen › Übernehmen). WAV-Dateien in diesem Ordner werden nicht ins Repo übernommen.

## Mitgelieferte Dateien (`conf/sounds/`)

| Datei | Inhalt | Lizenz |
|---|---|---|
| `aufzeichnung-maennlich.wav` | Ansage, Stimme «Thorsten» aus Piper | Stimmdaten CC0 |
| `aufzeichnung-weiblich.wav` | Ansage, Stimme «Kerstin» aus Piper | Stimmdaten CC0 |
| `wartemusik-arpeggio.wav` | Melodie 1, eigens erzeugt | CC0 |
| `wartemusik-klavier.wav` | Melodie 2 (E-Piano), eigens erzeugt | CC0 |
