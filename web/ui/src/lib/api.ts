import { createSignal } from "solid-js";
import type { ErrorResponse, Session } from "./live/protocol";

/** The path the server mounts the console under, always ending in "/". */
export function basePath(): string {
  const meta = document.querySelector<HTMLMetaElement>('meta[name="blackbird-base"]');
  return meta?.content || "/";
}

/** Builds an API URL below the base path, e.g. apiUrl("session"). */
export function apiUrl(path: string): string {
  return `${basePath()}api/v1/${path}`;
}

const [session, setSession] = createSignal<Session | null>(null);
export { session };

export function rememberSession(value: Session | null) {
  setSession(value);
}

export class ApiError extends Error {
  constructor(
    readonly status: number,
    message: string,
  ) {
    super(message);
  }
}

async function errorFrom(response: Response): Promise<ApiError> {
  let message = `${response.status} ${response.statusText}`;
  try {
    const body = (await response.json()) as ErrorResponse;
    if (body.error) message = body.error;
  } catch {
    // Not JSON; keep the status line.
  }
  return new ApiError(response.status, message);
}

/** Sends a JSON request. Mutations carry the session's CSRF token. */
export async function api<T>(path: string, init: { method?: string; body?: unknown; signal?: AbortSignal } = {}): Promise<T> {
  const method = init.method ?? "GET";
  const headers: Record<string, string> = {};
  if (init.body !== undefined) headers["Content-Type"] = "application/json";
  const token = session()?.csrfToken;
  if (method !== "GET" && token) headers["X-CSRF-Token"] = token;
  const response = await fetch(apiUrl(path), {
    method,
    headers,
    body: init.body === undefined ? undefined : JSON.stringify(init.body),
    credentials: "same-origin",
    cache: "no-store",
    signal: init.signal,
  });
  if (!response.ok) throw await errorFrom(response);
  if (response.status === 204) return undefined as T;
  return (await response.json()) as T;
}

/** Loads the current session; false when signed out. */
export async function loadSession(): Promise<boolean> {
  try {
    rememberSession(await api<Session>("session"));
    return true;
  } catch (error) {
    if (error instanceof ApiError && error.status === 401) {
      rememberSession(null);
      return false;
    }
    throw error;
  }
}

/** Sends a multipart form (file uploads) with the session's CSRF token. */
export async function upload<T>(path: string, form: FormData): Promise<T> {
  const headers: Record<string, string> = {};
  const token = session()?.csrfToken;
  if (token) headers["X-CSRF-Token"] = token;
  const response = await fetch(apiUrl(path), { method: "POST", headers, body: form, credentials: "same-origin", cache: "no-store" });
  if (!response.ok) throw await errorFrom(response);
  return (await response.json()) as T;
}
