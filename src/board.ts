import { DurableObject } from "cloudflare:workers";
import type { Env } from "./index";

const FIRST_DOCK = 23;
const LAST_DOCK = 34;
const HOUR = 60 * 60 * 1000;
const HISTORY_MS = 7 * 24 * HOUR;
const MAX_BACKDATE_MS = 60 * 24 * HOUR;
const LOGIN_WINDOW_MS = 10 * 60 * 1000;
const LOGIN_MAX_FAILURES = 10;

const STATUSES = ["red", "yellow", "green"] as const;
export type Status = (typeof STATUSES)[number];

export interface DockInput {
  status: Status;
  /** 黄灯时必填：具体状态，例如拆柜中、空柜 */
  activity?: string;
  container?: string;
  /** 当前状态的开始时间（毫秒）。不传就用现在，或保持原来的时间 */
  since?: number;
  /** 打开编辑框时看到的版本号，用来发现别人刚改过 */
  version: number;
}

type Snapshot = {
  status: Status;
  activity: string;
  container: string;
  since: number;
};

export type Dock = Snapshot & { id: number; version: number };

type Row = Dock & { undo: string | null };

export type HistoryEntry = Snapshot & { id: number; dock: number; ended: number };

type Result = { ok: true; dock: Dock } | { ok: false; status: number; error: string };

const reject = (status: number, error: string): Result => ({ ok: false, status, error });

export class DockBoard extends DurableObject<Env> {
  private sql: SqlStorage;

  constructor(ctx: DurableObjectState, env: Env) {
    super(ctx, env);
    this.sql = ctx.storage.sql;
    // 心跳由平台直接应答，不会唤醒对象，也就不消耗免费额度里的运行时长
    ctx.setWebSocketAutoResponse(new WebSocketRequestResponsePair("ping", "pong"));

    ctx.blockConcurrencyWhile(async () => {
      this.sql.exec(`
        CREATE TABLE IF NOT EXISTS docks (
          id INTEGER PRIMARY KEY,
          status TEXT NOT NULL,
          activity TEXT NOT NULL,
          container TEXT NOT NULL,
          since INTEGER NOT NULL,
          version INTEGER NOT NULL,
          undo TEXT
        );
        CREATE TABLE IF NOT EXISTS history (
          id INTEGER PRIMARY KEY AUTOINCREMENT,
          dock INTEGER NOT NULL,
          status TEXT NOT NULL,
          activity TEXT NOT NULL,
          container TEXT NOT NULL,
          since INTEGER NOT NULL,
          ended INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS history_ended ON history (ended);
        CREATE TABLE IF NOT EXISTS login_attempts (
          ip TEXT PRIMARY KEY,
          count INTEGER NOT NULL,
          reset INTEGER NOT NULL
        );
      `);
      const { n } = this.sql.exec<{ n: number }>("SELECT COUNT(*) AS n FROM docks").one();
      if (n === 0) {
        const now = Date.now();
        for (let id = FIRST_DOCK; id <= LAST_DOCK; id++) {
          this.sql.exec("INSERT INTO docks VALUES (?, 'green', '', '', ?, 1, NULL)", id, now);
        }
      }
      if ((await ctx.storage.getAlarm()) === null) await ctx.storage.setAlarm(Date.now() + 24 * HOUR);
    });
  }

  // ---- 读取 ----

  getState() {
    return {
      docks: this.sql
        .exec<Dock>("SELECT id, status, activity, container, since, version FROM docks ORDER BY id")
        .toArray(),
      now: Date.now(),
      overdueHours: Number(this.env.OVERDUE_HOURS) || 24,
      build: this.env.VERSION?.id ?? "",
    };
  }

  getHistory(): HistoryEntry[] {
    return this.sql
      .exec<HistoryEntry>(
        `SELECT id, dock, status, activity, container, since, ended FROM history
         WHERE ended >= ? ORDER BY ended DESC, id DESC`,
        Date.now() - HISTORY_MS,
      )
      .toArray();
  }

  // ---- 更新 ----

  updateDock(id: number, input: DockInput): Result {
    const row = this.row(id);
    if (!row) return reject(404, "没有这个 Dock. Dock not found");
    if (!STATUSES.includes(input.status)) return reject(400, "请选择状态 Please choose a status");
    if (input.version !== row.version) return reject(409, `${id} 号刚被别人更新过，请看一下最新状态再改 Dock ${id} was just updated by someone else, please check it first`);

    const now = Date.now();
    const activity = input.status === "yellow" ? cleanLabel(input.activity) : "";
    if (input.status === "yellow" && !activity) return reject(400, "请选择具体状态 Please choose a detail");
    const container = input.status === "green" ? "" : clean(input.container, 20).toUpperCase();

    // 补填或改正柜号不算换状态，计时继续；状态或作业内容变了才重新计时
    const changed = input.status !== row.status || activity !== row.activity;

    let since = changed ? now : row.since;
    if (input.since !== undefined) {
      const value = Number(input.since);
      if (!Number.isFinite(value) || value > now + 60_000 || value < now - MAX_BACKDATE_MS) {
        return reject(400, "开始时间不对，不能晚于现在，也不能早于 60 天前 Start time must be within the last 60 days");
      }
      since = Math.min(Math.round(value), now);
      if (changed && row.status !== "green" && since < row.since) {
        return reject(400, "开始时间不能早于上一个状态的开始时间 Start time is before the previous status began");
      }
    }
    if (!changed && container === row.container && since === row.since) {
      return { ok: true, dock: toDock(row) };
    }

    // 新状态的开始时间，就是上一个状态的结束时间
    let historyId: number | null = null;
    if (changed && row.status !== "green") {
      historyId = this.sql
        .exec<{ id: number }>(
          `INSERT INTO history (dock, status, activity, container, since, ended)
           VALUES (?, ?, ?, ?, ?, ?) RETURNING id`,
          id, row.status, row.activity, row.container, row.since, since,
        )
        .one().id;
    }
    const undo = JSON.stringify({ ...toSnapshot(row), historyId });
    this.sql.exec(
      `UPDATE docks SET status = ?, activity = ?, container = ?, since = ?, version = version + 1, undo = ?
       WHERE id = ?`,
      input.status, activity, container, since, undo, id,
    );
    this.purge();
    this.broadcast();
    return { ok: true, dock: toDock(this.row(id)!) };
  }

  /** 撤销这个 Dock 的最近一次修改，计时和历史记录也一起还原 */
  undo(id: number, version: unknown): Result {
    const row = this.row(id);
    if (!row) return reject(404, "没有这个 Dock. Dock not found");
    if (version !== row.version || !row.undo) return reject(409, `${id} 号已经有新的更新，不能撤销 Dock ${id} has changed since, cannot undo`);

    const previous = JSON.parse(row.undo) as Snapshot & { historyId: number | null };
    if (previous.historyId !== null) this.sql.exec("DELETE FROM history WHERE id = ?", previous.historyId);
    this.sql.exec(
      `UPDATE docks SET status = ?, activity = ?, container = ?, since = ?, version = version + 1, undo = NULL
       WHERE id = ?`,
      previous.status, previous.activity, previous.container, previous.since, id,
    );
    this.broadcast();
    return { ok: true, dock: toDock(this.row(id)!) };
  }

  // ---- 防止反复猜密码 ----

  /** 先记一次尝试再放行，并发请求也绕不过上限 */
  allowLogin(ip: string): boolean {
    const now = Date.now();
    this.sql.exec("DELETE FROM login_attempts WHERE reset <= ?", now);
    const { count } = this.sql
      .exec<{ count: number }>(
        `INSERT INTO login_attempts VALUES (?, 1, ?)
         ON CONFLICT (ip) DO UPDATE SET count = count + 1 RETURNING count`,
        ip, now + LOGIN_WINDOW_MS,
      )
      .one();
    return count <= LOGIN_MAX_FAILURES;
  }

  clearLoginFailures(ip: string): void {
    this.sql.exec("DELETE FROM login_attempts WHERE ip = ?", ip);
  }

  // ---- 实时推送 ----

  async fetch(): Promise<Response> {
    const { 0: client, 1: server } = new WebSocketPair();
    this.ctx.acceptWebSocket(server);
    server.send(JSON.stringify(this.getState()));
    return new Response(null, { status: 101, webSocket: client });
  }

  webSocketMessage(): void {
    // 看板只读，忽略客户端发来的任何内容
  }

  webSocketClose(ws: WebSocket): void {
    try {
      ws.close();
    } catch {
      // 已经关闭
    }
  }

  private broadcast(): void {
    const message = JSON.stringify(this.getState());
    for (const ws of this.ctx.getWebSockets()) {
      try {
        ws.send(message);
      } catch {
        // 这个屏幕已断开，它会自己重连
      }
    }
  }

  // ---- 清理 ----

  async alarm(): Promise<void> {
    this.purge();
    await this.ctx.storage.setAlarm(Date.now() + 24 * HOUR);
  }

  private purge(): void {
    this.sql.exec("DELETE FROM history WHERE ended < ?", Date.now() - HISTORY_MS);
  }

  private row(id: number): Row | undefined {
    return this.sql.exec<Row>("SELECT * FROM docks WHERE id = ?", id).toArray()[0];
  }
}

function clean(value: unknown, max: number): string {
  return typeof value === "string" ? value.replace(/\s+/g, " ").trim().slice(0, max) : "";
}

/** 看板上的位置有限：最多 6 个汉字或 12 个字母 */
function cleanLabel(value: unknown): string {
  let width = 0;
  let label = "";
  for (const char of clean(value, 12)) {
    width += char.charCodeAt(0) < 0x7f ? 1 : 2;
    if (width > 12) break;
    label += char;
  }
  return label.trim();
}

const toSnapshot = ({ status, activity, container, since }: Row): Snapshot => ({
  status, activity, container, since,
});

const toDock = (row: Row): Dock => ({ id: row.id, version: row.version, ...toSnapshot(row) });
