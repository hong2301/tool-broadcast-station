#!/bin/sh
# Device lock: calls the externally deployed macLock (hidutil UserKeyMapping, instant effect)
# op=status|list : read-only JSON status (direct; no TCC needed)
# op=on|off      : lock/unlock; macOS TCC requires Input Monitoring permission. The broadcast
#                  agent is a launchd background process (/bin/sh platform binary gets denied),
#                  so lock/unlock is executed via Terminal.app (which has the permission) in a
#                  fresh Terminal window, capturing macLock stdout/stderr/exit code.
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
    # 触控板（trackpad / 触控板 / 内置触控板 key 如 0x05ac:0x0281:13:12）：
    # macLock 内部通过 CGEventTap 拦截器工作，不依赖 hidutil 的 Input Monitoring TCC，
    # 优先由本机 agent 直接执行 macLock（不弹 Terminal 窗口）；若直接执行失败再回退 Terminal 方式。
    low_target=$(printf '%s' "$target" | tr '[:upper:]' '[:lower:]')
    is_touchpad=0
    case "$low_target" in
      trackpad|触控板|*:触控板) is_touchpad=1 ;;
      *:13:12) is_touchpad=1 ;;
    esac
    if [ "$is_touchpad" -eq 1 ]; then
      if [ -n "$target" ]; then
        out=$("$EXE" "-$op" "$target" 2>/dev/null)
        rc=$?
      else
        out=$("$EXE" "-$op" 2>/dev/null)
        rc=$?
      fi
      if [ "$rc" -eq 0 ] && [ -n "$out" ]; then
        printf '%s\n' "$out"
        exit 0
      fi
    fi
    # 键盘/其他设备（或触控板直接执行失败）：交给 Terminal.app 新开窗口执行（TCC 责任方=Terminal）
    base="/tmp/broadcast_lock_$$_$(date +%s)"
    scriptf="${base}.sh"
    outfile="${base}.out"
    errfile="${base}.err"
    rcfile="${base}.rc"
    rm -f "$scriptf" "$outfile" "$errfile" "$rcfile"

    shq() { printf "'%s'" "$(printf '%s' "$1" | sed "s/'/'\\\\''/g")"; }
    exeq=$(shq "$EXE")
    opq=$(shq "-$op")
    if [ -n "$target" ] && [ "$target" != "all" ]; then
      runcmd="$exeq $opq $(shq "$target")"
    else
      runcmd="$exeq $opq"
    fi
    cat > "$scriptf" <<EOF
#!/bin/sh
$runcmd > $(shq "$outfile") 2> $(shq "$errfile")
echo \$? > $(shq "$rcfile")
EOF
    chmod 700 "$scriptf" 2>/dev/null

    os_res=$(/usr/bin/osascript -e "tell application \"Terminal\" to do script \"/bin/sh $scriptf; exit\"" 2>&1)
    os_rc=$?
    if [ "$os_rc" -ne 0 ]; then
      msg=$(printf '%s' "$os_res" | tr '"\\' '  ' | tr '\n' ' ')
      printf '{"code":3,"msg":"Terminal 执行失败: %s","result":null}\n' "$msg"
      rm -f "$scriptf" "$outfile" "$errfile" "$rcfile"
      exit 0
    fi
    wid=$(printf '%s' "$os_res" | sed -n 's/.*window id \([0-9][0-9]*\).*/\1/p' | head -1)

    i=0
    while [ ! -f "$rcfile" ] && [ "$i" -lt 120 ]; do
      sleep 0.1
      i=$((i + 1))
    done
    if [ ! -f "$rcfile" ]; then
      echo '{"code":3,"msg":"等待 Terminal 执行 macLock 超时","result":null}'
      rm -f "$scriptf" "$outfile" "$errfile" "$rcfile"
      exit 0
    fi
    out=$(cat "$outfile" 2>/dev/null)
    rc=$(cat "$rcfile" 2>/dev/null)
    err=$(cat "$errfile" 2>/dev/null)
    rm -f "$scriptf" "$outfile" "$errfile" "$rcfile"
    if [ -z "$out" ]; then
      msg=$(printf '%s' "$err" | tr '"\\' '  ' | tr '\n' ' ')
      printf '{"code":3,"msg":"macLock 无输出(rc=%s): %s","result":null}\n' "$rc" "$msg"
    else
      printf '%s\n' "$out"
    fi
    # 尝试关闭本次新开的临时 Terminal 窗口（命令已 exit；关不掉也无所谓，用户接受新窗口）
    if [ -n "$wid" ]; then
      sleep 0.15
      /usr/bin/osascript -e "tell application \"Terminal\" to close window id $wid" >/dev/null 2>&1
    fi
    exit 0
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
