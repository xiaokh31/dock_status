#!/usr/bin/env bash
# 在已经启动的模拟器里安装并运行看板，检查正常显示、断网提示和恢复。
# 用法：smoke.sh 安装包 截图目录 ok|old
#   ok   应该正常显示看板
#   old  系统浏览器组件太旧，应该提示更新
set -euo pipefail
apk=$1 out=$2 expect=$3
app=cc.bestarcca.dock
mkdir -p "$out"

wait_log() { # 要等的文字 秒数
  for _ in $(seq "$2"); do
    if adb logcat -d -s BestarDock:V | grep -q "$1"; then echo "看到：$1"; return; fi
    sleep 1
  done
  echo "没有等到：$1"
  adb exec-out screencap -p > "$out/failed.png"
  adb logcat -d > "$out/logcat.txt"
  exit 1
}
shot() { adb exec-out screencap -p > "$out/$1.png"; }
start() { adb logcat -c; adb shell am start -W -n "$app/.BoardActivity"; }
network() { adb shell svc wifi "$1"; adb shell svc data "$1"; }

adb install -r "$apk"
adb shell dumpsys webviewupdate | grep -i 'current webview' || true
adb shell settings put secure immersive_mode_confirmations confirmed

start
if [ "$expect" = old ]; then
  wait_log 'webview too old' 90
  sleep 3; shot old
  exit
fi
wait_log ready 90
sleep 8; shot board
adb shell dumpsys window | grep -q KEEP_SCREEN_ON
adb shell dumpsys meminfo "$app" | grep -E 'TOTAL' | head -1

# 遥控器按键不应该影响画面
adb shell input keyevent DPAD_DOWN DPAD_RIGHT DPAD_CENTER
sleep 1; shot after-keys

# 断网时启动，恢复后自己打开
adb shell am force-stop "$app"
network disable; sleep 5
start
wait_log failed 60
sleep 1; shot offline
network enable
wait_log ready 120
sleep 5; shot recovered

# 网页进程被系统关掉后自己恢复（需要 Android 8 以上）
pid=$(adb shell ps -A | tr -d '\r' | awk '/sandboxed_process|webview_zygote.*:/ {print $2}' | tail -1)
if [ -n "$pid" ] && adb root && adb wait-for-device && adb shell kill -9 "$pid"; then
  wait_log 'renderer gone' 20
  sleep 15; shot after-crash
  [ "$(adb logcat -d -s BestarDock:V | grep -c ready)" -ge 2 ]
fi
