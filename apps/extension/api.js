// Shared API client for the HyperMind extension (docs/17 section 3.1).
// Settings live in chrome.storage.local: { apiBase, token, teamId }. The token is a session token
// (hs_...) from signing in to the web app; it never leaves this browser except to apiBase.

export async function getConfig() {
  const c = await chrome.storage.local.get(['apiBase', 'token', 'teamId', 'teamName'])
  return { apiBase: (c.apiBase || 'http://127.0.0.1:8080').replace(/\/+$/, ''), token: c.token || '', teamId: c.teamId || '', teamName: c.teamName || '' }
}

export async function api(path, init = {}) {
  const cfg = await getConfig()
  if (!cfg.token) throw new Error('Open the extension options and sign in first.')
  const headers = new Headers(init.headers || {})
  headers.set('Authorization', `Bearer ${cfg.token}`)
  if (init.team !== false && cfg.teamId) headers.set('X-Team-Id', cfg.teamId)
  if (init.body && typeof init.body === 'string') headers.set('Content-Type', 'application/json')
  const res = await fetch(cfg.apiBase + path, { ...init, headers })
  if (!res.ok) {
    let msg = `Request failed (${res.status})`
    try {
      const b = await res.json()
      if (b?.error?.code === 'duplicate') return { duplicate: true, id: b.error.details?.existing_item_id }
      if (b?.error?.message) msg = b.error.message
    } catch { /* not JSON */ }
    throw new Error(res.status === 401 ? 'Your session expired. Sign in again in the options.' : msg)
  }
  return res.status === 204 ? null : res.json()
}

/** Saves a link or a text, with optional note and tags. */
export async function save({ url, text, note, tags }) {
  const body = url ? { url, note: note || undefined, tags: tags || [] } : { text, note: note || undefined, tags: tags || [] }
  // The moment of seeing it (docs/18 section 4): the click, in the person's own time zone.
  const timed = { ...body, occurred_at: new Date().toISOString(), time_zone: Intl.DateTimeFormat().resolvedOptions().timeZone }
  let r
  try {
    r = await api('/v1/items', { method: 'POST', body: JSON.stringify(timed) })
  } catch (e) {
    // An API that has not applied migration 0009 refuses the time fields: save without them.
    if (!/migration/i.test(String(e.message))) throw e
    r = await api('/v1/items', { method: 'POST', body: JSON.stringify(body) })
  }
  return r?.duplicate ? { status: 'duplicate', id: r.id } : { status: 'saved', id: r.item.id }
}

/** Downloads an image from the page and uploads it as a file item. */
export async function saveImage(src, note) {
  const res = await fetch(src)
  if (!res.ok) throw new Error('Could not read the image')
  const blob = await res.blob()
  const type = (blob.type || 'image/png').split(';')[0]
  const name = (new URL(src).pathname.split('/').pop() || 'image').slice(-60) || 'image'
  const t = await api('/v1/uploads', { method: 'POST', body: JSON.stringify({ filename: name, content_type: type, size_bytes: blob.size }) })
  await api(`/v1/uploads/${t.upload_id}/content`, { method: 'PUT', body: blob, headers: { 'Content-Type': type } })
  await api(`/v1/uploads/${t.upload_id}/complete`, { method: 'POST' })
  const r = await api('/v1/items', { method: 'POST', body: JSON.stringify({ upload_id: t.upload_id, note: note || undefined, tags: [] }) })
  return { status: 'saved', id: r.item.id }
}

export function isSavable(url) {
  return /^https?:\/\//.test(url || '')
}
