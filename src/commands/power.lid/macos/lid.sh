#!/bin/sh
# Lid sleep control for macOS laptops (MacBook).
# op=status : query SleepDisabled (pmset)
# op=on     : open -> no sleep on lid close (pmset -a disablesleep 1)
# op=off    : close -> normal lid sleep (pmset -a disablesleep 0)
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
  if [ "$sd" = "1" ]; then ls="false"; ns="true"; else ls="true"; ns="false"; fi
  out "{\"code\":$1,\"msg\":\"$2\",\"result\":{\"supported\":true,\"no_sleep\":$ns,\"lid_sleep\":$ls,\"sleep_disabled\":$sd,\"model\":\"$MODEL\",\"op\":\"$3\"}}"
}

finish_pending() {
  # $1 = op; tells console Terminal was opened and it should poll status
  if [ "$sd" = "1" ]; then ls="false"; ns="true"; else ls="true"; ns="false"; fi
  out "{\"code\":0,\"msg\":\"pending_terminal\",\"result\":{\"supported\":true,\"no_sleep\":$ns,\"lid_sleep\":$ls,\"sleep_disabled\":$sd,\"model\":\"$MODEL\",\"op\":\"$1\",\"pending\":true}}"
}

if [ "$OP" = "status" ]; then
  finish 0 ok status
fi

if [ "$OP" = "on" ]; then WANT=1; else WANT=0; fi

if [ "$sd" = "$WANT" ]; then
  finish 0 ok "$OP"
fi

# root / passwordless sudo already configured: instant, no Terminal needed
if [ "$(id -u)" = "0" ]; then
  "$PMSET" -a disablesleep "$WANT" >/dev/null 2>&1 || true
else
  sudo -n "$PMSET" -a disablesleep "$WANT" >/dev/null 2>&1 || true
fi

sd="$(read_sd)"
if [ "$sd" = "$WANT" ]; then
  finish 0 ok "$OP"
fi

# Broadcast agent runs in launchd background context; mirror device.lock: run
# pmset through a fresh Terminal.app window. Terminal runs `sudo pmset ...`:
# if sudoers NOPASSWD is configured it finishes instantly; otherwise Terminal
# shows the normal sudo Password prompt for the local user to authorize.
# The action returns immediately with pending=true; console polls status.
scriptf="/tmp/broadcast_lid_$$_$(date +%s).sh"
cat > "$scriptf" <<EOF
#!/bin/sh
/usr/bin/sudo /usr/bin/pmset -a disablesleep $WANT
rm -f "\$0"
EOF
chmod 700 "$scriptf" 2>/dev/null

nohup /usr/bin/osascript -e "tell application \"Terminal\" to do script \"/bin/sh $scriptf; exit\"" >/dev/null 2>&1 &
sd="$(read_sd)"
finish_pending "$OP"
