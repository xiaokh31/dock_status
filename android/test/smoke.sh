#!/usr/bin/env bash
# 在已经启动的模拟器里安装并运行看板，检查正常显示、断网提示和恢复。
# 用法：smoke.sh 安装包 截图目录 ok|old
#   ok   应该正常显示看板
#   old  系统浏览器组件太旧，应该提示更新
set -Eeuo pipefail
apk=$1 out=$2 expect=$3
app=cc.bestarcca.dock
mkdir -p "$out"

# 结果写成 GitHub 的标注，不用打开日志也能看到
note() { echo "::notice title=smoke::$1"; }
broken() {
  echo "::error title=smoke::第 $1 行失败：$2"
  adb exec-out screencap -p > "$out/failed.png" || true
}
trap 'adb logcat -d > "$out/logcat.txt" || true' EXIT
trap 'broken "$LINENO" "$BASH_COMMAND"' ERR

wait_log() { # 要等的文字 秒数
  for _ in $(seq "$2"); do
    if app_log | grep -q "$1"; then note "看到 $1"; return; fi
    sleep 1
  done
  broken "${BASH_LINENO[0]}" "没有等到 $1"
  exit 1
}
shot() { adb exec-out screencap -p > "$out/$1.png"; }
# 只看从这一刻起的日志。旧系统清空日志经常失败，所以不清空，改成记下时间
since='01-01 00:00:00.000'
new_log() { sleep 1; since=$(adb shell "date '+%m-%d %H:%M:%S.000'" | tr -d '\r'); }
app_log() { adb logcat -d -T "$since" -s BestarDock:V; }
start() { new_log; adb shell am start -W -n "$app/.MainActivity"; }
# 只切断看板应用自己的网络。电视的模拟器没有 root，用 Android 14 起自带的命令
network() { # off 切断，on 恢复
  if [ "$root" = yes ]; then
    local action=-I
    [ "$1" = on ] && action=-D
    adb shell iptables "$action" OUTPUT -m owner --uid-owner "$uid" -j REJECT
    adb shell ip6tables "$action" OUTPUT -m owner --uid-owner "$uid" -j REJECT
  else
    local allowed=false
    [ "$1" = on ] && allowed=true
    adb shell cmd connectivity set-chain3-enabled true
    adb shell cmd connectivity set-package-networking-enabled "$allowed" "$app"
  fi
}

# 切换到 root 时连接会断一下，刚开机时还可能失败，多试几次
root=no
for _ in $(seq 10); do
  if adb root 2>&1 | grep 'production builds'; then break; fi
  adb wait-for-device
  if [ "$(adb shell id -u | tr -d '\r')" = 0 ]; then root=yes; break; fi
  sleep 3
done
note "root：$root"
adb install -r "$apk"
uid=$(adb shell dumpsys package "$app" | grep -oE '(userId|appId)=[0-9]+' | head -1 | cut -d= -f2)
note "$(adb shell dumpsys webviewupdate | tr -d '\r' | grep -i 'current webview' || true)"
adb shell settings put secure immersive_mode_confirmations confirmed

start
if [ "$expect" = old ]; then
  wait_log 'webview too old' 90
  sleep 3; shot old
  exit
fi
wait_log ready 90
sleep 8; shot board
adb shell dumpsys meminfo "$app" > "$out/meminfo.txt"
note "$(grep -m1 TOTAL "$out/meminfo.txt")"

# 遥控器按键不应该影响画面
adb shell input keyevent DPAD_DOWN DPAD_RIGHT DPAD_CENTER
sleep 1; shot after-keys

# 屏幕常亮：把休眠时间调到 10 秒，看板开着时不能休眠。回到桌面应该会休眠，用来证明这个检查有效
awake() { adb shell dumpsys power > "$out/power.txt"; grep -q 'mWakefulness=Awake' "$out/power.txt"; }
adb shell settings put global stay_on_while_plugged_in 0
adb shell settings put system screen_off_timeout 10000
sleep 30
awake
note "看板开着时屏幕保持常亮"
adb shell input keyevent HOME
sleep 30
if awake; then note "对照无效：桌面上也没有休眠"; else note "对照有效：桌面上会休眠"; fi
adb shell settings put system screen_off_timeout 1800000
adb shell input keyevent WAKEUP
adb shell wm dismiss-keyguard || true

# 断网时启动，恢复后自己打开
adb shell am force-stop "$app"
network off
start
wait_log failed 60
sleep 1; shot offline
network on
wait_log ready 120
sleep 5; shot recovered

# 网页进程被系统关掉后自己恢复（需要 Android 8 以上）
adb shell ps -A > "$out/ps.txt"
pid=$(tr -d '\r' < "$out/ps.txt" | awk '/sandboxed_process/ {print $2}' | tail -1)
if [ "$root" = yes ] && [ -n "$pid" ]; then
  new_log
  adb shell kill -9 "$pid"
  wait_log 'renderer gone' 20
  wait_log ready 60
  sleep 3; shot after-crash
else
  note "没有测试网页进程恢复"
fi

# 整个看板进程被关掉（应用商店更新 WebView 或 Play 服务时会这样），应该自己重新打开
new_log
pid=$(adb shell pidof "$app:web" | tr -d '\r')
if [ "$root" = yes ]; then adb shell kill -9 "$pid"; else adb shell am crash "$pid"; fi
wait_log ready 60
sleep 5; shot after-kill

# 按返回键就真的退出，不再自己打开
new_log
adb shell input keyevent BACK
sleep 10
if app_log | grep -q 'open board'; then
  broken "$LINENO" "按返回键后又打开了"
  exit 1
fi
note "按返回键能退出"
