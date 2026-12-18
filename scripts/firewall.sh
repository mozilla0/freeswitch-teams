#!/bin/sh
# Erstellt eine nftables-Tabelle, die die SIP-Ports des SBC absichert:
#   - TEAMS_TLS_PORT nur von den Microsoft-Netzen
#   - PROVIDER_SIP_PORT/PROVIDER_TLS_PORT nur aus PROVIDER_ALLOWED_CIDRS (falls gesetzt)
#   - RTP-Bereich offen (FreeSWITCH nimmt RTP nur für aktive Gespräche an)
#   - Event Socket 8021 nur lokal
#   - Knoten-Schnittstelle (CLUSTER_BIND) nur vom anderen SBC (CLUSTER_PEER_IP)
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
PROVIDER_SIP_PORT="$(get PROVIDER_SIP_PORT)";       PROVIDER_SIP_PORT="${PROVIDER_SIP_PORT:-5080}"
PROVIDER_TLS_PORT="$(get PROVIDER_TLS_PORT)";       PROVIDER_TLS_PORT="${PROVIDER_TLS_PORT:-5081}"
RTP_START_PORT="$(get RTP_START_PORT)"; RTP_START_PORT="${RTP_START_PORT:-40000}"
RTP_END_PORT="$(get RTP_END_PORT)";     RTP_END_PORT="${RTP_END_PORT:-40999}"
PROVIDER_ALLOWED_CIDRS="$(get PROVIDER_ALLOWED_CIDRS)"
CLUSTER_BIND="$(get CLUSTER_BIND)"
CLUSTER_PEER_IP="$(get CLUSTER_PEER_IP)"

TABLE=freeswitch_teams

if [ "${1:-}" = "--remove" ]; then
  nft delete table inet "$TABLE" 2>/dev/null && echo "Tabelle $TABLE entfernt." || echo "Tabelle $TABLE war nicht vorhanden."
  exit 0
fi

if [ -n "$PROVIDER_ALLOWED_CIDRS" ]; then
  PROVIDER_SET="elements = { $(echo "$PROVIDER_ALLOWED_CIDRS" | sed 's/,/, /g') }"
  PROVIDER_RULES="    tcp dport { $PROVIDER_SIP_PORT, $PROVIDER_TLS_PORT } ip saddr != @provider drop
    udp dport $PROVIDER_SIP_PORT ip saddr != @provider drop
    meta nfproto ipv6 tcp dport { $PROVIDER_SIP_PORT, $PROVIDER_TLS_PORT } drop
    meta nfproto ipv6 udp dport $PROVIDER_SIP_PORT drop"
else
  PROVIDER_SET=""
  PROVIDER_RULES="    # PROVIDER_ALLOWED_CIDRS ist leer: Provider-Ports bleiben offen"
fi

CLUSTER_RULES=""
if [ -n "$CLUSTER_BIND" ]; then
  CLUSTER_PORT="${CLUSTER_BIND##*:}"
  if [ -n "$CLUSTER_PEER_IP" ]; then
    CLUSTER_RULES="    # Knoten-Schnittstelle nur vom anderen SBC
    tcp dport $CLUSTER_PORT ip saddr != $CLUSTER_PEER_IP drop
    meta nfproto ipv6 tcp dport $CLUSTER_PORT drop"
  else
    echo "WARNUNG: CLUSTER_PEER_IP ist leer – Port $CLUSTER_PORT wird für alle gesperrt." >&2
    CLUSTER_RULES="    tcp dport $CLUSTER_PORT drop"
  fi
fi

RULESET="table inet $TABLE {
  set msteams {
    type ipv4_addr
    flags interval
    elements = { 52.112.0.0/14, 52.120.0.0/14 }
  }

  set provider {
    type ipv4_addr
    flags interval
    $PROVIDER_SET
  }

  chain input {
    type filter hook input priority filter - 1; policy accept;

    ct state established,related accept
    iif lo accept

    # Teams: SIP/TLS nur von Microsoft
    tcp dport $TEAMS_TLS_PORT ip saddr != @msteams drop
    meta nfproto ipv6 tcp dport $TEAMS_TLS_PORT drop

    # SIP-Provider
$PROVIDER_RULES

    # Event Socket nie von aussen
    tcp dport 8021 drop

$CLUSTER_RULES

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
