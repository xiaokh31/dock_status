(function () {
  "use strict";
  var el = Dock.el;
  var $ = function (id) { return document.getElementById(id); };
  // 按钮里有中英文两段文字，点到哪一段都算点按钮
  function picked(event, attribute) {
    var button = event.target.closest("[" + attribute + "]");
    return button && button.getAttribute(attribute);
  }

  var ACTIVITIES = ["拆柜中", "出货中", "卸货中", "已装车", "空柜", "其他"];

  // 30-34 租给了另一个仓库，历史要能分开看
  var DOCK_GROUPS = ["23-29", "30-34"];

  var state = null;
  var connected = false;
  var draft = null; // 正在编辑的内容
  var undoTarget = null;
  var toastTimer = null;
  var history = [];

  // ---- 请求 ----

  // 登录令牌除了 Cookie，也在本机存一份：有些应用的内置浏览器刷新后会丢掉 Cookie
  var TOKEN = "dock_token";
  var token = "";
  try { token = localStorage.getItem(TOKEN) || ""; } catch (e) { /* 浏览器不允许存储 */ }

  function setToken(value) {
    token = value;
    try {
      if (value) localStorage.setItem(TOKEN, value);
      else localStorage.removeItem(TOKEN);
    } catch (e) { /* 浏览器不允许存储，这次打开期间仍然有效 */ }
  }

  function api(path, body) {
    var options = { headers: {}, credentials: "same-origin" };
    if (token) options.headers.Authorization = "Bearer " + token;
    if (body !== undefined) {
      options.method = "POST";
      options.headers["Content-Type"] = "application/json";
      options.body = JSON.stringify(body);
    }
    return fetch(path, options).then(function (res) {
      return res.json().catch(function () { return {}; }).then(function (data) {
        if (res.ok) return data;
        if (res.status === 401 && path !== "/api/login") { setToken(""); showLogin(); }
        var error = new Error(data.error || "没有成功，请再试一次 Something went wrong, please try again");
        error.status = res.status;
        throw error;
      });
    }, function () {
      throw new Error("网络不通，没有成功，请再试一次 No connection, please try again");
    });
  }

  // ---- 登录 ----

  function showLogin(message) {
    closeSheet();
    $("app").hidden = true;
    $("toast").hidden = true;
    $("login").hidden = false;
    $("login-error").textContent = message || "";
    $("password").value = "";
    $("password").focus();
  }

  function showApp() {
    $("login").hidden = true;
    $("app").hidden = false;
    if (!connected) {
      connected = true;
      Dock.connect(
        function (next) { state = next; render(); },
        function (online) { $("offline").hidden = online; }
      );
      setInterval(render, 15000);
    }
  }

  $("login").addEventListener("submit", function (event) {
    event.preventDefault();
    var button = $("login").querySelector("button");
    button.disabled = true;
    api("/api/login", { password: $("password").value })
      .then(function (data) { setToken(data.token); showApp(); }, function (error) { $("login-error").textContent = error.message; })
      .then(function () { button.disabled = false; });
  });
  $("logout").addEventListener("click", function () {
    api("/api/logout", {}).then(function () { setToken(""); showLogin(); }, function (error) { toast(error.message); });
  });

  // ---- Dock 列表 ----

  function now() { return Date.now() + state.offset; }

  function render() {
    if (!state) return;
    var focused = document.activeElement && document.activeElement.getAttribute("data-dock");
    var list = $("docks");
    list.textContent = "";
    state.docks.forEach(function (dock) {
      var node = el("button", "dock is-" + dock.status);
      node.type = "button";
      node.setAttribute("data-dock", dock.id);
      var top = el("span", "top");
      top.appendChild(el("span", "no", String(dock.id)));
      top.appendChild(Dock.both(el("span", Dock.stateClass(Dock.label(dock))), Dock.label(dock), Dock.labelEn(dock)));
      node.appendChild(top);
      if (dock.status !== "green") {
        node.appendChild(dock.container
          ? el("span", "box", dock.container)
          : Dock.both(el("span", "box none"), "柜号未填", "No number"));
      }
      node.appendChild(el("span", "time en", Dock.duration(now() - dock.since)));
      list.appendChild(node);
      if (String(dock.id) === focused) node.focus();
    });
  }

  $("docks").addEventListener("click", function (event) {
    var node = event.target.closest("[data-dock]");
    if (node) openSheet(Number(node.getAttribute("data-dock")));
  });

  // ---- 编辑框 ----

  function find(id) {
    return state.docks.filter(function (dock) { return dock.id === id; })[0];
  }

  function localInput(ms) {
    var d = new Date(ms);
    return new Date(ms - d.getTimezoneOffset() * 60000).toISOString().slice(0, 16);
  }

  function openSheet(id) {
    var dock = find(id);
    var preset = ACTIVITIES.indexOf(dock.activity) >= 0;
    draft = {
      dock: dock,
      status: dock.status,
      activity: dock.status !== "yellow" ? "" : preset ? dock.activity : "其他",
      sinceEdited: false
    };
    $("sheet-title").textContent = "Dock " + id;
    $("container").value = dock.container;
    $("custom").value = dock.status === "yellow" && !preset ? dock.activity : "";
    $("since-field").open = false;
    $("sheet-error").textContent = "";
    $("save").disabled = false;
    drawSheet();
    $("toast").hidden = true; // 别挡住保存按钮
    $("scrim").hidden = false;
    $("cancel").focus();
  }

  function closeSheet() {
    if (!draft) return;
    var id = draft.dock.id;
    draft = null;
    $("scrim").hidden = true;
    var node = document.querySelector('[data-dock="' + id + '"]');
    if (node) node.focus();
  }

  function press(group, attribute, value) {
    [].forEach.call(group.children, function (button) {
      button.setAttribute("aria-pressed", String(button.getAttribute(attribute) === value));
    });
  }

  function drawSheet() {
    press($("statuses"), "data-status", draft.status);
    press($("activities"), "data-activity", draft.activity);
    $("activity-field").hidden = draft.status !== "yellow";
    $("custom").hidden = draft.activity !== "其他";
    $("container-field").hidden = draft.status === "green";
    if (!draft.sinceEdited) {
      // 状态没变时显示原来的开始时间，换了状态就留空，表示从现在开始
      $("since").value = draft.status === draft.dock.status ? localInput(draft.dock.since) : "";
    }
  }

  ACTIVITIES.forEach(function (name) {
    var button = Dock.both(el("button"), name, name === "其他" ? "Other" : Dock.labelEn({ status: "yellow", activity: name }));
    button.type = "button";
    button.setAttribute("data-activity", name);
    $("activities").appendChild(button);
  });

  $("statuses").addEventListener("click", function (event) {
    var status = picked(event, "data-status");
    if (!status) return;
    draft.status = status;
    $("sheet-error").textContent = "";
    drawSheet();
  });
  $("activities").addEventListener("click", function (event) {
    var activity = picked(event, "data-activity");
    if (!activity) return;
    draft.activity = activity;
    $("sheet-error").textContent = "";
    drawSheet();
    if (activity === "其他") $("custom").focus();
  });
  $("since").addEventListener("input", function () { draft.sinceEdited = true; });
  $("cancel").addEventListener("click", closeSheet);
  $("scrim").addEventListener("click", function (event) {
    if (event.target === $("scrim")) closeSheet();
  });
  document.addEventListener("keydown", function (event) {
    if (!draft) return;
    if (event.key === "Escape") closeSheet();
    if (event.key !== "Tab") return;
    // 键盘焦点留在编辑框里
    var items = [].filter.call($("sheet").querySelectorAll("button, input, summary"), function (node) {
      return node.offsetParent !== null && !node.disabled;
    });
    var edge = event.shiftKey ? items[0] : items[items.length - 1];
    if (document.activeElement === edge) {
      event.preventDefault();
      (event.shiftKey ? items[items.length - 1] : items[0]).focus();
    }
  });

  $("sheet").addEventListener("submit", function (event) {
    event.preventDefault();
    var id = draft.dock.id;
    var activity = draft.activity === "其他" ? $("custom").value.trim() : draft.activity;
    if (draft.status === "yellow" && !activity) {
      $("sheet-error").textContent = draft.activity ? "请写明具体状态 Please describe the status" : "请选择具体状态 Please choose a detail";
      return;
    }
    var body = {
      status: draft.status,
      activity: activity,
      container: $("container").value,
      version: draft.dock.version
    };
    if (draft.sinceEdited && $("since").value) body.since = new Date($("since").value).getTime();
    $("save").disabled = true;
    api("/api/docks/" + id, body).then(function (result) {
      closeSheet();
      if (result.dock.version === body.version) return; // 没有改动
      apply(result.dock);
      toast(id + " 号已更新 Dock " + id + " updated: " + name(result.dock), { id: id, version: result.dock.version });
    }, function (error) {
      if (!draft) return;
      $("save").disabled = false;
      $("sheet-error").textContent = error.message;
      if (error.status === 409) {
        // 换成最新内容，让操作的人看过再决定
        api("/api/state").then(function (next) {
          next.offset = next.now - Date.now();
          state = next;
          render();
          if (!draft || draft.dock.id !== id) return;
          openSheet(id);
          $("sheet-error").textContent = error.message;
        }, function () {});
      }
    });
  });

  function name(dock) {
    return Dock.label(dock) + " " + Dock.labelEn(dock);
  }

  function apply(dock) {
    state.docks = state.docks.map(function (item) {
      return item.id === dock.id && item.version < dock.version ? dock : item;
    });
    render();
  }

  // ---- 提示和撤销 ----

  function toast(text, undo) {
    undoTarget = undo || null;
    $("toast-text").textContent = text;
    $("undo").hidden = !undo;
    $("toast").hidden = false;
    clearTimeout(toastTimer);
    toastTimer = setTimeout(function () { $("toast").hidden = true; }, undo ? 10000 : 4000);
  }

  $("undo").addEventListener("click", function () {
    var target = undoTarget;
    if (!target) return;
    undoTarget = null;
    api("/api/docks/" + target.id + "/undo", { version: target.version }).then(function (result) {
      apply(result.dock);
      toast(target.id + " 号已恢复 Dock " + target.id + " restored: " + name(result.dock));
    }, function (error) { toast(error.message); });
  });

  // ---- 历史记录 ----

  function time(ms) {
    var d = new Date(ms);
    var two = function (n) { return ("0" + n).slice(-2); };
    return (d.getMonth() + 1) + "/" + d.getDate() + " " + two(d.getHours()) + ":" + two(d.getMinutes());
  }

  function renderHistory() {
    // 选项的值是 "30-34" 这样的范围，或单个 Dock 号；空值表示全部
    var range = $("filter").value.split("-").map(Number);
    var first = range[0];
    var last = range[range.length - 1];
    var rows = history.filter(function (row) { return !first || (row.dock >= first && row.dock <= last); });
    var list = $("history-list");
    list.textContent = "";
    rows.forEach(function (row) {
      var item = el("li");
      item.appendChild(el("div", "tag is-" + row.status, String(row.dock)));
      var what = Dock.both(el("div", "what"), Dock.label(row), Dock.labelEn(row));
      if (row.container) what.appendChild(el("div", "num", row.container));
      item.appendChild(what);
      item.appendChild(el("div", "long en", row.ended - row.since < 60000 ? "<1m" : Dock.duration(row.ended - row.since)));
      item.appendChild(el("div", "when", time(row.since) + " – " + time(row.ended)));
      list.appendChild(item);
    });
    $("history-empty").hidden = rows.length > 0;
    $("history-empty").textContent = "最近一周还没有记录。红灯或黄灯结束后会出现在这里。 No records in the last 7 days. Red and yellow statuses appear here once they end.";
  }

  $("filter").addEventListener("change", renderHistory);
  document.querySelector("nav").addEventListener("click", function (event) {
    var tab = picked(event, "data-tab");
    if (!tab) return;
    press(document.querySelector("nav"), "data-tab", tab);
    $("docks").hidden = tab !== "docks";
    $("history").hidden = tab !== "history";
    if (tab !== "history") return;
    if (state && $("filter").options.length === 1) {
      DOCK_GROUPS.forEach(function (group) { $("filter").add(new Option(group, group)); });
      state.docks.forEach(function (dock) { $("filter").add(new Option(dock.id, dock.id)); });
    }
    api("/api/history").then(function (data) {
      history = data.history;
      renderHistory();
    }, function (error) {
      $("history-empty").hidden = false;
      $("history-empty").textContent = error.message;
    });
  });

  api("/api/session").then(showApp, function (error) {
    showLogin(error.status === 401 ? "" : error.message);
  });
})();
