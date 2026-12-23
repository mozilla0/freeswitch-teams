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
    Field { key: "PROVIDER_CALLER_ID_IN_FROM", label: "Absender im From-Header", help: "Ein = die eigene Nummer steht im From-Header (übliche Variante). Aus = sie steht nur im P-Asserted-Identity, der From-Header enthält dann den Benutzernamen des Trunks. Nur ändern, wenn der Provider die Absendernummer ablehnt.", kind: Kind::Select, options: &["true", "false"], default: "true", group: "Rufnummern" },
    Field { key: "DEFAULT_COUNTRY_CODE", label: "Ländervorwahl", help: "Ländervorwahl ohne +, z. B. 41 für die Schweiz. Damit werden nationale Nummern (0…) ins internationale Format (+41…) umgewandelt, das Teams braucht.", kind: Kind::Number, options: &[], default: "41", group: "Rufnummern" },
    Field { key: "BLOCK_PREMIUM", label: "Mehrwertnummern sperren", help: "Ein = ausgehende Anrufe auf kostenpflichtige Mehrwertnummern (0900, 0901, 0906) werden gesperrt. Schützt vor hohen Kosten bei Missbrauch eines Teams-Kontos. Weitere Bereiche (z. B. 0848 oder 0842) unter «Schutz vor Missbrauch › Gesperrte Vorwahlen» eintragen.", kind: Kind::Select, options: &["true", "false"], default: "true", group: "Rufnummern" },
    Field { key: "ALLOWED_COUNTRY_CODES", label: "Erlaubte Länder", help: "Ländervorwahlen ohne +, kommagetrennt (z. B. 41,423,49,43,33,39). Anrufe aus Teams in andere Länder werden abgelehnt. Leer = alle Länder erlaubt (nicht empfohlen). Schützt vor teuren Auslandsanrufen über ein gekapertes Teams-Konto.", kind: Kind::Text, options: &[], default: "41,423,49,43,33,39", group: "Schutz vor Missbrauch" },
    Field { key: "BLOCKED_PREFIXES", label: "Gesperrte Vorwahlen", help: "Nummernbereiche, die immer gesperrt sind – auch wenn das Land erlaubt ist. Kommagetrennt, national mit 0 (z. B. 0848, 0842, 0186) oder international (881, +4190, 004190). Nationale Einträge gelten für die eigene Ländervorwahl. Standard: Satelliten- und Sonderdienste (870, 881, 882, 883, 979, 808), beliebte Ziele für Gebührenbetrug. Ergänzt die Sperre der Mehrwertnummern um eigene Bereiche.", kind: Kind::Text, options: &[], default: "870,881,882,883,979,808", group: "Schutz vor Missbrauch" },
    Field { key: "MAX_CALLS_PER_USER", label: "Gespräche pro Benutzer", help: "Höchstzahl gleichzeitiger Gespräche nach aussen pro Absendernummer. Ein normaler Benutzer braucht selten mehr als 2; viele parallele Anrufe deuten auf Missbrauch hin. 0 = unbegrenzt.", kind: Kind::Number, options: &[], default: "2", group: "Schutz vor Missbrauch" },
    Field { key: "MAX_OUTBOUND_CALLS", label: "Gespräche nach aussen gesamt", help: "Höchstzahl gleichzeitiger Gespräche von Teams zum Provider, über alle Benutzer. Begrenzt den möglichen Schaden bei Missbrauch. 0 = unbegrenzt (dann gilt nur «Max. Sitzungen»).", kind: Kind::Number, options: &[], default: "10", group: "Schutz vor Missbrauch" },
    Field { key: "MAX_CALL_MINUTES", label: "Höchstdauer (Minuten)", help: "Gespräche von Teams nach aussen werden nach dieser Dauer beendet. Schützt vor stundenlangen Verbindungen zu teuren Zielen. 0 = unbegrenzt.", kind: Kind::Number, options: &[], default: "240", group: "Schutz vor Missbrauch" },
    Field { key: "FRAUD_ALERT_PER_HOUR", label: "Warnung ab Auslandsanrufen pro Stunde", help: "Werden innerhalb einer Stunde mehr Anrufe ins Ausland gezählt, zeigt die Übersicht eine Warnung und das Log einen Eintrag. Wirkt sofort, ohne Neustart. 0 = keine Warnung.", kind: Kind::Number, options: &[], default: "20", group: "Schutz vor Missbrauch" },
    Field { key: "ABUSE_ALERT_PER_HOUR", label: "Warnung ab abgewiesenen Anrufen pro Stunde", help: "Werden innerhalb einer Stunde mehr Anrufe vom Missbrauchsschutz abgewiesen (Mehrwertnummer, gesperrte Vorwahl, Land, Grenze gleichzeitiger Gespräche, unbekannte Zielnummer vom Provider), zeigt die Übersicht eine Warnung und das Log einen Eintrag. Wirkt sofort, ohne Neustart. 0 = keine Warnung.", kind: Kind::Number, options: &[], default: "5", group: "Schutz vor Missbrauch" },
    Field { key: "ALERT_MAIL_TO", label: "Warnungen per E-Mail an", help: "Eine oder mehrere E-Mail-Adressen, kommagetrennt. Bei einer Warnung (Auslandsanrufe oder abgewiesene Anrufe) geht eine E-Mail raus, danach höchstens eine pro Stunde, solange die Warnung anhält. Braucht «Absender» und das Senderecht der App für dieses Postfach (siehe README «Warnungen per E-Mail»). Leer = keine E-Mail. Wirkt sofort.", kind: Kind::Text, options: &[], default: "", group: "Schutz vor Missbrauch" },
    Field { key: "ALERT_MAIL_FROM", label: "Absender der Warnungen", help: "Postfach, aus dem die Warnungen verschickt werden, z. B. sbc@firma.ch (ein freigegebenes Postfach genügt). Die App braucht in Exchange Online das Recht «Application Mail.Send», beschränkt auf dieses Postfach. Wirkt sofort.", kind: Kind::Text, options: &[], default: "", group: "Schutz vor Missbrauch" },
    Field { key: "HOLD_MUSIC", label: "Wartemusik", help: "Ein = hält die Gegenseite das Gespräch (z. B. Halten-Taste am Handy), hört der Teams-Benutzer Musik statt Stille. Welche Musik, steht unter «Musikstück». Hält der Teams-Benutzer, spielt Teams selbst die Wartemusik ab.", kind: Kind::Select, options: &["true", "false"], default: "true", group: "Ansagen und Musik" },
    Field { key: "HOLD_MUSIC_TRACK", label: "Musikstück", help: "Melodie 1 (Arpeggio) und Melodie 2 (E-Piano) sind eigens für dieses Projekt erzeugt und frei nutzbar (CC0). Eigene Datei = unten hochgeladene Musik (WAV, MP3, M4A, OGG oder FLAC, höchstens 2 Minuten; wird automatisch umgewandelt und leiser gestellt). Bei fremder Musik die Rechte für Wartemusik klären. Mit ▶ lässt sich jede Variante anhören. Wirksam nach «Übernehmen».", kind: Kind::Select, options: &["arpeggio", "klavier", "eigene"], default: "arpeggio", group: "Ansagen und Musik" },
    Field { key: "RECORDING_NUMBERS", label: "Aufzuzeichnende Nummern", help: "Teams-Nummern im E.164-Format, kommagetrennt (z. B. +41441234560 für eine Bestellannahme). Gespräche von und zu diesen Nummern werden aufgezeichnet und an das externe Aufzeichnungssystem übertragen. Leer = keine Aufzeichnung. Rechtlich heikel: siehe README «Gesprächsaufzeichnung» (Art. 179ter StGB, DSG).", kind: Kind::Text, options: &[], default: "", group: "Gesprächsaufzeichnung" },
    Field { key: "RECORDING_ANNOUNCEMENT", label: "Ansage vor der Aufzeichnung", help: "Ein = vor jedem aufgezeichneten Gespräch hört die Gegenseite «Das nachfolgende Gespräch wird aus Qualitätsgründen aufgezeichnet». Bei eingehenden Anrufen vor dem Klingeln, bei ausgehenden nach dem Abheben. Nur ausschalten, wenn alle Beteiligten auf andere Weise informiert sind und eingewilligt haben – sonst ist die Aufnahme nach Art. 179ter StGB strafbar. Ausnahmen nach Art. 179quinquies StGB gelten nur für Hilfs-, Rettungs- und Sicherheitsdienste sowie für Bestellungen, Aufträge und ähnliche Geschäftsvorfälle.", kind: Kind::Select, options: &["true", "false"], default: "true", group: "Gesprächsaufzeichnung" },
    Field { key: "RECORDING_ANNOUNCEMENT_VOICE", label: "Stimme der Ansage", help: "Männlich oder weiblich = mitgelieferte Ansage «Das nachfolgende Gespräch wird aus Qualitätsgründen aufgezeichnet.». Eigene Datei = die unten hochgeladene Ansage (WAV, MP3, M4A, OGG oder FLAC, höchstens 25 MB und 30 Sekunden; wird automatisch umgewandelt). Mit ▶ lässt sich jede Variante anhören. Wirksam nach «Übernehmen».", kind: Kind::Select, options: &["maennlich", "weiblich", "eigene"], default: "maennlich", group: "Gesprächsaufzeichnung" },
    Field { key: "RECORDING_DTMF_KEY", label: "Aufzeichnung per Tastenkombination", help: "Teams-Benutzer können während eines Gesprächs die Aufzeichnung selbst starten: im Wählfeld von Teams * und danach diese Ziffer drücken (z. B. *8). Beide Seiten hören zuerst die Ansage (falls eingeschaltet), danach wird bis zum Gesprächsende aufgezeichnet. Gilt für alle Gespräche über den SBC, nicht nur für «Aufzuzeichnende Nummern». Aus = keine Tastenkombination. Wirksam nach «Übernehmen».", kind: Kind::Select, options: &["", "1", "2", "3", "4", "5", "6", "7", "8", "9", "0"], default: "", group: "Gesprächsaufzeichnung" },
    Field { key: "RECORDING_DTMF_GROUP", label: "Tastenkombination erlaubt für", help: "Objekt-ID einer Entra-Gruppe (z. B. «SBC Aufzeichnung»). Nur Mitglieder dieser Gruppe können die Aufzeichnung per Tastenkombination starten; die Weboberfläche liest die Mitglieder und ihre Teams-Nummern alle 10 Minuten über Microsoft Graph (Berechtigungen GroupMember.Read.All und TeamsTelephoneNumber.Read.All). Leer = alle Teams-Benutzer. Wirkt ohne «Übernehmen».", kind: Kind::Text, options: &[], default: "", group: "Gesprächsaufzeichnung" },
    Field { key: "RECORDING_SHAREPOINT_SITE", label: "Ablage in SharePoint", help: "Adresse der SharePoint-Site für die Aufnahmen, z. B. https://firma.sharepoint.com/sites/app-callrecording. Jede Aufnahme kommt mit Metadaten in die Bibliothek «Aufzeichnungen»; der beteiligte Teams-Benutzer erhält Leserecht auf seine Aufnahmen (für die App «Gesprächsaufzeichnungen» in Teams). Die App braucht dafür Sites.Selected mit Vollzugriff auf genau diese Site (scripts/sharepoint-setup.ps1). Hat Vorrang vor RECORDING_UPLOAD_URL. Leer = keine Ablage in SharePoint.", kind: Kind::Text, options: &[], default: "", group: "Gesprächsaufzeichnung" },
    Field { key: "MAX_SESSIONS", label: "Max. Sitzungen", help: "Höchstzahl gleichzeitiger Sitzungen in FreeSWITCH. Ein Gespräch über den SBC belegt zwei Sitzungen (Provider- und Teams-Seite): 50 Sitzungen = 25 gleichzeitige Gespräche. Schützt den Server vor Überlastung.", kind: Kind::Number, options: &[], default: "50", group: "System" },
    Field { key: "LOG_LEVEL", label: "Loglevel", help: "Wie ausführlich FreeSWITCH protokolliert: debug = sehr ausführlich (nur zur Fehlersuche), info = Normalbetrieb, notice/warning/err = nur Wichtiges bzw. Fehler.", kind: Kind::Select, options: &["debug", "info", "notice", "warning", "err"], default: "info", group: "System" },
    Field { key: "RTP_AUTO_ADJUST", label: "Schutz vor RTP-Übernahme", help: "Gilt für die Provider-Seite (unverschlüsseltes RTP); auf der Teams-Seite schützen ICE und SRTP. Woher der SBC Sprachpakete annimmt. safe = nur von der Adresse, die die Gegenstelle bei der Verbindung angegeben hat; Pakete von fremden Quellen werden verworfen (empfohlen). off = die Adresse wird nie umgelernt (strengste Stufe, für Gegenstellen mit öffentlicher Adresse). on = altes Verhalten, jede Quelle kann die Sprachverbindung übernehmen (CVE-2026-119293); nur für Gegenstellen hinter NAT. Wirksam nach «Übernehmen».", kind: Kind::Select, options: &["safe", "off", "on"], default: "safe", group: "System" },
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
            if key == "MAX_CALL_MINUTES" && n > 1440 {
                return Err(format!("{}: höchstens 1440 (24 Stunden)", f.label));
            }
            if (key == "MAX_CALLS_PER_USER" || key == "MAX_OUTBOUND_CALLS") && n > 10000 {
                return Err(format!("{}: höchstens 10000", f.label));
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
        "ALLOWED_COUNTRY_CODES" => {
            for cc in value.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                if cc.is_empty()
                    || cc.len() > 3
                    || !cc.chars().all(|c| c.is_ascii_digit())
                    || cc.starts_with('0')
                {
                    return Err(format!(
                        "Erlaubte Länder: «{cc}» ist keine Ländervorwahl (1–3 Ziffern, ohne +)"
                    ));
                }
            }
        }
        "RECORDING_DTMF_GROUP" => {
            let ok = value.is_empty()
                || (value.len() == 36
                    && value.chars().enumerate().all(|(i, c)| {
                        if [8, 13, 18, 23].contains(&i) {
                            c == '-'
                        } else {
                            c.is_ascii_hexdigit()
                        }
                    }));
            if !ok {
                return Err(
                    "Tastenkombination erlaubt für: Objekt-ID der Gruppe (GUID) angeben".into(),
                );
            }
        }
        "RECORDING_SHAREPOINT_SITE" => {
            if !value.is_empty() {
                let ok = reqwest::Url::parse(value)
                    .ok()
                    .filter(|u| u.scheme() == "https")
                    .filter(|u| u.host_str().is_some_and(|h| h.ends_with(".sharepoint.com")))
                    .filter(|u| u.path().starts_with("/sites/") || u.path().starts_with("/teams/"))
                    .is_some();
                if !ok {
                    return Err("Ablage in SharePoint: z. B. https://firma.sharepoint.com/sites/app-callrecording".into());
                }
            }
        }
        "RECORDING_NUMBERS" => {
            for n in value.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                let digits = n.strip_prefix('+').unwrap_or(n);
                if !(7..=15).contains(&digits.len())
                    || !digits.chars().all(|c| c.is_ascii_digit())
                    || digits.starts_with('0')
                {
                    return Err(format!("Aufzuzeichnende Nummern: «{n}» ist keine E.164-Nummer (z. B. +41441234560)"));
                }
            }
        }
        "BLOCKED_PREFIXES" => {
            for p in value.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                // +4190, 004190, 4190 (international) oder 0900 (national, mind. 0 + 2 Ziffern)
                let digits = p
                    .strip_prefix('+')
                    .or_else(|| p.strip_prefix("00"))
                    .unwrap_or(p);
                let national = digits.starts_with('0') && !p.starts_with('+');
                let ok = !digits.is_empty()
                    && digits.len() <= 12
                    && digits.chars().all(|c| c.is_ascii_digit())
                    && (!digits.starts_with('0')
                        || (national && !p.starts_with("00") && digits.len() >= 3));
                if !ok {
                    return Err(format!(
                        "Gesperrte Vorwahlen: «{p}» ist ungültig (z. B. 0848 national oder 881 / +4190 international)"
                    ));
                }
            }
        }
        "ALERT_MAIL_TO" => {
            for m in crate::alert::recipients(value) {
                if !valid_mail(&m) {
                    return Err(format!(
                        "Warnungen per E-Mail an: «{m}» ist keine E-Mail-Adresse"
                    ));
                }
            }
        }
        "ALERT_MAIL_FROM" => {
            if !value.is_empty() && !valid_mail(value) {
                return Err("Absender der Warnungen: keine gültige E-Mail-Adresse".into());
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

/// Einfache Prüfung einer E-Mail-Adresse (auch, damit sie gefahrlos in einer Graph-URL steht)
pub fn valid_mail(s: &str) -> bool {
    let Some((local, domain)) = s.split_once('@') else {
        return false;
    };
    !local.is_empty()
        && s.len() <= 254
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && local
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._+-'".contains(c))
        && domain
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".-".contains(c))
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
        assert!(validate("ALLOWED_COUNTRY_CODES", "41, 423,49").is_ok());
        assert!(validate("ALLOWED_COUNTRY_CODES", "").is_ok());
        assert!(validate("ALLOWED_COUNTRY_CODES", "+41").is_err());
        assert!(validate("ALLOWED_COUNTRY_CODES", "0041").is_err());
        assert!(validate("BLOCKED_PREFIXES", "881,4190").is_ok());
        assert!(validate("BLOCKED_PREFIXES", "88a").is_err());
        assert!(validate("BLOCKED_PREFIXES", "0848, +4190, 004184, 0186").is_ok());
        assert!(validate("BLOCKED_PREFIXES", "0").is_err());
        assert!(validate("BLOCKED_PREFIXES", "08").is_err());
        assert!(validate("BLOCKED_PREFIXES", "000").is_err());
        assert!(validate("BLOCKED_PREFIXES", "+0848").is_err());
        assert!(validate(
            "RECORDING_DTMF_GROUP",
            "3f2a6c1e-0000-4000-8000-0000000000aa"
        )
        .is_ok());
        assert!(validate("RECORDING_DTMF_GROUP", "SBC Aufzeichnung").is_err());
        assert!(validate(
            "RECORDING_SHAREPOINT_SITE",
            "https://firma.sharepoint.com/sites/app-callrecording"
        )
        .is_ok());
        assert!(validate(
            "RECORDING_SHAREPOINT_SITE",
            "http://firma.sharepoint.com/sites/x"
        )
        .is_err());
        assert!(validate("RECORDING_SHAREPOINT_SITE", "https://evil.example/sites/x").is_err());
        assert!(validate("MAX_CALL_MINUTES", "2000").is_err());
        assert!(validate("RECORDING_NUMBERS", "+41441234560, +41441234561").is_ok());
        assert!(validate("RECORDING_NUMBERS", "0441234560").is_err());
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
