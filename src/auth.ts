// 没有账号系统：密码正确就发一个签名 Cookie。
// 签名密钥来自密码本身，所以改密码后，所有设备都要重新输入。
const COOKIE = "dock_session";
const MAX_AGE = 30 * 24 * 60 * 60;
const encoder = new TextEncoder();

async function hmac(secret: string, message: string): Promise<ArrayBuffer> {
  const key = await crypto.subtle.importKey(
    "raw",
    encoder.encode(secret),
    { name: "HMAC", hash: "SHA-256" },
    false,
    ["sign"],
  );
  return crypto.subtle.sign("HMAC", key, encoder.encode(message));
}

const toHex = (buffer: ArrayBuffer) =>
  [...new Uint8Array(buffer)].map((b) => b.toString(16).padStart(2, "0")).join("");

async function safeEqual(a: string, b: string): Promise<boolean> {
  // 先做哈希，长度就一定相同，比较时间也不会泄露内容
  const [x, y] = await Promise.all([hmac("compare", a), hmac("compare", b)]);
  return crypto.subtle.timingSafeEqual(x, y);
}

export const passwordMatches = safeEqual;

const sign = async (password: string, expires: string) =>
  toHex(await hmac(`dock-session:${password}`, expires));

export async function createSession(password: string): Promise<string> {
  const expires = String(Date.now() + MAX_AGE * 1000);
  const value = `${expires}.${await sign(password, expires)}`;
  return `${COOKIE}=${value}; Path=/; Max-Age=${MAX_AGE}; HttpOnly; Secure; SameSite=Strict`;
}

export const clearCookie = () =>
  `${COOKIE}=; Path=/; Max-Age=0; HttpOnly; Secure; SameSite=Strict`;

export async function hasSession(request: Request, password: string): Promise<boolean> {
  const cookies = request.headers.get("Cookie") ?? "";
  const match = cookies.match(/(?:^|;\s*)dock_session=(\d+)\.([0-9a-f]{64})(?:;|$)/);
  if (!match) return false;
  return Number(match[1]) > Date.now() && safeEqual(match[2], await sign(password, match[1]));
}
