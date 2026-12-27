import { clearCookie, createToken, hasSession, passwordMatches, sessionCookie } from "./auth";
import { DockBoard, type DockInput } from "./board";

export { DockBoard };

export interface Env {
  ASSETS: Fetcher;
  DOCK_BOARD: DurableObjectNamespace<DockBoard>;
  VERSION: WorkerVersionMetadata;
  /** 可选，在 Cloudflare 后台设置，不设就是 24 小时 */
  OVERDUE_HOURS?: string;
  /** 操作页共用密码，在 Cloudflare 后台以 Secret 形式设置 */
  ADMIN_PASSWORD?: string;
}

const MAX_BODY = 4096;
const LOCAL_HOSTS = new Set(["localhost", "127.0.0.1"]);

function json(data: unknown, status = 200, headers: Record<string, string> = {}): Response {
  return Response.json(data, { status, headers: { "Cache-Control": "no-store", ...headers } });
}

const fail = (status: number, error: string) => json({ error }, status);

async function readJson(request: Request): Promise<Record<string, unknown> | null> {
  const text = await request.text();
  if (text.length > MAX_BODY) return null;
  try {
    const value = JSON.parse(text);
    return value && typeof value === "object" && !Array.isArray(value) ? value : null;
  } catch {
    return null;
  }
}

export default {
  async fetch(request, env): Promise<Response> {
    const url = new URL(request.url);
    const path = url.pathname;

    // 手机里直接输入域名时，常常是用 http 打开的。http 下浏览器不会保存 Secure Cookie，密码也不加密
    if (url.protocol === "http:" && !LOCAL_HOSTS.has(url.hostname)) {
      url.protocol = "https:";
      return Response.redirect(url.toString(), 308);
    }
    if (!path.startsWith("/api/")) return env.ASSETS.fetch(request);

    // 所有请求都进同一个对象，这样多人同时更新也只有一份数据
    const board = env.DOCK_BOARD.get(env.DOCK_BOARD.idFromName("main"));

    // ---- 看板：公开只读 ----
    if (path === "/api/ws") {
      if (request.headers.get("Upgrade")?.toLowerCase() !== "websocket") {
        return fail(426, "需要 WebSocket 连接 WebSocket required");
      }
      return board.fetch(request);
    }
    if (path === "/api/state" && request.method === "GET") {
      return json(await board.getState());
    }

    // ---- 以下全部用于操作页 ----
    if (request.method !== "GET") {
      const origin = request.headers.get("Origin");
      if (origin && origin !== url.origin) return fail(403, "请求来源不正确 Invalid request origin");
    }
    if (!env.ADMIN_PASSWORD) {
      return fail(503, "还没有设置操作密码，请在 Cloudflare 后台添加 ADMIN_PASSWORD. Password not set up yet");
    }

    if (path === "/api/login" && request.method === "POST") {
      const body = await readJson(request);
      const password = typeof body?.password === "string" ? body.password : "";
      const ip = request.headers.get("CF-Connecting-IP") ?? "unknown";
      if (!(await board.allowLogin(ip))) return fail(429, "输错次数太多，请 10 分钟后再试 Too many attempts, try again in 10 minutes");
      if (!(await passwordMatches(password, env.ADMIN_PASSWORD))) return fail(401, "密码不对 Wrong password");
      await board.clearLoginFailures(ip);
      const token = await createToken(env.ADMIN_PASSWORD);
      return json({ ok: true, token }, 200, { "Set-Cookie": sessionCookie(token) });
    }
    if (path === "/api/logout" && request.method === "POST") {
      return json({ ok: true }, 200, { "Set-Cookie": clearCookie() });
    }

    if (!(await hasSession(request, env.ADMIN_PASSWORD))) return fail(401, "请先输入密码 Please sign in");

    if (path === "/api/session" && request.method === "GET") return json({ ok: true });
    if (path === "/api/history" && request.method === "GET") {
      return json({ history: await board.getHistory() });
    }

    const match = path.match(/^\/api\/docks\/(\d{1,3})(\/undo)?$/);
    if (match && request.method === "POST") {
      const body = await readJson(request);
      if (!body) return fail(400, "提交的内容格式不对 Invalid request");
      const dock = Number(match[1]);
      const result = match[2]
        ? await board.undo(dock, body.version)
        : await board.updateDock(dock, body as unknown as DockInput);
      return result.ok ? json(result) : fail(result.status, result.error);
    }
    return fail(404, "没有这个接口 Not found");
  },
} satisfies ExportedHandler<Env>;
