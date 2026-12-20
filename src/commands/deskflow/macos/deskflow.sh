#!/bin/sh
# DeskFlow launcher for macOS (status / on / off).
# Output unified JSON {"code":0,"msg":"ok","result":{...}}
OP="${1:-status}"

out() { printf '%s\n' "$1"; exit 0; }

case "$OP" in
  status|on|off) ;;
  *) out '{"code":2,"msg":"bad op (status|on|off)","result":null}' ;;
esac

APP=""
for a in /Applications/Deskflow.app /Applications/DeskFlow.app "$HOME/Applications/Deskflow.app" "$HOME/Applications/DeskFlow.app"; do
  if [ -d "$a" ] && [ -f "$a/Contents/Info.plist" ]; then APP="$a"; break; fi
done

if [ -z "$APP" ]; then
  out "{\"code\":4,\"msg\":\"DeskFlow 未安装\",\"result\":{\"installed\":false,\"running\":false,\"op\":\"$OP\"}}"
fi

BUNDLE_ID="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$APP/Contents/Info.plist" 2>/dev/null | tr -cd 'A-Za-z0-9._-')"
APP_NAME="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleName' "$APP/Contents/Info.plist" 2>/dev/null | tr -d '\"\\' | tr '\n' ' ')"
if [ -z "$APP_NAME" ]; then
  APP_NAME="$(basename "$APP" .app)"
fi
VERSION="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$APP/Contents/Info.plist" 2>/dev/null | tr -cd '0-9A-Za-z._+-')"
[ -n "$VERSION" ] || VERSION="unknown"
APPQ="$(printf '%s' "$APP" | sed 's/"/\\"/g')"

# PIDs of processes launched from this app bundle (GUI / core / helper)
app_pids() {
  ps -axo pid=,args= 2>/dev/null | awk -v pfx="$APP/Contents/MacOS/" 'index($0, pfx) > 0 && $0 !~ /awk -v pfx/' | awk '{print $1}'
}

is_running() {
  [ -n "$(app_pids)" ]
}

json_result() {
  # $1=code $2=msg $3=op $4=running(true|false)
  out "{\"code\":$1,\"msg\":\"$2\",\"result\":{\"installed\":true,\"running\":$4,\"op\":\"$3\",\"path\":\"$APPQ\",\"version\":\"$VERSION\"}}"
}

if [ "$OP" = "status" ]; then
  if is_running; then R=true; else R=false; fi
  json_result 0 ok status "$R"
fi

if [ "$OP" = "on" ]; then
  if is_running; then json_result 0 ok on true; fi
  /usr/bin/open "$APP" >/dev/null 2>&1 || {
    json_result 1 'open_failed' on false
  }
  i=0
  while [ "$i" -lt 20 ]; do
    sleep 0.2
    if is_running; then json_result 0 ok on true; fi
    i=$((i + 1))
  done
  json_result 1 'start_failed' on false
fi

# op = off
if ! is_running; then json_result 0 ok off false; fi
/usr/bin/osascript -e "tell application \"$APP_NAME\" to quit" >/dev/null 2>&1 || true
i=0
while [ "$i" -lt 8 ]; do
  sleep 0.2
  if ! is_running; then json_result 0 ok off false; fi
  i=$((i + 1))
done
pids="$(app_pids)"
if [ -n "$pids" ]; then
  kill $pids 2>/dev/null || true
  sleep 0.4
fi
if is_running; then
  pids="$(app_pids)"
  if [ -n "$pids" ]; then kill -9 $pids 2>/dev/null || true; fi
  sleep 0.3
fi
if is_running; then
  json_result 1 'stop_failed' off true
fi
json_result 0 ok off false
