//! Einstellungen, die über die Weboberfläche geändert werden dürfen.
//!
//! Gespeichert in einer Datei, die FreeSWITCH beim Start liest (fs-prepare.sh):
//! eine Zeile pro Wert, `SCHLÜSSEL=<Base64>`. Werte aus dieser Datei haben
//! Vorrang vor der .env.

use std::{collections::BTreeMap, env, io::Write, path::Path};

use base64::{engine::general_purpose::STANDARD as B64, Engine};
use serde::Serialize;

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Text,
    Password,
    Select,
    Number,
}

#[derive(Serialize)]
pub struct Field {
    pub key: &'static str,
    pub label: &'static str,
    pub help: &'static str,
    pub kind: Kind,
    pub options: &'static [&'static str],
    pub default: &'static str,
    pub group: &'static str,
}

pub const FIELDS: &[Field] = &[
    Field { key: "PROVIDER_PROXY", label: "Server", help: "Adresse des SIP-Servers beim Provider, z. B. sip.example.net. Mit Doppelpunkt lässt sich ein Port angeben (sip.example.net:5061). Steht im Kundenportal des Providers meist unter «Registrar» oder «Proxy».", kind: Kind::Text, options: &[], default: "", group: "SIP-Provider" },
    Field { key: "PROVIDER_USERNAME", label: "Benutzername", help: "Benutzername bzw. Kontonummer des SIP-Trunks aus dem Kundenportal des Providers. Damit meldet sich der SBC beim Provider an.", kind: Kind::Text, options: &[], default: "", group: "SIP-Provider" },
    Field { key: "PROVIDER_PASSWORD", label: "Passwort", help: "Passwort des SIP-Trunks. Leer lassen, um das bestehende Passwort zu behalten. Es wird nie angezeigt und nur auf dem Server gespeichert.", kind: Kind::Password, options: &[], default: "", group: "SIP-Provider" },
    Field { key: "PROVIDER_REALM", label: "Realm", help: "Anmeldedomäne (Realm) für die Registrierung. Leer lassen, dann wird der Hostname aus «Server» verwendet – das passt bei den meisten Providern.", kind: Kind::Text, options: &[], default: "", group: "SIP-Provider" },
    Field { key: "PROVIDER_TRANSPORT", label: "Transport", help: "Protokoll für SIP zum Provider: udp (am häufigsten), tcp oder tls (verschlüsselt, wenn der Provider es anbietet; dann meist Port 5061 beim Server angeben).", kind: Kind::Select, options: &["udp", "tcp", "tls"], default: "udp", group: "SIP-Provider" },
    Field { key: "PROVIDER_ALLOWED_CIDRS", label: "Erlaubte Netze", help: "Netze, aus denen der Provider Anrufe schicken darf, kommagetrennt (z. B. 198.51.100.0/24,198.51.100.10). Die Liste steht meist in den Firewall-Angaben des Providers. Leer = alle Absender erlaubt. Die Host-Firewall (firewall.sh) liest weiterhin die .env.", kind: Kind::Text, options: &[], default: "", group: "SIP-Provider" },
    Field { key: "PROVIDER_NUMBER_FORMAT", label: "Rufnummernformat", help: "So erwartet der Provider die Rufnummern bei ausgehenden Anrufen: plus = +41…, digits = 41…, 00 = 0041…, national = 0… (Ausland mit 00…). Teams arbeitet intern immer mit +41….", kind: Kind::Select, options: &["plus", "digits", "00", "national"], default: "plus", group: "Rufnummern" },
    Field { key: "PROVIDER_CALLER_ID_IN_FROM", label: "Absender im From-Header", help: "true = die eigene Nummer steht im From-Header (übliche Variante). false = sie steht nur im P-Asserted-Identity, der From-Header enthält dann den Benutzernamen des Trunks. Nur ändern, wenn der Provider die Absendernummer ablehnt.", kind: Kind::Select, options: &["true", "false"], default: "true", group: "Rufnummern" },
    Field { key: "DEFAULT_COUNTRY_CODE", label: "Ländervorwahl", help: "Ländervorwahl ohne +, z. B. 41 für die Schweiz. Damit werden nationale Nummern (0…) ins internationale Format (+41…) umgewandelt, das Teams braucht.", kind: Kind::Number, options: &[], default: "41", group: "Rufnummern" },
    Field { key: "BLOCK_PREMIUM", label: "Mehrwertnummern sperren", help: "true = ausgehende Anrufe auf kostenpflichtige Mehrwertnummern (0900, 0901, 0906) werden gesperrt. Schützt vor hohen Kosten bei Missbrauch eines Teams-Kontos.", kind: Kind::Select, options: &["true", "false"], default: "true", group: "Rufnummern" },
    Field { key: "MAX_SESSIONS", label: "Max. Sitzungen", help: "Höchstzahl gleichzeitiger Sitzungen in FreeSWITCH. Ein Gespräch über den SBC belegt zwei Sitzungen (Provider- und Teams-Seite): 50 Sitzungen = 25 gleichzeitige Gespräche. Schützt den Server vor Überlastung.", kind: Kind::Number, options: &[], default: "50", group: "System" },
    Field { key: "LOG_LEVEL", label: "Loglevel", help: "Wie ausführlich FreeSWITCH protokolliert: debug = sehr ausführlich (nur zur Fehlersuche), info = Normalbetrieb, notice/warning/err = nur Wichtiges bzw. Fehler.", kind: Kind::Select, options: &["debug", "info", "notice", "warning", "err"], default: "info", group: "System" },
    Field { key: "TLS_VERIFY_POLICY", label: "TLS-Prüfung Teams", help: "Prüfung der Zertifikate auf der Teams-Seite. out = der SBC prüft das Zertifikat von Microsoft (empfohlen). none schaltet die Prüfung ab und ist nur zur Fehlersuche gedacht.", kind: Kind::Select, options: &["out", "none", "in", "all"], default: "out", group: "System" },
];

pub fn field(key: &str) -> Option<&'static Field> {
    FIELDS.iter().find(|f| f.key == key)
}

/// Wert prüfen (gleiche Regeln wie fs-prepare.sh).
pub fn validate(key: &str, value: &str) -> Result<(), String> {
    let f = field(key).ok_or_else(|| format!("Unbekannte Einstellung: {key}"))?;
    if value.chars().any(|c| c.is_control()) {
        return Err(format!("{}: Steuerzeichen sind nicht erlaubt", f.label));
    }
    if value.len() > 512 {
        return Err(format!("{}: Wert zu lang", f.label));
    }
    match f.kind {
        Kind::Select if !f.options.contains(&value) => {
            return Err(format!(
                "{}: erlaubt sind {}",
                f.label,
                f.options.join(", ")
            ));
        }
        Kind::Number => {
            let n: u32 = value
                .parse()
                .map_err(|_| format!("{}: muss eine Zahl sein", f.label))?;
            if key == "MAX_SESSIONS" && !(2..=10000).contains(&n) {
                return Err(format!("{}: zwischen 2 und 10000", f.label));
            }
            if key == "DEFAULT_COUNTRY_CODE" && !(1..=999).contains(&n) {
                return Err(format!("{}: 1 bis 3 Ziffern", f.label));
            }
        }
        _ => {}
    }
    match key {
        "PROVIDER_PROXY" => {
            if value.is_empty() {
                return Err("Server darf nicht leer sein".into());
            }
            if !value
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || ".-:[]".contains(c))
            {
                return Err("Server: nur Hostname oder IP, optional mit :Port".into());
            }
        }
        "PROVIDER_USERNAME" if value.is_empty() => {
            return Err("Benutzername darf nicht leer sein".into())
        }
        "PROVIDER_REALM" => {
            if !value
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || ".-:".contains(c))
            {
                return Err("Realm: nur Hostname-Zeichen".into());
            }
        }
        "PROVIDER_ALLOWED_CIDRS" => {
            for cidr in value.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                if !valid_cidr(cidr) {
                    return Err(format!("Ungültiges Netz: {cidr}"));
                }
            }
        }
        _ => {}
    }
    Ok(())
}

fn valid_cidr(s: &str) -> bool {
    let (ip, prefix) = match s.split_once('/') {
        Some((ip, p)) => (ip, Some(p)),
        None => (s, None),
    };
    let ip_ok = ip.parse::<std::net::Ipv4Addr>().is_ok();
    let prefix_ok = prefix
        .map(|p| p.parse::<u8>().map(|n| n <= 32).unwrap_or(false))
        .unwrap_or(true);
    ip_ok && prefix_ok
}

/// Überschreibungen aus der Datei lesen.
pub fn load_overrides(path: &Path) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let Ok(content) = std::fs::read_to_string(path) else {
        return map;
    };
    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        if field(k).is_none() {
            continue;
        }
        if let Ok(bytes) = B64.decode(v) {
            if let Ok(val) = String::from_utf8(bytes) {
                map.insert(k.to_string(), val);
            }
        }
    }
    map
}

/// Wirksame Werte: Überschreibung > .env > Standard.
pub fn effective(path: &Path) -> BTreeMap<String, (String, &'static str)> {
    let overrides = load_overrides(path);
    FIELDS
        .iter()
        .map(|f| {
            let (value, source) = if let Some(v) = overrides.get(f.key) {
                (v.clone(), "gui")
            } else if let Some(v) = env::var(f.key).ok().filter(|v| !v.is_empty()) {
                (v, "env")
            } else {
                (f.default.to_string(), "standard")
            };
            (f.key.to_string(), (value, source))
        })
        .collect()
}

/// Datei atomar schreiben.
pub fn save(path: &Path, values: &BTreeMap<String, String>) -> std::io::Result<()> {
    let mut content =
        String::from("# Von der Weboberfläche verwaltet – Werte sind Base64-codiert\n");
    for (k, v) in values {
        content.push_str(&format!("{k}={}\n", B64.encode(v.as_bytes())));
    }
    let tmp = path.with_extension("tmp");
    {
        let mut f = std::fs::File::create(&tmp)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            f.set_permissions(std::fs::Permissions::from_mode(0o640))?;
        }
        f.write_all(content.as_bytes())?;
        f.sync_all()?;
    }
    std::fs::rename(tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validation() {
        assert!(validate("PROVIDER_TRANSPORT", "tls").is_ok());
        assert!(validate("PROVIDER_TRANSPORT", "sctp").is_err());
        assert!(validate("PROVIDER_ALLOWED_CIDRS", "198.51.100.0/24, 198.51.100.10").is_ok());
        assert!(validate("PROVIDER_ALLOWED_CIDRS", "198.51.100.0/33").is_err());
        assert!(validate("PROVIDER_PROXY", "sip.example.net:5061").is_ok());
        assert!(validate("PROVIDER_PROXY", "sip.example.net; rm -rf").is_err());
        assert!(validate("MAX_SESSIONS", "1").is_err());
        assert!(validate("PROVIDER_PASSWORD", "a\nb").is_err());
        assert!(validate("UNBEKANNT", "x").is_err());
    }

    #[test]
    fn save_and_load() {
        let dir = std::env::temp_dir().join(format!("sbc-gui-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.env");
        let mut v = BTreeMap::new();
        v.insert("PROVIDER_PASSWORD".to_string(), "p&ss'\"word=".to_string());
        v.insert("UNBEKANNT".to_string(), "x".to_string());
        save(&path, &v).unwrap();
        let loaded = load_overrides(&path);
        assert_eq!(loaded.get("PROVIDER_PASSWORD").unwrap(), "p&ss'\"word=");
        assert!(!loaded.contains_key("UNBEKANNT"));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
