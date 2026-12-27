(function () {
  "use strict";
  var el = Dock.el;
  var grid = document.getElementById("grid");
  var counts = document.getElementById("counts");
  var clock = document.getElementById("clock");
  var state = null;

  function now() {
    return Date.now() + (state ? state.offset : 0);
  }

  function tile(dock) {
    var node = el("section", "dock is-" + dock.status);
    var top = el("div", "top");
    top.appendChild(el("div", "no", String(dock.id)));
    top.appendChild(el("div", Dock.label(dock).length > 4 ? "state long" : "state", Dock.label(dock)));
    node.appendChild(top);

    if (dock.status !== "green") {
      node.appendChild(el("div", dock.container ? "box" : "box none", dock.container || "柜号未填"));
    }
    var elapsed = now() - dock.since;
    var time = el("div", "time", Dock.duration(elapsed));
    if (dock.status === "green") time.style.marginTop = "auto";
    if (dock.status === "red" && elapsed >= state.overdueHours * 3600000) {
      time.appendChild(el("span", "late", "超时"));
    }
    node.appendChild(time);
    return node;
  }

  function render() {
    if (!state) return;
    var total = { red: 0, yellow: 0, green: 0 };
    var tiles = document.createDocumentFragment();
    state.docks.forEach(function (dock) {
      total[dock.status] += 1;
      tiles.appendChild(tile(dock));
    });
    grid.textContent = "";
    grid.appendChild(tiles);

    counts.textContent = "";
    [["red", "未动"], ["yellow", "作业中"], ["green", "空闲"]].forEach(function (item) {
      var node = el("div", "count");
      node.appendChild(el("i", "is-" + item[0]));
      node.appendChild(document.createTextNode(item[1]));
      node.appendChild(el("b", "", String(total[item[0]])));
      counts.appendChild(node);
    });
  }

  function tick() {
    var d = new Date(now());
    clock.textContent = ("0" + d.getHours()).slice(-2) + ":" + ("0" + d.getMinutes()).slice(-2);
  }

  Dock.connect(
    function (next) { state = next; render(); tick(); },
    function (online) {
      document.getElementById("offline").hidden = online;
      document.body.classList.toggle("stale", !online);
    }
  );
  tick();
  setInterval(tick, 1000);
  setInterval(render, 15000);

  // 支持的浏览器上让屏幕保持常亮
  function keepAwake() {
    if (navigator.wakeLock && document.visibilityState === "visible") {
      navigator.wakeLock.request("screen").catch(function () {});
    }
  }
  document.addEventListener("visibilitychange", keepAwake);
  keepAwake();
})();
