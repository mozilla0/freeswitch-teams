# Your own announcements

[Deutsch](README.md) · **English**

Files here are used when "Eigene Datei" (your own file) is selected in the settings and none has been uploaded in the web interface. If a file is here and nothing is set, it is used as before.

| File | Use |
|---|---|
| `aufzeichnung.wav` | Your own announcement before recorded calls, when "Stimme der Ansage" (voice) is set to "Eigene Datei" and none has been uploaded in the web interface. Easier: upload it directly in the web interface |
| `wartemusik.wav` | Your own hold music, when "Musikstück" (track) is set to "Eigene Datei" and none has been uploaded in the web interface. Easier: upload it directly in the web interface. For third-party music, check the rights for use as hold music |

Format: WAV, mono, 8 kHz or 16 kHz, 16-bit. Convert for example with:

```bash
ffmpeg -i my-announcement.m4a -ar 8000 -ac 1 -sample_fmt s16 sounds/aufzeichnung.wav
```

Then restart FreeSWITCH (Einstellungen › Übernehmen). WAV files in this folder are not committed to the repo.

## Included files (`conf/sounds/`)

| File | Content | License |
|---|---|---|
| `aufzeichnung-maennlich.wav` | Announcement, voice "Thorsten" from Piper (German) | Voice data CC0 |
| `aufzeichnung-weiblich.wav` | Announcement, voice "Kerstin" from Piper (German) | Voice data CC0 |
| `wartemusik-arpeggio.wav` | Melody 1, generated for this project | CC0 |
| `wartemusik-klavier.wav` | Melody 2 (e-piano), generated for this project | CC0 |
