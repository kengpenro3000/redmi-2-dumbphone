#!/usr/bin/env bash
set -euo pipefail

PHONE_HOST="${1:-keng@172.16.42.1}"
EPOCH="$(date -u +%s)"

ssh -o ConnectTimeout=5 -o BatchMode=yes "$PHONE_HOST" \
    "sudo -n date -u -s '@${EPOCH}' >/dev/null && (sudo -n hwclock -w 2>/dev/null || true) && date"
