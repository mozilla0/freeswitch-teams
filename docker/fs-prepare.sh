#!/bin/sh
# Erzeugt aus den Umgebungsvariablen die generierten Konfigurationsteile
# und bereitet die TLS-Dateien für FreeSWITCH auf.
# Wird beim Start (entrypoint.sh) und beim Zertifikatswechsel (reload-tls.sh) aufgerufen.
set -eu

GEN_DIR=/var/lib/freeswitch/work/generated
TLS_DIR=/var/lib/freeswitch/work/tls
TPL_DIR=/etc/freeswitch/templates
# Gemeinsames Verzeichnis mit der Weboberfläche
SHARED_DIR=/var/lib/freeswitch-teams
SETTINGS_FILE="$SHARED_DIR/settings.env"

# Diese Werte dürfen über die Weboberfläche überschrieben werden
GUI_KEYS="PROVIDER_PROXY PROVIDER_USERNAME PROVIDER_PASSWORD PROVIDER_REALM PROVIDER_TRANSPORT
          PROVIDER_NUMBER_FORMAT PROVIDER_CALLER_ID_IN_FROM PROVIDER_ALLOWED_CIDRS
          DEFAULT_COUNTRY_CODE BLOCK_PREMIUM MAX_SESSIONS LOG_LEVEL TLS_VERIFY_POLICY
          ALLOWED_COUNTRY_CODES BLOCKED_PREFIXES MAX_CALLS_PER_USER MAX_OUTBOUND_CALLS MAX_CALL_MINUTES
          FRAUD_ALERT_PER_HOUR ABUSE_ALERT_PER_HOUR ALERT_MAIL_TO ALERT_MAIL_FROM RTP_AUTO_ADJUST RECORDING_NUMBERS RECORDING_ANNOUNCEMENT RECORDING_ANNOUNCEMENT_VOICE RECORDING_DTMF_KEY HOLD_MUSIC HOLD_MUSIC_TRACK"

fail() { echo "FEHLER: $*" >&2; exit 1; }

# Wert XML-sicher machen (für Attribute in value="...")
xml_escape() {
  printf '%s' "$1" | sed -e 's/&/\&amp;/g' -e 's/</\&lt;/g' -e 's/>/\&gt;/g' -e 's/"/\&quot;/g' -e "s/'/\&apos;/g"
}

prepare_tls() {
  : "${TLS_FULLCHAIN:?TLS_FULLCHAIN ist nicht gesetzt}"
  : "${TLS_PRIVKEY:?TLS_PRIVKEY ist nicht gesetzt}"
  [ -r "$TLS_FULLCHAIN" ] || fail "Zertifikat nicht lesbar: $TLS_FULLCHAIN"
  [ -r "$TLS_PRIVKEY" ] || fail "Privater Schlüssel nicht lesbar: $TLS_PRIVKEY"

  tmp="$(mktemp -d)"
  # Fullchain aufteilen: erstes Zertifikat = Server-Zertifikat, Rest = Zwischenzertifikate
  awk -v dir="$tmp" '
    /-----BEGIN CERTIFICATE-----/ { n++ }
    n == 1 { print > (dir "/leaf.pem") }
    n > 1  { print > (dir "/chain.pem") }
  ' "$TLS_FULLCHAIN"
  [ -s "$tmp/leaf.pem" ] || fail "Kein Zertifikat in $TLS_FULLCHAIN gefunden"
  touch "$tmp/chain.pem"

  # Prüfen, ob Schlüssel und Zertifikat zusammenpassen
  cert_pub="$(openssl x509 -in "$tmp/leaf.pem" -noout -pubkey | openssl sha256)"
  key_pub="$(openssl pkey -in "$TLS_PRIVKEY" -pubout | openssl sha256)"
  [ "$cert_pub" = "$key_pub" ] || fail "Zertifikat und privater Schlüssel passen nicht zusammen"

  # Ablaufdatum anzeigen und warnen, falls der FQDN nicht im Zertifikat steht
  echo "Zertifikat: $(openssl x509 -in "$tmp/leaf.pem" -noout -subject -enddate | tr '\n' ' ')"
  if ! openssl x509 -in "$tmp/leaf.pem" -noout -checkhost "$SBC_FQDN" | grep -q 'does match'; then
    echo "WARNUNG: $SBC_FQDN ist nicht im Zertifikat enthalten – Teams wird die Verbindung ablehnen." >&2
  fi

  # agent.pem: Server-Zertifikat + Schlüssel (wird Teams präsentiert)
  # cafile.pem: Zwischenzertifikate + System-CAs. OpenSSL baut daraus die Kette,
  # die mitgeschickt wird, und prüft damit das Zertifikat von Microsoft (DigiCert).
  umask 077
  cat "$tmp/leaf.pem" "$TLS_PRIVKEY" > "$TLS_DIR/agent.pem.new"
  cat "$tmp/chain.pem" /etc/ssl/certs/ca-certificates.crt > "$TLS_DIR/cafile.pem.new"
  mv "$TLS_DIR/agent.pem.new" "$TLS_DIR/agent.pem"
  mv "$TLS_DIR/cafile.pem.new" "$TLS_DIR/cafile.pem"
  # Erst Rechte, dann Besitzer (ohne CAP_FOWNER darf root fremde Dateien nicht mehr ändern)
  chmod 0600 "$TLS_DIR/agent.pem"
  chmod 0644 "$TLS_DIR/cafile.pem"
  chown freeswitch:freeswitch "$TLS_DIR/agent.pem" "$TLS_DIR/cafile.pem"

  # Kurzinfo zum Zertifikat für die Weboberfläche
  if [ -d "$SHARED_DIR" ]; then
    subject="$(openssl x509 -in "$tmp/leaf.pem" -noout -subject -nameopt RFC2253 | sed 's/^subject=//' | sed 's/["\\]//g')"
    not_after="$(openssl x509 -in "$tmp/leaf.pem" -noout -enddate -dateopt iso_8601 | sed 's/^notAfter=//')"
    issuer="$(openssl x509 -in "$tmp/leaf.pem" -noout -issuer -nameopt RFC2253 | sed 's/^issuer=//' | sed 's/["\\]//g')"
    printf '{"subject":"%s","issuer":"%s","not_after":"%s"}\n' "$subject" "$issuer" "$not_after" > "$SHARED_DIR/cert-info.json"
    chmod 0644 "$SHARED_DIR/cert-info.json"
  fi
  rm -rf "$tmp"
}

# Einstellungen aus der Weboberfläche laden (Format: KEY=Base64-Wert).
# Sie haben Vorrang vor der .env. Unbekannte Schlüssel werden ignoriert.
load_settings() {
  [ -f "$SETTINGS_FILE" ] || return 0
  echo "Lade Einstellungen aus der Weboberfläche ($SETTINGS_FILE)"
  while IFS= read -r line || [ -n "$line" ]; do
    case "$line" in ''|'#'*) continue ;; esac
    key="${line%%=*}"
    val_b64="${line#*=}"
    case " $(echo $GUI_KEYS) " in
      *" $key "*) ;;
      *) echo "WARNUNG: Unbekannter Schlüssel in $SETTINGS_FILE ignoriert: $key" >&2; continue ;;
    esac
    if ! val="$(printf '%s' "$val_b64" | base64 -d 2>/dev/null)"; then
      echo "WARNUNG: Ungültiger Wert für $key in $SETTINGS_FILE ignoriert" >&2
      continue
    fi
    export "$key=$val"
  done < "$SETTINGS_FILE"
}

render_config() {
  load_settings

  # Pflichtwerte
  : "${SBC_FQDN:?SBC_FQDN ist nicht gesetzt}"
  : "${PROVIDER_PROXY:?PROVIDER_PROXY ist nicht gesetzt}"
  : "${PROVIDER_USERNAME:?PROVIDER_USERNAME ist nicht gesetzt}"
  : "${PROVIDER_PASSWORD:?PROVIDER_PASSWORD ist nicht gesetzt}"
  : "${ESL_PASSWORD:?ESL_PASSWORD ist nicht gesetzt}"

  # Standardwerte
  export LOCAL_IP="${LOCAL_IP:-}"
  export PUBLIC_IP="${PUBLIC_IP:-}"
  export TEAMS_TLS_PORT="${TEAMS_TLS_PORT:-5061}"
  export PROVIDER_SIP_PORT="${PROVIDER_SIP_PORT:-5080}"
  export PROVIDER_TLS_PORT="${PROVIDER_TLS_PORT:-5081}"
  export RTP_START_PORT="${RTP_START_PORT:-40000}"
  export RTP_END_PORT="${RTP_END_PORT:-40999}"
  # Realm leer = Hostname aus PROVIDER_PROXY (ohne Port)
  export PROVIDER_REALM="${PROVIDER_REALM:-$(echo "$PROVIDER_PROXY" | sed -e 's/^sips\{0,1\}://' -e 's/:[0-9]*$//')}"
  export PROVIDER_TRANSPORT="${PROVIDER_TRANSPORT:-udp}"
  export PROVIDER_CALLER_ID_IN_FROM="${PROVIDER_CALLER_ID_IN_FROM:-true}"
  export PROVIDER_NUMBER_FORMAT="${PROVIDER_NUMBER_FORMAT:-plus}"
  export PROVIDER_ALLOWED_CIDRS="${PROVIDER_ALLOWED_CIDRS:-}"
  export DEFAULT_COUNTRY_CODE="${DEFAULT_COUNTRY_CODE:-41}"
  export TLS_VERIFY_POLICY="${TLS_VERIFY_POLICY:-out}"
  export LOG_LEVEL="${LOG_LEVEL:-info}"
  export MAX_SESSIONS="${MAX_SESSIONS:-50}"
  export BLOCK_PREMIUM="${BLOCK_PREMIUM:-true}"
  # Schutz vor Missbrauch (Leerwert bewusst erlaubt: ALLOWED_COUNTRY_CODES= heisst «alle Länder»)
  export ALLOWED_COUNTRY_CODES="${ALLOWED_COUNTRY_CODES-41,423,49,43,33,39}"
  export BLOCKED_PREFIXES="${BLOCKED_PREFIXES-870,881,882,883,979,808}"
  export MAX_CALLS_PER_USER="${MAX_CALLS_PER_USER:-2}"
  export MAX_OUTBOUND_CALLS="${MAX_OUTBOUND_CALLS:-10}"
  export MAX_CALL_MINUTES="${MAX_CALL_MINUTES:-240}"
  # Gesprächsaufzeichnung (leer = aus)
  export RECORDING_NUMBERS="${RECORDING_NUMBERS:-}"
  export RECORDING_ANNOUNCEMENT="${RECORDING_ANNOUNCEMENT:-true}"
  # Ohne Einstellung gilt eine eigene Datei im Ordner sounds/ (wie bis Version 0.10)
  if [ -z "${RECORDING_ANNOUNCEMENT_VOICE:-}" ] && [ -r /etc/freeswitch-teams/sounds/aufzeichnung.wav ]; then
    RECORDING_ANNOUNCEMENT_VOICE=eigene
  fi
  export RECORDING_ANNOUNCEMENT_VOICE="${RECORDING_ANNOUNCEMENT_VOICE:-maennlich}"
  # Wartemusik, wenn die Gegenseite hält (true/false)
  export HOLD_MUSIC="${HOLD_MUSIC:-true}"

  # Schutz vor RTP-Übernahme (RTP Bleed/Inject), nur Provider-Seite (Teams: ICE und SRTP):
  #   safe = Medien nur von der Adresse aus dem SDP übernehmen, fremde Quellen verwerfen (Standard)
  #   off  = Medienadresse nie umlernen (alle Gegenstellen mit öffentlicher Adresse)
  #   on   = altes Verhalten von FreeSWITCH (lernt jede Quelle, nur für Gegenstellen hinter NAT)
  export RTP_AUTO_ADJUST="${RTP_AUTO_ADJUST:-safe}"
  case "$RTP_AUTO_ADJUST" in
    safe) RTP_AUTOADJ_DISABLE=false; RTP_AUTOADJ_WAIT_MS=2000; RTP_NOT_ADVERTISED_REJECT=10 ;;
    off)  RTP_AUTOADJ_DISABLE=true;  RTP_AUTOADJ_WAIT_MS=2000; RTP_NOT_ADVERTISED_REJECT=10 ;;
    on)   RTP_AUTOADJ_DISABLE=false; RTP_AUTOADJ_WAIT_MS=0;    RTP_NOT_ADVERTISED_REJECT=0
          echo "WARNUNG: RTP_AUTO_ADJUST=on – fremde RTP-Quellen können Gespräche übernehmen (CVE-2026-119293)." >&2 ;;
    *) fail "RTP_AUTO_ADJUST muss safe, off oder on sein" ;;
  esac
  export RTP_AUTOADJ_DISABLE RTP_AUTOADJ_WAIT_MS RTP_NOT_ADVERTISED_REJECT

  case "$PROVIDER_TRANSPORT" in udp|tcp|tls) ;; *) fail "PROVIDER_TRANSPORT muss udp, tcp oder tls sein" ;; esac
  case "$PROVIDER_NUMBER_FORMAT" in plus|digits|00|national) ;; *) fail "PROVIDER_NUMBER_FORMAT muss plus, digits, 00 oder national sein" ;; esac
  case "$TLS_VERIFY_POLICY" in none|out|in|all) ;; *) fail "TLS_VERIFY_POLICY muss none, out, in oder all sein" ;; esac

  # IP-Adressen: leer = automatisch
  # LOCAL_IP leer -> FreeSWITCH ermittelt die Adresse selbst (local_ip_v4)
  # PUBLIC_IP leer -> Auflösung des FQDN per DNS beim Start
  if [ -z "$LOCAL_IP" ]; then
    LOCAL_IP_VALUE='$${local_ip_v4}'
  else
    LOCAL_IP_VALUE="$LOCAL_IP"
  fi
  if [ -z "$PUBLIC_IP" ]; then
    PUBLIC_IP_VALUE="host:$SBC_FQDN"
  else
    PUBLIC_IP_VALUE="$PUBLIC_IP"
  fi
  export LOCAL_IP_VALUE PUBLIC_IP_VALUE

  # Werte für XML escapen
  X_SBC_FQDN="$(xml_escape "$SBC_FQDN")"
  X_PROVIDER_USERNAME="$(xml_escape "$PROVIDER_USERNAME")"
  X_PROVIDER_PASSWORD="$(xml_escape "$PROVIDER_PASSWORD")"
  X_PROVIDER_REALM="$(xml_escape "$PROVIDER_REALM")"
  X_PROVIDER_PROXY="$(xml_escape "$PROVIDER_PROXY")"
  X_ESL_PASSWORD="$(xml_escape "$ESL_PASSWORD")"
  export X_SBC_FQDN X_PROVIDER_USERNAME X_PROVIDER_PASSWORD X_PROVIDER_REALM X_PROVIDER_PROXY X_ESL_PASSWORD

  # Missbrauchsschutz: Listen in reguläre Ausdrücke für den Dialplan umwandeln
  for n in "$MAX_CALLS_PER_USER" "$MAX_OUTBOUND_CALLS" "$MAX_CALL_MINUTES"; do
    case "$n" in ''|*[!0-9]*) fail "MAX_CALLS_PER_USER, MAX_OUTBOUND_CALLS und MAX_CALL_MINUTES müssen Zahlen sein" ;; esac
  done
  digits_list() { # "41, 423" -> "41|423" in $dl_out; prüft die Einträge
    dl_out=""
    for d in $(printf '%s' "$1" | tr ',' ' '); do
      case "$d" in 0*|*[!0-9]*) fail "$2: ungültiger Eintrag «$d»" ;; esac
      dl_out="${dl_out:+$dl_out|}$d"
    done
  }
  digits_list "$ALLOWED_COUNTRY_CODES" ALLOWED_COUNTRY_CODES; cc_list="$dl_out"
  # Gesperrte Vorwahlen: international (881, +4190, 004190) oder national (0848 -> +41848)
  bp_list=""
  for d in $(printf '%s' "$BLOCKED_PREFIXES" | tr ',' ' '); do
    case "$d" in
      +*) d="${d#+}" ;;
      00*) d="${d#00}" ;;
      0??*) d="${DEFAULT_COUNTRY_CODE}${d#0}" ;;
    esac
    case "$d" in ''|0*|*[!0-9]*) fail "BLOCKED_PREFIXES: ungültiger Eintrag «$d»" ;; esac
    bp_list="${bp_list:+$bp_list|}$d"
  done
  # (?!) passt nie – so bleibt die Regel wirkungslos, wenn die Liste leer ist
  if [ -n "$cc_list" ]; then INTL_DENY_REGEX="^\\+(?!(?:$cc_list))"; else INTL_DENY_REGEX='(?!)'; fi
  if [ -n "$bp_list" ]; then BLOCKED_PREFIX_REGEX="^\\+(?:$bp_list)"; else BLOCKED_PREFIX_REGEX='(?!)'; fi
  MAX_CALL_SECONDS=$((MAX_CALL_MINUTES * 60))

  # Gesprächsaufzeichnung: Nummern der Teams-Seite, mit oder ohne + im Vergleich
  rec_list=""
  for n in $(printf '%s' "$RECORDING_NUMBERS" | tr ',' ' '); do
    echo "$n" | grep -Eq '^\+?[1-9][0-9]{6,14}$' || fail "RECORDING_NUMBERS: ungültige Nummer «$n» (E.164, z. B. +41441234560)"
    rec_list="${rec_list:+$rec_list|}${n#+}"
  done
  if [ -n "$rec_list" ]; then RECORDING_REGEX="^\\+?(?:$rec_list)$"; else RECORDING_REGEX='(?!)'; fi
  case "$RECORDING_ANNOUNCEMENT" in true|false) ;; *) fail "RECORDING_ANNOUNCEMENT muss true oder false sein" ;; esac
  # Tastenkombination * + Ziffer zum Starten der Aufzeichnung aus Teams (leer = aus)
  export RECORDING_DTMF_KEY="${RECORDING_DTMF_KEY:-}"
  case "$RECORDING_DTMF_KEY" in ''|[0-9]) ;; *) fail "RECORDING_DTMF_KEY muss leer oder eine Ziffer 0–9 sein" ;; esac
  # Wer die Taste nutzen darf: von der Weboberfläche aus der Entra-Gruppe erzeugt (sonst alle)
  RECORDING_DTMF_NUMBERS='.*'
  if [ -r /var/lib/freeswitch-teams/recording-dtmf-numbers ]; then
    RECORDING_DTMF_NUMBERS=$(head -c 20000 /var/lib/freeswitch-teams/recording-dtmf-numbers)
    case "$RECORDING_DTMF_NUMBERS" in *[!0-9a-z\\\^\$\(\)\?\:\|\+\!\.\*]*) RECORDING_DTMF_NUMBERS='(?!)' ;; esac
  fi
  export RECORDING_DTMF_NUMBERS
  # Stimme der Ansage: mitgeliefert (männlich/weiblich) oder eigene Datei.
  # Eigene Datei: in der Weboberfläche hochgeladen, sonst sounds/aufzeichnung.wav im Repo-Verzeichnis.
  case "$RECORDING_ANNOUNCEMENT_VOICE" in
    maennlich|weiblich)
      RECORDING_ANNOUNCEMENT_FILE="/etc/freeswitch/sounds/aufzeichnung-${RECORDING_ANNOUNCEMENT_VOICE}.wav" ;;
    eigene)
      if [ -r /var/lib/freeswitch-teams/sounds/aufzeichnung-eigene.wav ]; then
        RECORDING_ANNOUNCEMENT_FILE=/var/lib/freeswitch-teams/sounds/aufzeichnung-eigene.wav
      elif [ -r /etc/freeswitch-teams/sounds/aufzeichnung.wav ]; then
        RECORDING_ANNOUNCEMENT_FILE=/etc/freeswitch-teams/sounds/aufzeichnung.wav
      else
        echo "WARNUNG: Keine eigene Ansage vorhanden – verwende die männliche Stimme" >&2
        RECORDING_ANNOUNCEMENT_FILE=/etc/freeswitch/sounds/aufzeichnung-maennlich.wav
      fi ;;
    *) fail "RECORDING_ANNOUNCEMENT_VOICE muss maennlich, weiblich oder eigene sein" ;;
  esac
  export RECORDING_REGEX RECORDING_ANNOUNCEMENT_FILE

  # Wartemusik: mitgelieferte Melodie oder eigene Datei (hochgeladen bzw. sounds/wartemusik.wav)
  if [ -z "${HOLD_MUSIC_TRACK:-}" ] && [ -r /etc/freeswitch-teams/sounds/wartemusik.wav ]; then
    HOLD_MUSIC_TRACK=eigene
  fi
  HOLD_MUSIC_TRACK="${HOLD_MUSIC_TRACK:-arpeggio}"
  case "$HOLD_MUSIC_TRACK" in
    arpeggio|klavier) hold_file="/etc/freeswitch/sounds/wartemusik-${HOLD_MUSIC_TRACK}.wav" ;;
    eigene)
      if [ -r /var/lib/freeswitch-teams/sounds/wartemusik-eigene.wav ]; then
        hold_file=/var/lib/freeswitch-teams/sounds/wartemusik-eigene.wav
      elif [ -r /etc/freeswitch-teams/sounds/wartemusik.wav ]; then
        hold_file=/etc/freeswitch-teams/sounds/wartemusik.wav
      else
        echo "WARNUNG: Keine eigene Wartemusik vorhanden – verwende Melodie 1" >&2
        hold_file=/etc/freeswitch/sounds/wartemusik-arpeggio.wav
      fi ;;
    *) fail "HOLD_MUSIC_TRACK muss arpeggio, klavier oder eigene sein" ;;
  esac
  case "$HOLD_MUSIC" in
    true) PROVIDER_HOLD_MUSIC="$hold_file" ;;
    false) PROVIDER_HOLD_MUSIC=silence ;;
    *) fail "HOLD_MUSIC muss true oder false sein" ;;
  esac
  export PROVIDER_HOLD_MUSIC
  export INTL_DENY_REGEX BLOCKED_PREFIX_REGEX MAX_CALL_SECONDS

  # Zulässige Provider-Netze als ACL-Knoten
  if [ -n "$PROVIDER_ALLOWED_CIDRS" ]; then
    PROVIDER_ACL_DEFAULT=deny
    PROVIDER_ACL_NODES=""
    for cidr in $(echo "$PROVIDER_ALLOWED_CIDRS" | tr ',' ' '); do
      echo "$cidr" | grep -Eq '^[0-9]{1,3}(\.[0-9]{1,3}){3}(/[0-9]{1,2})?$' || fail "Ungültiges Netz in PROVIDER_ALLOWED_CIDRS: $cidr"
      case "$cidr" in */*) ;; *) cidr="$cidr/32" ;; esac
      PROVIDER_ACL_NODES="$PROVIDER_ACL_NODES      <node type=\"allow\" cidr=\"$cidr\"/>
"
    done
  else
    echo "WARNUNG: PROVIDER_ALLOWED_CIDRS ist leer – eingehende Anrufe auf dem Provider-Profil werden von jeder IP angenommen." >&2
    PROVIDER_ACL_DEFAULT=allow
    PROVIDER_ACL_NODES=""
  fi
  export PROVIDER_ACL_DEFAULT PROVIDER_ACL_NODES

  vars='${X_SBC_FQDN} ${LOCAL_IP_VALUE} ${PUBLIC_IP_VALUE} ${TEAMS_TLS_PORT} ${PROVIDER_SIP_PORT} ${PROVIDER_TLS_PORT}
        ${RTP_START_PORT} ${RTP_END_PORT} ${X_PROVIDER_USERNAME} ${X_PROVIDER_PASSWORD} ${X_PROVIDER_REALM} ${X_PROVIDER_PROXY}
        ${PROVIDER_TRANSPORT} ${PROVIDER_CALLER_ID_IN_FROM} ${PROVIDER_NUMBER_FORMAT} ${DEFAULT_COUNTRY_CODE}
        ${TLS_VERIFY_POLICY} ${LOG_LEVEL} ${MAX_SESSIONS} ${X_ESL_PASSWORD} ${PROVIDER_ACL_DEFAULT}
        ${PROVIDER_ACL_NODES} ${BLOCK_PREMIUM} ${INTL_DENY_REGEX} ${BLOCKED_PREFIX_REGEX}
        ${MAX_CALLS_PER_USER} ${MAX_OUTBOUND_CALLS} ${MAX_CALL_SECONDS}
        ${RECORDING_REGEX} ${RECORDING_ANNOUNCEMENT} ${RECORDING_DTMF_KEY} ${RECORDING_DTMF_NUMBERS} ${RECORDING_ANNOUNCEMENT_FILE} ${PROVIDER_HOLD_MUSIC}
        ${RTP_AUTOADJ_DISABLE} ${RTP_AUTOADJ_WAIT_MS} ${RTP_NOT_ADVERTISED_REJECT}'

  umask 027
  for tpl in "$TPL_DIR"/*.tpl; do
    out="$GEN_DIR/$(basename "$tpl" .tpl)"
    envsubst "$vars" < "$tpl" > "$out.new"
    mv "$out.new" "$out"
  done
  chown -R freeswitch:freeswitch "$GEN_DIR"

  # fs_cli-Konfiguration (nur im Container, für reload-tls.sh und docker exec)
  umask 077
  printf '[default]\nhost => 127.0.0.1\nport => 8021\npassword => %s\n' "$ESL_PASSWORD" > /run/freeswitch/fs_cli.conf
}

# Arbeitsverzeichnisse (tmpfs bei read_only)
mkdir -p "$GEN_DIR" "$TLS_DIR" /run/freeswitch
chown freeswitch:freeswitch "$GEN_DIR" "$TLS_DIR"

# Aufnahmen im gemeinsamen Verzeichnis: FreeSWITCH schreibt, die Weboberfläche
# (Gruppe 10001) lädt hoch und löscht. setgid, damit neue Dateien die Gruppe erben.
# chmod vor chown: ohne CAP_FOWNER darf root fremde Dateien nicht mehr umstellen
if [ ! -d "$SHARED_DIR/recordings" ]; then
  mkdir -p "$SHARED_DIR/recordings"
  chmod 2770 "$SHARED_DIR/recordings"
  chown freeswitch:10001 "$SHARED_DIR/recordings"
fi

case "${1:-all}" in
  all)    render_config; prepare_tls ;;
  config) render_config ;;
  tls)    prepare_tls ;;
  *)      fail "Unbekannter Modus: $1" ;;
esac
