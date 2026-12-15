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
