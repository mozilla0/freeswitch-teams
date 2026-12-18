#!/bin/sh
# Erstellt eine nftables-Tabelle, die die SIP-Ports des SBC absichert:
#   - TEAMS_TLS_PORT nur von den Microsoft-Netzen
#   - PF_SIP_PORT/PF_TLS_PORT nur aus PF_ALLOWED_CIDRS (falls gesetzt)
#   - RTP-Bereich offen (FreeSWITCH nimmt RTP nur für aktive Gespräche an)
#   - Event Socket 8021 nur lokal
# Andere Regeln auf dem Host bleiben unberührt (eigene Tabelle «freeswitch_teams»).
#
# Aufruf:  sudo scripts/firewall.sh            # anwenden
#          scripts/firewall.sh --print         # nur anzeigen
#          sudo scripts/firewall.sh --remove   # Tabelle entfernen
set -eu

cd "$(dirname "$0")/.."
[ -f .env ] || { echo "FEHLER: .env nicht gefunden" >&2; exit 1; }

# Nur die benötigten Werte aus der .env lesen (nicht die ganze Datei ausführen)
get() { sed -n "s/^$1=//p" .env | tail -n1 | tr -d '\r' | sed -e 's/^"//' -e 's/"$//'; }

TEAMS_TLS_PORT="$(get TEAMS_TLS_PORT)"; TEAMS_TLS_PORT="${TEAMS_TLS_PORT:-5061}"
PF_SIP_PORT="$(get PF_SIP_PORT)";       PF_SIP_PORT="${PF_SIP_PORT:-5080}"
PF_TLS_PORT="$(get PF_TLS_PORT)";       PF_TLS_PORT="${PF_TLS_PORT:-5081}"
RTP_START_PORT="$(get RTP_START_PORT)"; RTP_START_PORT="${RTP_START_PORT:-40000}"
RTP_END_PORT="$(get RTP_END_PORT)";     RTP_END_PORT="${RTP_END_PORT:-40999}"
PF_ALLOWED_CIDRS="$(get PF_ALLOWED_CIDRS)"

TABLE=freeswitch_teams

if [ "${1:-}" = "--remove" ]; then
  nft delete table inet "$TABLE" 2>/dev/null && echo "Tabelle $TABLE entfernt." || echo "Tabelle $TABLE war nicht vorhanden."
  exit 0
fi

if [ -n "$PF_ALLOWED_CIDRS" ]; then
  PF_SET="elements = { $(echo "$PF_ALLOWED_CIDRS" | sed 's/,/, /g') }"
  PF_RULES="    tcp dport { $PF_SIP_PORT, $PF_TLS_PORT } ip saddr != @peoplefone drop
    udp dport $PF_SIP_PORT ip saddr != @peoplefone drop
    meta nfproto ipv6 tcp dport { $PF_SIP_PORT, $PF_TLS_PORT } drop
    meta nfproto ipv6 udp dport $PF_SIP_PORT drop"
else
  PF_SET=""
  PF_RULES="    # PF_ALLOWED_CIDRS ist leer: peoplefone-Ports bleiben offen"
fi

RULESET="table inet $TABLE {
  set msteams {
    type ipv4_addr
    flags interval
    elements = { 52.112.0.0/14, 52.122.0.0/15 }
  }

  set peoplefone {
    type ipv4_addr
    flags interval
    $PF_SET
  }

  chain input {
    type filter hook input priority filter - 1; policy accept;

    ct state established,related accept
    iif lo accept

    # Teams: SIP/TLS nur von Microsoft
    tcp dport $TEAMS_TLS_PORT ip saddr != @msteams drop
    meta nfproto ipv6 tcp dport $TEAMS_TLS_PORT drop

    # peoplefone
$PF_RULES

    # Event Socket nie von aussen
    tcp dport 8021 drop

    # RTP
    udp dport $RTP_START_PORT-$RTP_END_PORT accept
  }
}"

if [ "${1:-}" = "--print" ]; then
  echo "$RULESET"
  exit 0
fi

command -v nft >/dev/null || { echo "FEHLER: nft nicht gefunden (apt install nftables)" >&2; exit 1; }
nft delete table inet "$TABLE" 2>/dev/null || true
echo "$RULESET" | nft -f -
echo "nftables-Tabelle $TABLE geladen."
echo "Dauerhaft machen: scripts/firewall.sh --print | sudo tee /etc/nftables.d/freeswitch-teams.nft"
echo "und in /etc/nftables.conf einbinden: include \"/etc/nftables.d/*.nft\""
