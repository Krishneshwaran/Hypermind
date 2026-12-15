import type { ApiErrorBody } from './types'

const TOKEN_KEY = 'hypermind.token'
const TEAM_KEY = 'hypermind.team'

/**
 * Session storage (cleared when the tab closes). The token is the development token until
 * Neon Auth is implemented (docs/architecture/12-security.md section 1).
 */
export const session = {
  token: () => sessionStorage.getItem(TOKEN_KEY),
  setToken: (t: string) => sessionStorage.setItem(TOKEN_KEY, t),
  team: () => sessionStorage.getItem(TEAM_KEY),
  setTeam: (id: string) => sessionStorage.setItem(TEAM_KEY, id),
  clear: () => {
    sessionStorage.removeItem(TOKEN_KEY)
    sessionStorage.removeItem(TEAM_KEY)
  },
}

export class ApiError extends Error {
  status: number
  code: string
  details: Record<string, unknown>
  constructor(status: number, body: ApiErrorBody | null) {
    super(body?.error.message ?? `Request failed (${status})`)
    this.status = status
    this.code = body?.error.code ?? 'internal'
    this.details = body?.error.details ?? {}
  }
}

/** Calls the Rust API (proxied by Vite in development). Adds the bearer token and active team. */
export async function api<T>(path: string, init: RequestInit & { team?: boolean } = {}): Promise<T> {
  const headers = new Headers(init.headers)
  const token = session.token()
  if (token) headers.set('Authorization', `Bearer ${token}`)
  const team = session.team()
  if (init.team !== false && team) headers.set('X-Team-Id', team)
  if (init.body && !headers.has('Content-Type') && typeof init.body === 'string') headers.set('Content-Type', 'application/json')
  const res = await fetch(path, { ...init, headers })
  if (!res.ok) {
    const body = (await res.json().catch(() => null)) as ApiErrorBody | null
    throw new ApiError(res.status, body)
  }
  return res.status === 204 ? (undefined as T) : ((await res.json()) as T)
}

export function errorMessage(e: unknown, fallback = 'Something went wrong.'): string {
  if (e instanceof ApiError) {
    if (e.status === 401) return 'Your session is not valid. Sign in again.'
    if (e.code === 'needs_migration') return 'This feature needs the latest database update (migration 0008). Ask the team owner to apply it.'
    if (e.status === 403) return e.code === 'forbidden' && e.message !== 'not a member of this team' ? e.message : 'You are not a member of this team.'
    return e.message
  }
  return e instanceof Error ? e.message : fallback
}