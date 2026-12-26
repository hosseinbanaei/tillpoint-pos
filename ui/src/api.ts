import { signal } from "@preact/signals";

export class ApiError extends Error {
  constructor(public code: string, message: string) {
    super(message);
  }
}

const TOKEN_KEY = "tillpoint.token";
export const token = signal<string | null>(sessionStorage.getItem(TOKEN_KEY));

export function setToken(t: string | null) {
  token.value = t;
  if (t) sessionStorage.setItem(TOKEN_KEY, t);
  else sessionStorage.removeItem(TOKEN_KEY);
}

const inTauri = "__TAURI_INTERNALS__" in window;

/** Browser demo build: the core runs as WebAssembly in this page instead of behind a server. */
export const browserDemo = import.meta.env.MODE === "demo";
let wasm: Promise<typeof import("tillpoint-wasm")> | undefined;

async function transport(cmd: string, args: unknown): Promise<any> {
  const body = { cmd, token: token.value, args };
  if (inTauri) {
    const { invoke } = await import("@tauri-apps/api/core");
    try {
      return { ok: await invoke("rpc", body) };
    } catch (e: any) {
      return { error: typeof e === "string" ? JSON.parse(e) : e };
    }
  }
  if (browserDemo) {
    wasm ??= import("tillpoint-wasm").then(async (m) => (await m.default(), m));
    return JSON.parse((await wasm).rpc(JSON.stringify(body)));
  }
  const res = await fetch("/rpc", { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) });
  if (!res.ok) throw new ApiError("network", `Server returned ${res.status}`);
  return res.json();
}

export async function call<T = any>(cmd: string, args: unknown = {}): Promise<T> {
  let reply;
  try {
    reply = await transport(cmd, args);
  } catch (e: any) {
    throw e instanceof ApiError ? e : new ApiError("network", "Cannot reach the Tillpoint service");
  }
  if (reply.error) {
    if (reply.error.code === "unauthenticated" && cmd !== "auth.login") setToken(null);
    throw new ApiError(reply.error.code, reply.error.message);
  }
  return reply.ok as T;
}
