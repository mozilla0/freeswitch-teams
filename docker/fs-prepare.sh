#!/bin/sh
# Erzeugt aus den Umgebungsvariablen die generierten Konfigurationsteile
# und bereitet die TLS-Dateien für FreeSWITCH auf.
# Wird beim Start (entrypoint.sh) und beim Zertifikatswechsel (reload-tls.sh) aufgerufen.
set -eu

GEN_DIR=/var/lib/freeswitch/generated
TLS_DIR=/var/lib/freeswitch/tls
TPL_DIR=/etc/freeswitch/templates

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
  chown freeswitch:freeswitch "$TLS_DIR/agent.pem" "$TLS_DIR/cafile.pem"
  chmod 0600 "$TLS_DIR/agent.pem"
  chmod 0644 "$TLS_DIR/cafile.pem"
  rm -rf "$tmp"
}

render_config() {
  # Pflichtwerte
  : "${SBC_FQDN:?SBC_FQDN ist nicht gesetzt}"
  : "${PF_USERNAME:?PF_USERNAME ist nicht gesetzt}"
  : "${PF_PASSWORD:?PF_PASSWORD ist nicht gesetzt}"
  : "${ESL_PASSWORD:?ESL_PASSWORD ist nicht gesetzt}"

  # Standardwerte
  export LOCAL_IP="${LOCAL_IP:-}"
  export PUBLIC_IP="${PUBLIC_IP:-}"
  export TEAMS_TLS_PORT="${TEAMS_TLS_PORT:-5061}"
  export PF_SIP_PORT="${PF_SIP_PORT:-5080}"
  export PF_TLS_PORT="${PF_TLS_PORT:-5081}"
  export RTP_START_PORT="${RTP_START_PORT:-40000}"
  export RTP_END_PORT="${RTP_END_PORT:-40999}"
  export PF_REALM="${PF_REALM:-sip.peoplefone.ch}"
  export PF_PROXY="${PF_PROXY:-sip.peoplefone.ch}"
  export PF_TRANSPORT="${PF_TRANSPORT:-udp}"
  export PF_CALLER_ID_IN_FROM="${PF_CALLER_ID_IN_FROM:-true}"
  export PF_NUMBER_FORMAT="${PF_NUMBER_FORMAT:-plus}"
  export PF_ALLOWED_CIDRS="${PF_ALLOWED_CIDRS:-}"
  export DEFAULT_COUNTRY_CODE="${DEFAULT_COUNTRY_CODE:-41}"
  export TLS_VERIFY_POLICY="${TLS_VERIFY_POLICY:-out}"
  export LOG_LEVEL="${LOG_LEVEL:-info}"
  export MAX_SESSIONS="${MAX_SESSIONS:-50}"
  export BLOCK_PREMIUM="${BLOCK_PREMIUM:-true}"

  case "$PF_TRANSPORT" in udp|tcp|tls) ;; *) fail "PF_TRANSPORT muss udp, tcp oder tls sein" ;; esac
  case "$PF_NUMBER_FORMAT" in plus|digits|00|national) ;; *) fail "PF_NUMBER_FORMAT muss plus, digits, 00 oder national sein" ;; esac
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
  X_PF_USERNAME="$(xml_escape "$PF_USERNAME")"
  X_PF_PASSWORD="$(xml_escape "$PF_PASSWORD")"
  X_PF_REALM="$(xml_escape "$PF_REALM")"
  X_PF_PROXY="$(xml_escape "$PF_PROXY")"
  X_ESL_PASSWORD="$(xml_escape "$ESL_PASSWORD")"
  export X_SBC_FQDN X_PF_USERNAME X_PF_PASSWORD X_PF_REALM X_PF_PROXY X_ESL_PASSWORD

  # Zulässige peoplefone-Netze als ACL-Knoten
  if [ -n "$PF_ALLOWED_CIDRS" ]; then
    PF_ACL_DEFAULT=deny
    PF_ACL_NODES=""
    for cidr in $(echo "$PF_ALLOWED_CIDRS" | tr ',' ' '); do
      echo "$cidr" | grep -Eq '^[0-9]{1,3}(\.[0-9]{1,3}){3}(/[0-9]{1,2})?$' || fail "Ungültiges Netz in PF_ALLOWED_CIDRS: $cidr"
      case "$cidr" in */*) ;; *) cidr="$cidr/32" ;; esac
      PF_ACL_NODES="$PF_ACL_NODES      <node type=\"allow\" cidr=\"$cidr\"/>
"
    done
  else
    echo "WARNUNG: PF_ALLOWED_CIDRS ist leer – eingehende Anrufe auf dem peoplefone-Profil werden von jeder IP angenommen." >&2
    PF_ACL_DEFAULT=allow
    PF_ACL_NODES=""
  fi
  export PF_ACL_DEFAULT PF_ACL_NODES

  vars='${X_SBC_FQDN} ${LOCAL_IP_VALUE} ${PUBLIC_IP_VALUE} ${TEAMS_TLS_PORT} ${PF_SIP_PORT} ${PF_TLS_PORT}
        ${RTP_START_PORT} ${RTP_END_PORT} ${X_PF_USERNAME} ${X_PF_PASSWORD} ${X_PF_REALM} ${X_PF_PROXY}
        ${PF_TRANSPORT} ${PF_CALLER_ID_IN_FROM} ${PF_NUMBER_FORMAT} ${DEFAULT_COUNTRY_CODE}
        ${TLS_VERIFY_POLICY} ${LOG_LEVEL} ${MAX_SESSIONS} ${X_ESL_PASSWORD} ${PF_ACL_DEFAULT}
        ${PF_ACL_NODES} ${BLOCK_PREMIUM}'

  umask 027
  for tpl in "$TPL_DIR"/*.tpl; do
    out="$GEN_DIR/$(basename "$tpl" .tpl)"
    envsubst "$vars" < "$tpl" > "$out.new"
    mv "$out.new" "$out"
  done
  chown -R freeswitch:freeswitch "$GEN_DIR"

  # fs_cli-Konfiguration (nur im Container, für reload-tls.sh und docker exec)
  umask 077
  printf '[default]\nhost => 127.0.0.1\nport => 8021\npassword => %s\n' "$ESL_PASSWORD" > /etc/fs_cli.conf
}

case "${1:-all}" in
  all)    render_config; prepare_tls ;;
  config) render_config ;;
  tls)    prepare_tls ;;
  *)      fail "Unbekannter Modus: $1" ;;
esac
