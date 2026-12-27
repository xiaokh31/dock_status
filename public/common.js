// 看板和操作页共用。电视自带浏览器往往比较旧，所以这里不用太新的语法。
(function () {
  "use strict";

  var PING_MS = 25000;
  var SILENT_MS = 60000;

  function el(tag, className, text) {
    var node = document.createElement(tag);
    if (className) node.className = className;
    if (text !== undefined) node.textContent = text;
    return node;
  }

  function label(dock) {
    if (dock.status === "red") return "满柜未动";
    if (dock.status === "green") return "空闲";
    return dock.activity;
  }

  function duration(ms) {
    var minutes = Math.max(0, Math.floor(ms / 60000));
    if (minutes < 1) return "刚刚";
    if (minutes < 60) return minutes + "分钟";
    var hours = Math.floor(minutes / 60);
    if (hours < 24) return hours + "小时" + (minutes % 60 ? (minutes % 60) + "分" : "");
    if (hours >= 240) return Math.floor(hours / 24) + "天";
    return Math.floor(hours / 24) + "天" + (hours % 24 ? (hours % 24) + "小时" : "");
  }

  // 自己填的内容没有英文，返回空
  var ENGLISH = {
    "满柜未动": "Full, waiting",
    "空闲": "Available",
    "拆柜中": "Devanning",
    "出货中": "Shipping",
    "卸货中": "Unloading",
    "已装车": "Loaded",
    "空柜": "Empty container"
  };

  // 中文后面跟一段英文
  function both(node, chinese, english) {
    var latin = /^[\x20-\x7e]+$/.test(chinese);
    node.appendChild(el("span", latin ? "en" : "", chinese));
    if (english) {
      var en = el("span", "en", english);
      en.lang = "en";
      node.appendChild(en);
    }
    return node;
  }

  function stateClass(text) {
    return ENGLISH[text] || text.length <= 4 ? "state" : "state long";
  }

  function labelEn(dock) {
    return ENGLISH[label(dock)] || "";
  }

  function durationEn(ms) {
    var minutes = Math.max(0, Math.floor(ms / 60000));
    if (minutes < 1) return "Just now";
    if (minutes < 60) return minutes + "m";
    var hours = Math.floor(minutes / 60);
    if (hours < 24) return hours + "h" + (minutes % 60 ? " " + (minutes % 60) + "m" : "");
    if (hours >= 240) return Math.floor(hours / 24) + "d";
    return Math.floor(hours / 24) + "d" + (hours % 24 ? " " + (hours % 24) + "h" : "");
  }

  // 保持和服务器的实时连接，断开后自动重连
  function connect(onState, onStatus) {
    var socket = null;
    var lastHeard = 0;
    var retry = 0;
    var timer = null;
    var build = null;

    function open() {
      clearTimeout(timer);
      timer = null;
      var ws = new WebSocket((location.protocol === "https:" ? "wss://" : "ws://") + location.host + "/api/ws");
      socket = ws;
      lastHeard = Date.now();
      ws.onmessage = function (event) {
        if (socket !== ws) return;
        lastHeard = Date.now();
        if (event.data === "pong") return;
        retry = 0;
        var state = JSON.parse(event.data);
        // 部署了新版本后，电视上的页面自己刷新，不用去现场按
        if (build !== null && state.build !== build && document.body.hasAttribute("data-auto-reload")) {
          location.reload();
          return;
        }
        build = state.build;
        // 电视的时钟经常不准，计时以服务器时间为准
        state.offset = state.now - Date.now();
        onState(state);
        onStatus(true);
      };
      ws.onclose = function () {
        if (socket === ws) lost();
      };
    }

    function lost() {
      var old = socket;
      socket = null;
      if (old) try { old.close(); } catch (e) { /* 已经关闭 */ }
      onStatus(false);
      if (timer) return;
      retry += 1;
      timer = setTimeout(open, Math.min(30000, 1000 * Math.pow(2, retry - 1)) * (0.7 + Math.random() * 0.6));
    }

    function check() {
      if (!socket) return;
      if (Date.now() - lastHeard > SILENT_MS) lost();
      else if (socket.readyState === 1) socket.send("ping");
    }

    function wake() {
      if (document.visibilityState === "hidden") return;
      if (!socket) { retry = 0; open(); } else check();
    }

    setInterval(check, PING_MS);
    window.addEventListener("online", wake);
    window.addEventListener("offline", lost);
    document.addEventListener("visibilitychange", wake);
    open();
  }

  window.Dock = { el: el, both: both, stateClass: stateClass, label: label, labelEn: labelEn, duration: duration, durationEn: durationEn, connect: connect };
})();
