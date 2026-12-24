#!/bin/bash
set -euo pipefail
umask 077
export VM_HOME="$HOME/Library/Application Support/VacancyMonitor"
if [[ ! -x "$VM_HOME/vacancy-monitor" ]];then echo 'Сначала запустите Setup.command.'; exit 1;fi
echo 'Идёт поиск. Оставьте это окно открытым до завершения проверки.'
rc=0
"$VM_HOME/vacancy-monitor" run || rc=$?
if [[ -f "$VM_HOME/report.html" ]];then /usr/bin/open "$VM_HOME/report.html";fi
exit "$rc"
