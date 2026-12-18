//! Ansage vor aufgezeichneten Gesprächen: mitgelieferte Stimmen und eigene Datei.
//!
//! Eine hochgeladene Datei (WAV, MP3, M4A/AAC, OGG, FLAC) wird hier in WAV
//! umgewandelt (Mono, 16 kHz, 16 Bit), auf eine einheitliche Lautstärke gebracht
//! und im gemeinsamen Verzeichnis abgelegt, wo FreeSWITCH sie abspielt.

use std::io::Cursor;
use std::path::{Path, PathBuf};

use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

/// Art der Audiodatei
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SoundKind {
    /// Ansage vor aufgezeichneten Gesprächen
    Announcement,
    /// Wartemusik, wenn die Gegenseite hält
    Hold,
}

impl SoundKind {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "announcement" => Some(Self::Announcement),
            "hold" => Some(Self::Hold),
            _ => None,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Announcement => "announcement",
            Self::Hold => "hold",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Announcement => "Ansage",
            Self::Hold => "Wartemusik",
        }
    }

    /// Mitgelieferte Varianten (Wert der Einstellung, Datei)
    pub fn builtin(self) -> &'static [(&'static str, &'static [u8])] {
        match self {
            // Piper-Stimmen mit CC0-Stimmdaten
            Self::Announcement => &[
                (
                    "maennlich",
                    include_bytes!("../../conf/sounds/aufzeichnung-maennlich.wav"),
                ),
                (
                    "weiblich",
                    include_bytes!("../../conf/sounds/aufzeichnung-weiblich.wav"),
                ),
            ],
            // Eigens erzeugte Melodien (CC0)
            Self::Hold => &[
                (
                    "arpeggio",
                    include_bytes!("../../conf/sounds/wartemusik-arpeggio.wav"),
                ),
                (
                    "klavier",
                    include_bytes!("../../conf/sounds/wartemusik-klavier.wav"),
                ),
            ],
        }
    }

    fn file_name(self) -> &'static str {
        match self {
            Self::Announcement => "aufzeichnung-eigene.wav",
            Self::Hold => "wartemusik-eigene.wav",
        }
    }

    /// Längste erlaubte Dauer in Sekunden
    pub fn max_seconds(self) -> f64 {
        match self {
            Self::Announcement => 30.0,
            Self::Hold => 120.0,
        }
    }

    /// Spitzenpegel nach dem Angleichen (Musik leiser als Sprache)
    fn peak_db(self) -> f32 {
        match self {
            Self::Announcement => -3.0,
            Self::Hold => -8.0,
        }
    }
}

pub const KINDS: [SoundKind; 2] = [SoundKind::Announcement, SoundKind::Hold];

/// Grösste Datei, die hochgeladen werden darf
pub const MAX_UPLOAD: usize = 25 * 1024 * 1024;
/// Grösste umgewandelte Datei (für den Abgleich zwischen Knoten)
const MAX_WAV: usize = 5 * 1024 * 1024;
/// Abtastrate der umgewandelten Datei (passt zu G.722, FreeSWITCH rechnet für G.711 um)
const OUT_RATE: u32 = 16_000;

/// Ablage der eigenen Datei im gemeinsamen Verzeichnis (neben der Einstellungsdatei)
pub fn custom_path(settings_file: &Path, kind: SoundKind) -> PathBuf {
    settings_file
        .parent()
        .unwrap_or_else(|| Path::new("/var/lib/freeswitch-teams"))
        .join("sounds")
        .join(kind.file_name())
}

/// Länge einer WAV-Datei in Sekunden (nur PCM 16 Bit, wie sie hier erzeugt wird)
pub fn wav_seconds(data: &[u8]) -> Option<f64> {
    if data.len() < 44 || &data[0..4] != b"RIFF" || &data[8..12] != b"WAVE" {
        return None;
    }
    let rate = u32::from_le_bytes(data[24..28].try_into().ok()?);
    let channels = u16::from_le_bytes(data[22..24].try_into().ok()?);
    let bits = u16::from_le_bytes(data[34..36].try_into().ok()?);
    let bytes_per_sec = f64::from(rate) * f64::from(channels) * f64::from(bits) / 8.0;
    (bytes_per_sec > 0.0).then(|| (data.len() - 44) as f64 / bytes_per_sec)
}

/// Datei dekodieren, auf Mono 16 kHz bringen, Stille kürzen, Lautstärke angleichen.
pub fn convert(data: &[u8], kind: SoundKind) -> Result<Vec<u8>, String> {
    if data.is_empty() {
        return Err("Die Datei ist leer".into());
    }
    if data.len() > MAX_UPLOAD {
        return Err("Die Datei ist grösser als 25 MB".into());
    }
    let max = kind.max_seconds();
    let label = kind.label();
    let (mono, rate) = decode(data, max)?;
    let mut samples = resample(&mono, rate, OUT_RATE);
    trim_silence(&mut samples, OUT_RATE);
    let secs = samples.len() as f64 / f64::from(OUT_RATE);
    if secs < 0.5 {
        return Err(format!(
            "{label}: kürzer als eine halbe Sekunde oder nur Stille"
        ));
    }
    if secs > max {
        return Err(format!(
            "{label}: {secs:.0} Sekunden lang, erlaubt sind höchstens {max:.0}"
        ));
    }
    normalize(&mut samples, kind.peak_db());
    Ok(wav(&samples, OUT_RATE))
}

fn decode(data: &[u8], max_seconds: f64) -> Result<(Vec<f32>, u32), String> {
    let unsupported =
        || "Dateiformat nicht erkannt. Erlaubt sind WAV, MP3, M4A/AAC, OGG und FLAC".to_string();
    let mss = MediaSourceStream::new(Box::new(Cursor::new(data.to_vec())), Default::default());
    let probed = symphonia::default::get_probe()
        .format(
            &Hint::new(),
            mss,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(|_| unsupported())?;
    let mut format = probed.format;
    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or_else(unsupported)?;
    let track_id = track.id;
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|_| unsupported())?;
    let mut rate = track.codec_params.sample_rate.unwrap_or(0);
    let mut out = Vec::new();
    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(SymError::ResetRequired) => break,
            Err(e) => return Err(format!("Datei lässt sich nicht lesen: {e}")),
        };
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            // Einzelne kaputte Pakete überspringen
            Err(SymError::DecodeError(_)) => continue,
            Err(e) => return Err(format!("Datei lässt sich nicht dekodieren: {e}")),
        };
        let spec = *decoded.spec();
        rate = spec.rate;
        let ch = spec.channels.count().max(1);
        let mut buf = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
        buf.copy_interleaved_ref(decoded);
        for frame in buf.samples().chunks(ch) {
            out.push(frame.iter().sum::<f32>() / ch as f32);
        }
        // Vor dem Kürzen der Stille etwas Spielraum lassen
        if rate > 0 && out.len() as f64 > f64::from(rate) * (max_seconds + 30.0) {
            return Err(format!(
                "Die Datei ist länger als {max_seconds:.0} Sekunden"
            ));
        }
    }
    if rate == 0 || out.is_empty() {
        return Err(unsupported());
    }
    Ok((out, rate))
}

/// Abtastrate ändern (gefensterter Sinc-Tiefpass, Blackman-Fenster)
fn resample(x: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || x.is_empty() {
        return x.to_vec();
    }
    let (from_f, to_f) = (f64::from(from), f64::from(to));
    // Grenzfrequenz knapp unter der halben kleineren Abtastrate, relativ zur Eingangsrate
    let fc = 0.45 * from_f.min(to_f) / from_f;
    let half = (8.0 / fc).ceil() as i64; // Fensterbreite in Eingangs-Samples
    let n_out = (x.len() as f64 * to_f / from_f).floor() as usize;
    let mut y = Vec::with_capacity(n_out);
    for n in 0..n_out {
        let t = n as f64 * from_f / to_f;
        let center = t.floor() as i64;
        let mut acc = 0.0f64;
        for k in (center - half + 1)..=(center + half) {
            if k < 0 || k as usize >= x.len() {
                continue;
            }
            let d = t - k as f64;
            let w_pos = d / half as f64; // -1..1
            if w_pos.abs() >= 1.0 {
                continue;
            }
            let arg = 2.0 * fc * d;
            let sinc = if arg.abs() < 1e-9 {
                1.0
            } else {
                (std::f64::consts::PI * arg).sin() / (std::f64::consts::PI * arg)
            };
            let p = std::f64::consts::PI * (w_pos + 1.0); // 0..2π
            let win = 0.42 - 0.5 * p.cos() + 0.08 * (2.0 * p).cos();
            acc += f64::from(x[k as usize]) * 2.0 * fc * sinc * win;
        }
        y.push(acc as f32);
    }
    y
}

/// Stille am Anfang und Ende kürzen (unter -45 dBFS), 0,2 s Rand lassen
fn trim_silence(x: &mut Vec<f32>, rate: u32) {
    let thr = 10f32.powf(-45.0 / 20.0);
    let pad = (rate / 5) as usize;
    let Some(first) = x.iter().position(|s| s.abs() > thr) else {
        x.clear();
        return;
    };
    let last = x.iter().rposition(|s| s.abs() > thr).unwrap_or(first);
    let start = first.saturating_sub(pad);
    let end = (last + pad + 1).min(x.len());
    x.truncate(end);
    x.drain(..start);
}

/// Spitzenpegel auf `peak_db` dBFS bringen
fn normalize(x: &mut [f32], peak_db: f32) {
    let peak = x.iter().fold(0f32, |m, s| m.max(s.abs()));
    if peak <= 0.0 {
        return;
    }
    let gain = 10f32.powf(peak_db / 20.0) / peak;
    for s in x.iter_mut() {
        *s *= gain;
    }
}

fn wav(samples: &[f32], rate: u32) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // Mono
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        let v = (s.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

/// Prüft, ob Daten eine von hier erzeugte WAV-Datei sind (für den Abgleich zwischen Knoten)
pub fn is_own_wav(data: &[u8]) -> bool {
    data.len() <= MAX_WAV
        && wav_seconds(data).is_some()
        && data.get(20..22) == Some(&1u16.to_le_bytes()[..])
}

/// Datei sicher ersetzen (erst temporär schreiben, dann umbenennen); lesbar für FreeSWITCH
pub async fn store(path: &Path, data: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        tokio::fs::create_dir_all(dir).await?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = tokio::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o755)).await;
        }
    }
    let tmp = path.with_extension("wav.tmp");
    tokio::fs::write(&tmp, data).await?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        tokio::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o644)).await?;
    }
    tokio::fs::rename(&tmp, path).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(rate: u32, secs: f64, ch: u16) -> Vec<u8> {
        let n = (f64::from(rate) * secs) as usize;
        let mut s = Vec::new();
        for i in 0..n {
            let v = (0.3
                * (2.0 * std::f64::consts::PI * 440.0 * i as f64 / f64::from(rate)).sin()
                * 32767.0) as i16;
            for _ in 0..ch {
                s.extend_from_slice(&v.to_le_bytes());
            }
        }
        let mut out = Vec::new();
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + s.len() as u32).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&ch.to_le_bytes());
        out.extend_from_slice(&rate.to_le_bytes());
        out.extend_from_slice(&(rate * 2 * u32::from(ch)).to_le_bytes());
        out.extend_from_slice(&(2 * ch).to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(s.len() as u32).to_le_bytes());
        out.extend_from_slice(&s);
        out
    }

    #[test]
    fn converts_stereo_48k_to_mono_16k() {
        let out = convert(&tone(48_000, 3.0, 2), SoundKind::Announcement).unwrap();
        assert!(is_own_wav(&out));
        let secs = wav_seconds(&out).unwrap();
        assert!((secs - 3.0).abs() < 0.1, "{secs}");
        assert_eq!(u32::from_le_bytes(out[24..28].try_into().unwrap()), 16_000);
        // Spitzenpegel etwa -3 dBFS
        let peak = out[44..]
            .chunks(2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]).unsigned_abs())
            .max()
            .unwrap();
        assert!((22_000..24_000).contains(&peak), "{peak}");
    }

    #[test]
    fn rejects_bad_input() {
        let a = SoundKind::Announcement;
        assert!(convert(b"", a).is_err());
        assert!(convert(b"kein audio, nur text", a).is_err());
        assert!(convert(&tone(8_000, 31.5, 1), a).is_err());
        assert!(convert(&tone(8_000, 31.5, 1), SoundKind::Hold).is_ok());
        let mut silent = tone(8_000, 2.0, 1);
        for b in silent[44..].iter_mut() {
            *b = 0;
        }
        assert!(convert(&silent, a).is_err());
    }

    #[test]
    fn builtin_voices_are_valid() {
        for kind in KINDS {
            for (_, data) in kind.builtin() {
                let s = wav_seconds(data).unwrap();
                assert!(s > 2.0 && s < 70.0, "{s}");
            }
        }
    }
}
