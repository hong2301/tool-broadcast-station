#!/bin/sh
# Device lock: calls the externally deployed macLock (hidutil UserKeyMapping, instant effect)
# op=status|list : read-only JSON status
# op=on|off      : lock/unlock; target=builtin or VID:PID / name substring
# Output: the tool's own unified JSON {code,msg,result}
op="${1:-status}"
target="${2:-builtin}"

EXE=""
for c in "${BROADCAST_DEVICELOCK_EXE:-}" /Applications/bin/macLock /Applications/macLock/bin/macLock; do
  if [ -n "$c" ] && [ -x "$c" ]; then EXE="$c"; break; fi
done
if [ -z "$EXE" ]; then
  cmd=$(command -v macLock 2>/dev/null)
  if [ -n "$cmd" ] && [ -x "$cmd" ]; then EXE="$cmd"; fi
fi
if [ -z "$EXE" ]; then
  echo '{"code":4,"msg":"macLock not installed","result":null}'
  exit 0
fi

case "$op" in
  status|list)
    out=$("$EXE" "-$op" 2>/dev/null)
    ;;
  on|off)
    if [ -n "$target" ] && [ "$target" != "all" ]; then
      out=$("$EXE" "-$op" "$target" 2>/dev/null)
    else
      out=$("$EXE" "-$op" 2>/dev/null)
    fi
    ;;
  *)
    echo '{"code":2,"msg":"bad op (status|list|on|off)","result":null}'
    exit 0
    ;;
esac

if [ -n "$out" ]; then
  printf '%s\n' "$out"
else
  echo '{"code":1,"msg":"macLock no output","result":null}'
fi
