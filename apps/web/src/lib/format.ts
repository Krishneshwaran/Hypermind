import type { ItemType } from '@/api/types'

export const TYPE_LABEL: Record<ItemType, string> = {
  article: 'Article',
  docs: 'Docs',
  page: 'Page',
  reel: 'Reel',
  video: 'Video',
  social_post: 'Post',
  skill: 'Skill',
  ui_reference: 'UI reference',
  repo: 'Repo',
  document: 'Document',
  audio: 'Audio',
  note: 'Note',
  snippet: 'Snippet',
  unknown: 'Link',
}

export function timeAgo(iso: string): string {
  const s = Math.max(0, (Date.now() - new Date(iso).getTime()) / 1000)
  if (s < 60) return 'just now'
  if (s < 3600) return `${Math.floor(s / 60)} min ago`
  if (s < 86400) return `${Math.floor(s / 3600)} h ago`
  return new Date(iso).toLocaleDateString()
}

/** Milliseconds as m:ss (or h:mm:ss), for transcript and frame timestamps. */
export function clock(ms: number): string {
  const s = Math.floor(ms / 1000)
  const h = Math.floor(s / 3600)
  const mm = Math.floor((s % 3600) / 60)
  const ss = String(s % 60).padStart(2, '0')
  return h ? `${h}:${String(mm).padStart(2, '0')}:${ss}` : `${mm}:${ss}`
}

const PRECISION_OPTS: Record<string, Intl.DateTimeFormatOptions> = {
  minute: { dateStyle: 'medium', timeStyle: 'short' },
  hour: { dateStyle: 'medium', timeStyle: 'short' },
  day: { dateStyle: 'medium' },
  month: { month: 'long', year: 'numeric' },
  year: { year: 'numeric' },
}

/** "13 Feb 2023, 10:00" / "Feb 2023" / "about 2023", depending on how exactly the time is known. */
export function formatOccurred(iso: string, precision: string, tz?: string): string {
  const opts = PRECISION_OPTS[precision]
  if (!opts) return `about ${new Date(iso).toLocaleDateString(undefined, { dateStyle: 'medium', timeZone: tz })}`
  return new Date(iso).toLocaleString(undefined, { ...opts, timeZone: tz })
}

/** Seconds from a moment as words: "2 h 18 min before", "3 days after", "at that time". */
export function offsetLabel(seconds: number): string {
  const a = Math.abs(seconds)
  if (a < 60) return 'at that time'
  const dir = seconds < 0 ? 'before' : 'after'
  const units: [number, string][] = [[365 * 86400, 'year'], [30 * 86400, 'month'], [86400, 'day']]
  for (const [size, name] of units) {
    if (a >= size) { const n = Math.round(a / size); return `${n} ${name}${n === 1 ? '' : 's'} ${dir}` }
  }
  const h = Math.floor(a / 3600)
  const m = Math.round((a % 3600) / 60)
  return `${h ? `${h} h ` : ''}${m ? `${m} min ` : ''}${dir}`.trim()
}
