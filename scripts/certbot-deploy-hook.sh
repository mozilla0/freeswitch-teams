#!/bin/sh
# certbot-Deploy-Hook: übernimmt ein erneuertes Zertifikat in FreeSWITCH.
#
# Installation:
#   sudo install -m 0755 scripts/certbot-deploy-hook.sh /etc/letsencrypt/renewal-hooks/deploy/freeswitch-teams.sh
#
# Läuft im Hintergrund (docker exec -d), weil reload-tls.sh wartet, bis keine
# Gespräche mehr aktiv sind – certbot soll darauf nicht warten müssen.
set -eu

CONTAINER="${FREESWITCH_CONTAINER:-freeswitch-teams}"
SBC_FQDN="${SBC_FQDN:-}"

# Nur reagieren, wenn das erneuerte Zertifikat den SBC betrifft (falls SBC_FQDN gesetzt ist)
if [ -n "$SBC_FQDN" ] && [ -n "${RENEWED_DOMAINS:-}" ]; then
  case " $RENEWED_DOMAINS " in
    *" $SBC_FQDN "*) ;;
    *) exit 0 ;;
  esac
fi

if docker ps --format '{{.Names}}' | grep -qx "$CONTAINER"; then
  docker exec -d "$CONTAINER" /usr/local/bin/reload-tls.sh
  echo "Zertifikatswechsel in $CONTAINER angestossen."
else
  echo "Container $CONTAINER läuft nicht – Zertifikat wird beim nächsten Start geladen."
fi
