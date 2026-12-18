#!/bin/sh
# Gesund, wenn FreeSWITCH läuft und beide SIP-Profile aktiv sind.
fs_cli -x 'status' 2>/dev/null | grep -q '^UP' || exit 1
status="$(fs_cli -x 'sofia status' 2>/dev/null)"
echo "$status" | grep -Eq '^[[:space:]]*teams[[:space:]]+profile.*RUNNING' || exit 1
echo "$status" | grep -Eq '^[[:space:]]*peoplefone[[:space:]]+profile.*RUNNING' || exit 1
exit 0
