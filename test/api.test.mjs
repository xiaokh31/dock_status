// 启动一个全新的本地服务，把接口从头到尾走一遍
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, before, test } from "node:test";

const PORT = 8799;
const BASE = `http://localhost:${PORT}`;
const HOUR = 3600_000;
const data = mkdtempSync(join(tmpdir(), "dock-test-"));
let server;
let cookie = "";

before(async () => {
  server = spawn(
    process.execPath,
    ["node_modules/wrangler/bin/wrangler.js", "dev", "--port", PORT, "--persist-to", data, "--var", "ADMIN_PASSWORD:test-pass"],
    { stdio: "ignore", env: { ...process.env, CI: "1", WRANGLER_SEND_METRICS: "false" } },
  );
  for (let i = 0; i < 120; i++) {
    try {
      if ((await fetch(`${BASE}/api/state`)).ok) return;
    } catch {}
    await new Promise((r) => setTimeout(r, 500));
  }
  throw new Error("本地服务没有启动");
});

after(async () => {
  const closed = new Promise((r) => server.once("exit", r));
  server.kill();
  await closed;
  rmSync(data, { recursive: true, force: true });
});

const post = (path, body, headers = {}) =>
  fetch(BASE + path, {
    method: "POST",
    headers: { "Content-Type": "application/json", Cookie: cookie, ...headers },
    body: JSON.stringify(body),
  });
const state = async () => (await fetch(`${BASE}/api/state`)).json();
const dock = async (id) => (await state()).docks.find((d) => d.id === id);
const history = async () =>
  (await (await fetch(`${BASE}/api/history`, { headers: { Cookie: cookie } })).json()).history;
const update = async (id, body) => post(`/api/docks/${id}`, { version: (await dock(id)).version, ...body });

test("初始是 23 到 34 号，全部空闲", async () => {
  const { docks } = await state();
  assert.deepEqual(docks.map((d) => d.id), Array.from({ length: 12 }, (_, i) => 23 + i));
  assert.ok(docks.every((d) => d.status === "green"));
});

test("没有密码不能更新，也看不到历史", async () => {
  assert.equal((await update(23, { status: "red" })).status, 401);
  assert.equal((await fetch(`${BASE}/api/history`)).status, 401);
  assert.equal((await post("/api/login", { password: "wrong" })).status, 401);
  const forged = `dock_session=${Date.now() + HOUR}.${"0".repeat(64)}`;
  assert.equal((await post("/api/docks/23", { status: "red", version: 1 }, { Cookie: forged })).status, 401);
  assert.equal((await dock(23)).status, "green");
});

test("密码正确后可以更新，别的网站不能冒用", async () => {
  const res = await post("/api/login", { password: "test-pass" });
  assert.equal(res.status, 200);
  const header = res.headers.get("set-cookie");
  assert.match(header, /HttpOnly; Secure; SameSite=Strict/);
  cookie = header.split(";")[0];
  const evil = await post("/api/docks/23", { status: "red", version: 1 }, { Origin: "https://evil.example" });
  assert.equal(evil.status, 403);
});

test("不保存 Cookie 的浏览器，可以用令牌保持登录", async () => {
  const { token } = await (await post("/api/login", { password: "test-pass" }, { Cookie: "" })).json();
  const session = (value) => fetch(`${BASE}/api/session`, { headers: { Authorization: `Bearer ${value}` } });
  assert.equal((await session(token)).status, 200);
  assert.equal((await session(token.slice(0, -1) + (token.endsWith("0") ? "1" : "0"))).status, 401);
});

test("页面由 Worker 返回，安全头仍然生效", async () => {
  const res = await fetch(`${BASE}/update`);
  assert.equal(res.status, 200);
  assert.match(res.headers.get("content-security-policy"), /default-src 'self'/);
});

test("更新后，看板马上收到推送", async () => {
  const ws = new WebSocket(`ws://localhost:${PORT}/api/ws`);
  const messages = [];
  let notify;
  ws.onmessage = (e) => { messages.push(e.data); notify?.(); };
  const next = async (n) => { while (messages.length < n) await new Promise((r) => (notify = r)); return messages[n - 1]; };
  await next(1);
  await update(24, { status: "red", container: " msku1234567 " });
  const pushed = JSON.parse(await next(2)).docks.find((d) => d.id === 24);
  assert.equal(pushed.status, "red");
  assert.equal(pushed.container, "MSKU1234567");
  ws.send("ping");
  assert.equal(await next(3), "pong");
  ws.close();
});

test("改柜号不重新计时，换状态才重新计时并记入历史", async () => {
  const start = Date.now() - 5 * HOUR;
  await update(25, { status: "red", container: "TEMU0000001", since: start });
  await update(25, { status: "red", container: "TEMU0000002" });
  assert.equal((await dock(25)).since, start);
  await update(25, { status: "yellow", activity: "拆柜中", container: "TEMU0000002" });
  const d = await dock(25);
  assert.ok(Date.now() - d.since < 10_000);
  const rows = (await history()).filter((r) => r.dock === 25);
  assert.equal(rows.length, 1);
  assert.equal(rows[0].container, "TEMU0000002");
  assert.equal(rows[0].since, start);
  assert.equal(rows[0].ended, d.since);
});

test("撤销会还原状态、计时和历史", async () => {
  const beforeUndo = await dock(25);
  await update(25, { status: "green" });
  assert.equal((await dock(25)).container, "");
  assert.equal((await history()).filter((r) => r.dock === 25).length, 2);
  const res = await post("/api/docks/25/undo", { version: (await dock(25)).version });
  assert.equal(res.status, 200);
  const { version: _a, ...now } = await dock(25);
  const { version: _b, ...was } = beforeUndo;
  assert.deepEqual(now, was);
  assert.equal((await history()).filter((r) => r.dock === 25).length, 1);
  assert.equal((await post("/api/docks/25/undo", { version: (await dock(25)).version })).status, 409);
});

test("两个人同时改同一个 Dock，后保存的人会收到提醒", async () => {
  const { version } = await dock(26);
  assert.equal((await post("/api/docks/26", { status: "red", version })).status, 200);
  assert.equal((await post("/api/docks/26", { status: "green", version })).status, 409);
  assert.equal((await dock(26)).status, "red");
});

test("不合理的内容会被拒绝", async () => {
  assert.equal((await update(27, { status: "blue" })).status, 400);
  assert.equal((await update(27, { status: "yellow", activity: " " })).status, 400);
  assert.equal((await update(27, { status: "red", since: Date.now() + HOUR })).status, 400);
  assert.equal((await update(26, { status: "yellow", activity: "卸货中", since: Date.now() - HOUR })).status, 400);
  assert.equal((await post("/api/docks/35", { status: "red", version: 1 })).status, 404);
});

test("自己填的内容最多 6 个汉字或 12 个字母", async () => {
  await update(28, { status: "yellow", activity: "一二三四五六七八" });
  assert.equal((await dock(28)).activity, "一二三四五六");
  await update(28, { status: "yellow", activity: "Inspecting now" });
  assert.equal((await dock(28)).activity, "Inspecting n");
});

test("反复输错密码会被暂时锁住", async () => {
  let last;
  for (let i = 0; i < 11; i++) last = await post("/api/login", { password: "guess" });
  assert.equal(last.status, 429);
});

test("“关于”里的版本号和 package.json 一致", () => {
  const { version } = JSON.parse(readFileSync("package.json", "utf8"));
  assert.ok(readFileSync("public/boss.js", "utf8").includes(`VERSION = "${version}"`));
});
