#!/bin/bash
set -euo pipefail
umask 077
export VM_HOME="$HOME/Library/Application Support/VacancyMonitor"
if [[ ! -x "$VM_HOME/vacancy-monitor" ]];then echo 'Сначала запустите Setup.command.'; exit 1;fi
"$VM_HOME/vacancy-monitor" report || { [[ -f "$VM_HOME/report.html" ]] || exit 1; echo 'Открываем прошлый отчёт.'; }
/usr/bin/open "$VM_HOME/report.html"
