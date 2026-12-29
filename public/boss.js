// 在看板上闲逛的仓库老板。像素图和台词在 boss.json，和 Windows 版共用；行为和 windows/src/boss.rs 一致。
// 他只在每格右下角的空白处停留，有空闲的 Dock 时只在那里说话，尽量不挡状态和柜号。
(function () {
  "use strict";
  var el = Dock.el;
  var VERSION = "1.2.0"; // 和 package.json 一致
  var WIDTH = 16, HEIGHT = 22, HEAD = 11; // 像素图的格数
  var FRAME_MS = 170;
  var SPEED = 9; // 每秒走多少 u，u 约等于屏幕高度的 1%
  var HOLD_MS = 600; // 触摸屏长按打开菜单

  var grid = document.getElementById("grid");
  var layer = null, unit, pet, canvas, bubble, menu = null;
  var art = null, state = null;
  var mode = "off"; // idle 站着，walk 走路，drag 被拖着，peek 躲在边上偷看
  var side = "";
  var at = 0; // 站在第几格
  var left = false;
  var talking = false;
  var beat = 0;
  var drawn = "";
  var place = { x: 0, y: 0 };
  var u = 10, size = 4;
  var next = null, hush = null;

  function random(list) { return list[Math.floor(Math.random() * list.length)]; }
  function between(a, b) { return a + Math.random() * (b - a); }
  function later(ms, action) { clearTimeout(next); next = setTimeout(action, ms); }

  // ---- 画面 ----

  function measure() {
    var ratio = window.devicePixelRatio || 1;
    u = unit.getBoundingClientRect().width / 10;
    size = Math.max(1, Math.round(u * 0.4 * ratio)) / ratio;
    drawn = "";
  }

  function pose() {
    var blink = beat % 23 === 0;
    var head = talking && beat % 2 ? "talk" : blink ? "blink" : "normal";
    if (mode === "peek") return [talking || blink ? head : beat % 40 < 20 ? "look" : "normal"];
    if (mode === "drag") return [beat % 2 ? "talk" : "normal", "held", "dangle"];
    if (mode === "walk") return [head, "normal", ["step1", "stand", "step2", "stand"][beat % 4]];
    return [head, "crossed", "stand"];
  }

  function draw() {
    var frame = pose();
    var key = frame.join() + side + left + (mode === "drag" && beat % 2);
    if (key === drawn) return;
    drawn = key;
    var rows = art.head[frame[0]];
    if (frame[1]) rows = rows.concat(art.body[frame[1]], art.legs[frame[2]]);
    var tall = rows.length;
    var lying = side === "left" || side === "right";
    var ratio = window.devicePixelRatio || 1;
    var dot = Math.round(size * ratio);
    canvas.width = (lying ? tall : WIDTH) * dot;
    canvas.height = (lying ? WIDTH : tall) * dot;
    canvas.style.width = canvas.width / ratio + "px";
    canvas.style.height = canvas.height / ratio + "px";
    var pen = canvas.getContext("2d");
    rows.forEach(function (row, y) {
      for (var x = 0; x < WIDTH; x += 1) {
        var color = art.colors[row.charAt(x)];
        if (!color) continue;
        var across = left ? WIDTH - 1 - x : x;
        // 偷看时头顶朝向屏幕里面
        var px = side === "left" ? tall - 1 - y : side === "right" ? y : across;
        var py = lying ? across : side === "top" ? tall - 1 - y : y;
        pen.fillStyle = color;
        pen.fillRect(px * dot, py * dot, dot, dot);
      }
    });
  }

  function move(x, y, ms) {
    place = { x: x, y: y };
    pet.style.transition = ms ? "transform " + ms + "ms linear" : "none";
    pet.style.transform = "translate(" + x + "px," + y + "px)";
  }

  /** 走到一半时的实际位置 */
  function here() {
    var a = pet.getBoundingClientRect(), b = layer.getBoundingClientRect();
    return { x: a.left - b.left, y: a.top - b.top };
  }

  // ---- 说话 ----

  function quiet() {
    clearTimeout(hush);
    talking = false;
    bubble.hidden = true;
  }

  function say(line, ms) {
    bubble.textContent = "";
    bubble.appendChild(el("div", "", line[0]));
    var en = el("div", "en", line[1]);
    en.lang = "en";
    bubble.appendChild(en);
    bubble.hidden = false;
    talking = true;
    var w = bubble.offsetWidth, h = bubble.offsetHeight;
    var pw = canvas.offsetWidth, ph = canvas.offsetHeight, gap = 0.4 * u;
    var x = place.x + pw - w, y = place.y - h - gap;
    if (side === "left") { x = place.x + pw + gap; y = place.y + (ph - h) / 2; }
    if (side === "right") { x = place.x - w - gap; y = place.y + (ph - h) / 2; }
    if (side === "top" || y < 0) y = place.y + ph + gap;
    x = Math.max(gap, Math.min(x, layer.clientWidth - w - gap));
    y = Math.max(gap, Math.min(y, layer.clientHeight - h - gap));
    bubble.style.transform = "translate(" + Math.round(x) + "px," + Math.round(y) + "px)";
    clearTimeout(hush);
    hush = setTimeout(quiet, ms || 5000);
  }

  /** 大多是随口唠叨，有时点名催没动的柜子 */
  function mutter() {
    var red = [], late = [];
    if (!document.body.classList.contains("stale")) {
      state.docks.forEach(function (dock) {
        if (dock.status !== "red" || dock.id < art.ownDocks[0] || dock.id > art.ownDocks[1]) return;
        var elapsed = Date.now() + state.offset - dock.since;
        (elapsed >= state.overdueHours * 3600000 ? late : red).push(dock.id);
      });
    }
    var kind = Math.random();
    var docks = kind < 0.25 ? late : kind < 0.5 ? red : [];
    if (!docks.length) return random(art.lines.work);
    var id = random(docks);
    return random(docks === late ? art.lines.late : art.lines.red).map(function (text) {
      return text.replace("{n}", id);
    });
  }

  // ---- 闲逛 ----

  function free(index) { return state.docks[index].status === "green"; }
  /** 有空闲的格子时，只在空闲的格子里说话 */
  function mayTalk() {
    return free(at) || !state.docks.some(function (dock) { return dock.status === "green"; });
  }

  function spots() {
    var base = layer.getBoundingClientRect();
    return Array.prototype.map.call(grid.children, function (node) {
      var box = node.getBoundingClientRect();
      return {
        x: box.right - base.left - u - WIDTH * size,
        y: box.bottom - base.top - 0.5 * u - HEIGHT * size
      };
    });
  }

  function rest() {
    mode = "idle";
    var chatty = mayTalk() && Math.random() < 0.7;
    if (chatty) setTimeout(function () { if (mode === "idle" && !menu && mayTalk()) say(mutter()); }, 1200);
    later(chatty ? between(8000, 15000) : between(2500, 5000), wander);
  }

  function walk(path) {
    if (!path.length) { rest(); return; }
    mode = "walk";
    var from = here(), to = path[0];
    var distance = Math.sqrt(Math.pow(to.x - from.x, 2) + Math.pow(to.y - from.y, 2));
    var ms = distance / (SPEED * u) * 1000;
    if (Math.abs(to.x - from.x) > 1) left = to.x < from.x;
    move(to.x, to.y, ms);
    later(ms, function () { walk(path.slice(1)); });
  }

  function wander() {
    quiet();
    var all = spots();
    var from = all[at];
    var near = [];
    all.forEach(function (spot, index) {
      if (index === at) return;
      // 不走太远，更爱去空闲的格子
      if (Math.abs(spot.x - from.x) + Math.abs(spot.y - from.y) > 110 * u) return;
      for (var i = free(index) ? 4 : 1; i > 0; i -= 1) near.push(index);
    });
    if (!near.length) { rest(); return; }
    at = random(near);
    var to = all[at];
    // 只横着走或竖着走，竖着走时贴着格子右侧
    walk(Math.random() < 0.5 ? [{ x: to.x, y: from.y }, to] : [{ x: from.x, y: to.y }, to]);
  }

  function goBack() {
    var from = here();
    var best = Infinity;
    var all = spots();
    all.forEach(function (spot, index) {
      var distance = Math.abs(spot.x - from.x) + Math.abs(spot.y - from.y);
      if (distance < best) { best = distance; at = index; }
    });
    walk([all[at]]);
  }

  // ---- 躲在边上偷看 ----

  function hide(where) {
    mode = "peek";
    side = where;
    draw();
    var w = layer.clientWidth - canvas.offsetWidth, h = layer.clientHeight - canvas.offsetHeight;
    var deep = HEAD * size;
    var x = Math.max(0, Math.min(place.x, w)), y = Math.max(0, Math.min(place.y, h));
    if (side === "left") x = 0;
    if (side === "right") x = w;
    if (side === "top") y = 0;
    if (side === "bottom") y = h;
    var out = { left: [-deep, 0], right: [deep, 0], top: [0, -deep], bottom: [0, deep] }[side];
    // 先缩到外面，再慢慢探头
    function peek() {
      move(x + out[0], y + out[1], 0);
      later(700, function () {
        move(x, y, 900);
        later(1200, function () {
          if (Math.random() < 0.6) say(random(art.lines.peek), 3500);
          later(between(25000, 50000), duck);
        });
      });
    }
    function duck() {
      quiet();
      move(x + out[0], y + out[1], 300);
      later(400, peek);
    }
    peek();
  }

  function edge(x, y) {
    var near = 0.4 * u;
    var gaps = [
      ["left", x],
      ["right", layer.clientWidth - x - WIDTH * size],
      ["top", y],
      ["bottom", layer.clientHeight - y - HEIGHT * size]
    ].sort(function (a, b) { return a[1] - b[1]; });
    return gaps[0][1] <= near ? gaps[0][0] : "";
  }

  // ---- 鼠标和触摸 ----

  function press(event) {
    var touch = event.touches && event.touches[0];
    if (!touch && event.button !== 0) return;
    if (event.touches && event.touches.length > 1) return;
    event.preventDefault();
    closeMenu();
    var start = touch || event;
    var moved = false;
    var hold = touch && setTimeout(function () { stop(); openMenu(start.clientX, start.clientY); }, HOLD_MS);

    function drag(e) {
      var now = e.touches ? e.touches[0] : e;
      if (!moved) {
        if (Math.abs(now.clientX - start.clientX) + Math.abs(now.clientY - start.clientY) < 6) return;
        moved = true;
        clearTimeout(hold);
        clearTimeout(next);
        quiet();
        mode = "drag";
        side = "";
        pet.classList.add("is-held");
        draw();
      }
      if (e.cancelable) e.preventDefault();
      var base = layer.getBoundingClientRect();
      // 拎着头发
      move(now.clientX - base.left - 7 * size, now.clientY - base.top - 3 * size, 0);
    }
    function stop() {
      clearTimeout(hold);
      document.removeEventListener("mousemove", drag);
      document.removeEventListener("mouseup", drop);
      document.removeEventListener("touchmove", drag);
      document.removeEventListener("touchend", drop);
      document.removeEventListener("touchcancel", drop);
      window.removeEventListener("blur", drop);
      pet.classList.remove("is-held");
    }
    function drop() {
      stop();
      if (!moved) {
        if (mode === "peek") say(random(art.lines.peek), 3500);
        else if (mode === "idle") say(mutter());
        return;
      }
      var where = edge(place.x, place.y);
      if (where) { hide(where); return; }
      mode = "idle";
      say(random(art.lines.held), 2000);
      later(2000, function () { quiet(); goBack(); });
    }
    document.addEventListener("mousemove", drag);
    document.addEventListener("mouseup", drop);
    document.addEventListener("touchmove", drag, { passive: false });
    document.addEventListener("touchend", drop);
    document.addEventListener("touchcancel", drop);
    window.addEventListener("blur", drop);
  }

  // ---- 右键菜单 ----

  function closeMenu() {
    if (!menu) return;
    layer.removeChild(menu);
    menu = null;
  }

  /** 把菜单放在鼠标旁边，不超出屏幕 */
  function showMenu(node, x, y) {
    closeMenu();
    menu = node;
    layer.appendChild(menu);
    var base = layer.getBoundingClientRect();
    x = Math.min(x - base.left, layer.clientWidth - menu.offsetWidth - 4);
    y = Math.min(y - base.top, layer.clientHeight - menu.offsetHeight - 4);
    menu.style.transform = "translate(" + Math.max(0, Math.round(x)) + "px," + Math.max(0, Math.round(y)) + "px)";
  }

  function about(x, y) {
    var node = el("div", "boss-menu boss-about");
    [["Dock 实时看板", "Live Dock Status"], ["版本", "Version", VERSION], ["作者", "Author", art.author]].forEach(function (row) {
      var line = Dock.both(el("div"), row[0], row[1]);
      if (row[2]) line.appendChild(el("b", "en", row[2]));
      node.appendChild(line);
    });
    showMenu(node, x, y);
  }

  function openMenu(x, y) {
    var node = el("div", "boss-menu");
    function item(tag, zh, en, action) {
      var entry = Dock.both(el(tag), zh, en);
      entry.addEventListener("click", function () { closeMenu(); if (action) action(); });
      node.appendChild(entry);
      return entry;
    }
    // 安卓版只有一个看板画面，打开操作页后回不来
    if (!/; wv\)/.test(navigator.userAgent)) {
      var link = item("a", "打开操作页", "Open update page");
      link.href = "/update";
      link.target = "_blank";
      link.rel = "noopener";
    }
    if (document.fullscreenEnabled) {
      if (document.fullscreenElement) item("button", "退出全屏", "Exit full screen", function () { document.exitFullscreen(); });
      else item("button", "全屏显示", "Full screen", function () { document.documentElement.requestFullscreen(); });
    }
    item("button", "隐藏仓库老板，刷新后回来", "Hide the boss until refresh", leave);
    item("button", "关于", "About", function () { about(x, y); });
    showMenu(node, x, y);
  }

  function leave() {
    clearTimeout(next);
    quiet();
    mode = "gone";
    layer.hidden = true;
  }

  // ---- 开始 ----

  function appear() {
    layer = el("div", "boss-layer");
    unit = el("i", "boss-unit");
    pet = el("div", "boss");
    canvas = el("canvas");
    bubble = el("div", "boss-says");
    bubble.hidden = true;
    pet.appendChild(canvas);
    [unit, pet, bubble].forEach(function (node) { layer.appendChild(node); });
    document.body.appendChild(layer);
    measure();

    pet.addEventListener("mousedown", press);
    pet.addEventListener("touchstart", press, { passive: false });
    pet.addEventListener("contextmenu", function (event) {
      event.preventDefault();
      if (mode !== "drag") openMenu(event.clientX, event.clientY);
    });
    function outside(event) { if (menu && !menu.contains(event.target)) closeMenu(); }
    document.addEventListener("mousedown", outside);
    document.addEventListener("touchstart", outside);
    document.addEventListener("keydown", function (event) { if (event.key === "Escape") closeMenu(); });
    window.addEventListener("resize", settle);
    setInterval(function () { if (mode !== "gone") { beat += 1; draw(); } }, FRAME_MS);
    settle();
  }

  /** 直接站到一个格子里：刚出现，或者窗口大小变了 */
  function settle() {
    if (mode === "gone" || mode === "drag") return;
    quiet();
    closeMenu();
    measure();
    if (mode === "peek") { hide(side); return; }
    if (mode === "off") {
      var greens = state.docks.map(function (dock, index) { return index; }).filter(free);
      at = greens.length ? random(greens) : 0;
    }
    var spot = spots()[at];
    move(spot.x, spot.y, 0);
    rest();
    draw();
  }

  window.Boss = {
    update: function (value) {
      state = value;
      if (!art || !state.docks.length) return;
      if (!layer) appear();
      else if (mode === "idle" && !bubble.hidden && !mayTalk()) quiet();
    }
  };

  // 读不到就没有老板，看板照常
  var request = new XMLHttpRequest();
  request.open("GET", "/boss.json");
  request.onload = function () {
    if (request.status !== 200) return;
    art = JSON.parse(request.responseText);
    if (state) window.Boss.update(state);
  };
  request.send();
})();
