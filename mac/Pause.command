#!/bin/bash
set -euo pipefail
id=local.vacancymonitor.search
target="gui/$(id -u)/$id"
if /bin/launchctl print "$target" >/dev/null 2>&1;then /bin/launchctl bootout "$target";fi
rm -f "$HOME/Library/LaunchAgents/$id.plist"
echo 'Автоматические проверки выключены. История и ручной поиск доступны.'
