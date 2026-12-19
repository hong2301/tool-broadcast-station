#!/bin/sh
# Lid sleep control for macOS laptops (MacBook).
# op=status : query SleepDisabled (pmset)
# op=on     : lid close -> sleep (pmset -a disablesleep 0)
# op=off    : lid close -> do nothing (pmset -a disablesleep 1, keep awake)
# Output unified JSON {"code":0,"msg":"ok","result":{...}}
OP="${1:-status}"
PMSET="/usr/bin/pmset"

out() { printf '%s\n' "$1"; exit 0; }

case "$OP" in
  status|on|off) ;;
  *) out '{"code":2,"msg":"bad op (status|on|off)","result":null}' ;;
esac

MODEL="$(/usr/sbin/sysctl -n hw.model 2>/dev/null || true)"
case "$MODEL" in
  MacBook*) ;;
  *) out "{\"code\":4,\"msg\":\"not a laptop\",\"result\":{\"supported\":false,\"model\":\"$MODEL\",\"op\":\"$OP\"}}" ;;
esac

read_sd() {
  raw="$($PMSET -g 2>/dev/null || true)"
  sd="$(printf '%s\n' "$raw" | awk '$1=="SleepDisabled"{print $2; exit}')"
  case "$sd" in 0|1) ;; *) sd=0 ;; esac
  printf '%s' "$sd"
}

sd="$(read_sd)"

finish() {
  # $1 = code, $2 = msg, $3 = op
  if [ "$sd" = "1" ]; then ls="false"; else ls="true"; fi
  out "{\"code\":$1,\"msg\":\"$2\",\"result\":{\"supported\":true,\"lid_sleep\":$ls,\"sleep_disabled\":$sd,\"model\":\"$MODEL\",\"op\":\"$3\"}}"
}

if [ "$OP" = "status" ]; then
  finish 0 ok status
fi

if [ "$OP" = "on" ]; then WANT=0; else WANT=1; fi

if [ "$sd" != "$WANT" ]; then
  if [ "$(id -u)" = "0" ]; then
    "$PMSET" -a disablesleep "$WANT" >/dev/null 2>&1 || true
  else
    sudo -n "$PMSET" -a disablesleep "$WANT" >/dev/null 2>&1 || true
  fi
fi

sd="$(read_sd)"
if [ "$sd" != "$WANT" ]; then
  finish 5 'need_sudo: 请配置 /usr/bin/pmset 免密 sudo' "$OP"
fi
finish 0 ok "$OP"
