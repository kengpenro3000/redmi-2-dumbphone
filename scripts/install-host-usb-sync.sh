#!/usr/bin/env bash
set -euo pipefail

# Устанавливает хук на хост-ПК: при подключении телефона по USB (поднятии 172.16.42.x)
# автоматически синхронизирует время на телефоне по SSH.

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
USER_NAME="${SUDO_USER:-$USER}"
USER_HOME="$(getent passwd "$USER_NAME" | cut -d: -f6)"

if command -v nmcli >/dev/null 2>&1 && [ -d /etc/NetworkManager/dispatcher.d ]; then
    HOOK="/etc/NetworkManager/dispatcher.d/99-phone-time-sync"
    sudo tee "$HOOK" >/dev/null <<EOF
#!/bin/sh
IFACE="\$1"
ACTION="\$2"
case "\$ACTION" in
    up|dhcp4-change)
        if ip -4 addr show dev "\$IFACE" 2>/dev/null | grep -q "172.16.42."; then
            EPOCH=\$(date -u +%s)
            su - "$USER_NAME" -c "ssh -o ConnectTimeout=5 -o BatchMode=yes -i '$USER_HOME/.ssh/id_ed25519' keng@172.16.42.1 'sudo -n date -u -s @'\${EPOCH}' >/dev/null && (sudo -n hwclock -w 2>/dev/null || true)'" >/dev/null 2>&1 || true
        fi
        ;;
esac
EOF
    sudo chmod 755 "$HOOK"
    echo "Установлен NetworkManager hook: $HOOK"
else
    echo "NetworkManager dispatcher не найден; используйте вручную: $SCRIPT_DIR/sync-time.sh"
fi
