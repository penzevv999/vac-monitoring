#!/bin/bash
set -euo pipefail
umask 077
cd "$(dirname "$0")"
app="$HOME/Library/Application Support/VacancyMonitor"
export VM_HOME="$app"
unset YANDEX_FOLDER_ID YANDEX_API_KEY
printf '\nVacancy Monitor · настройка для macOS на Apple Silicon\n\n'
if [[ -f SHA256.txt ]]; then
 /usr/bin/shasum -a 256 -c SHA256.txt || { echo "Контрольная сумма не совпала. Установка остановлена."; exit 1; }
fi
mkdir -p "$app"
chmod 700 "$app"
if [[ "$PWD" != "$app" ]]; then
 /usr/bin/install -m 700 vacancy-monitor "$app/vacancy-monitor.new"
 mv -f "$app/vacancy-monitor.new" "$app/vacancy-monitor"
 for f in Open.command Check.command Schedule.command Pause.command;do
   /usr/bin/install -m 700 "$f" "$app/$f"
 done
fi
"$app/vacancy-monitor" init
echo
echo 'Нужны идентификатор каталога и секретный ключ Yandex Search API.'
echo 'Ввод пустого ID сохранит текущие настройки и откроет историю без запросов.'
read -r -p 'Folder ID: ' folder
if [[ -n "$folder" ]];then
 if [[ ! "$folder" =~ ^[a-zA-Z0-9_-]{1,50}$ ]];then echo "Проверьте Folder ID.";exit 1;fi
 read -r -s -p 'Секретный API-ключ (символы скрыты): ' key
 echo
 if [[ -z "$key" || "$key" =~ [[:space:]] ]];then echo "Некорректный ключ. Данные не изменены."; exit 1;fi
 printf '%s\n' "$key" > "$app/api-key.new"
 unset key
 printf '%s\n' "$folder" > "$app/folder-id.new"
 chmod 600 "$app/api-key.new" "$app/folder-id.new"
 mv "$app/api-key.new" "$app/api-key"
 mv "$app/folder-id.new" "$app/folder-id"
 "$app/vacancy-monitor" report
 echo 'Поиск Яндекса платный. До 5 запросов за запуск, общий предел 320 за месяц.'
 echo 'Текущее расписание сохраняется, для отключения запустите Pause.command.'
 read -r -p 'Включить проверки в 09:00 и 18:00 МСК? Введите 1 для включения или Enter, чтобы пропустить. ' auto
 if [[ "$auto" == 1 ]];then /bin/bash "$app/Schedule.command";fi
fi
echo 'Готово. Для ручного поиска запустите Check.command. Для просмотра откройте Open.command.'
/usr/bin/open "$app/report.html"
