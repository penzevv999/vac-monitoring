#!/bin/bash
set -euo pipefail
umask 077
app="$HOME/Library/Application Support/VacancyMonitor"
if [[ ! -x "$app/vacancy-monitor" || ! -s "$app/api-key" || ! -s "$app/folder-id" ]];then echo 'Сперва укажите ключ и каталог в Setup.command.';exit 1;fi
id=local.vacancymonitor.search
domain="gui/$(id -u)"
folder="$HOME/Library/LaunchAgents"
mkdir -p "$folder"
plist="$folder/$id.plist"
# launchd interprets calendar entries in the Mac's local time zone.
calendar(){
 local stamp h m
 stamp=$(/bin/date -u -j -f '%H:%M:%S' "$1" '+%s')
 read -r h m <<<"$(/bin/date -r "$stamp" '+%H %M')"
 printf '<dict><key>Hour</key><integer>%d</integer><key>Minute</key><integer>%d</integer></dict>' "$((10#$h))" "$((10#$m))"
}
morning=$(calendar '06:00:00')
evening=$(calendar '15:00:00')
escaped=$(printf '%s' "$app" | sed -e 's/&/\&amp;/g' -e 's/</\&lt;/g' -e 's/>/\&gt;/g')
cat > "$plist.new" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
 <key>Label</key><string>$id</string>
 <key>ProgramArguments</key><array><string>$escaped/vacancy-monitor</string><string>run</string></array>
 <key>StartCalendarInterval</key><array>$morning$evening</array>
 <key>ProcessType</key><string>Background</string>
 <key>StandardOutPath</key><string>$escaped/search.log</string>
 <key>StandardErrorPath</key><string>$escaped/errors.log</string>
</dict></plist>
PLIST
/usr/bin/plutil -lint "$plist.new"
if /bin/launchctl print "$domain/$id" >/dev/null 2>&1;then /bin/launchctl bootout "$domain/$id";fi
mv "$plist.new" "$plist"
/bin/launchctl bootstrap "$domain" "$plist"
echo 'Расписание включено. Поиск в 09:00 и 18:00 МСК. Отключение через Pause.command.'
