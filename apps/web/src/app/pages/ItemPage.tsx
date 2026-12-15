import { ArrowLeft, Check, ExternalLink, Eye, History, Loader2, Music, Pencil, Share2, Trash2, Users } from 'lucide-react'
import { Fragment, useEffect, useMemo, useRef, useState } from 'react'
import { Link, useNavigate, useParams } from 'react-router-dom'
import { errorMessage } from '@/api/client'
import { markOpened, useDeleteItem, useEdits, useItem, useShareItem, useSimilar, useUpdateItem } from '@/api/hooks'
import type { Chunk, ItemDetail, OccurredPrecision } from '@/api/types'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import { Input, Textarea } from '@/components/ui/input'
import { Skeleton } from '@/components/ui/skeleton'
import { TYPE_LABEL, clock, formatOccurred, timeAgo } from '@/lib/format'
import { cn } from '@/lib/utils'
import { ErrorNotice, StatusBadge, TypeIcon } from '../components/common'
import { ItemCard } from '../components/ItemCard'
import { useSession } from '../session'

const KIND_LABEL: Record<string, string> = {
  body: 'Text',
  doc_section: 'Section',
  metadata: 'Details',
  transcript: 'Transcript',
  caption: 'Caption',
  ocr: 'On-screen text',
  visual: 'What is shown',
  skill_section: 'Skill section',
  segment: 'Moment',
  summary: 'Summary',
}

const fmt = (n?: number) => (n == null ? null : n >= 1e6 ? `${(n / 1e6).toFixed(1)}M` : n >= 1e3 ? `${(n / 1e3).toFixed(1)}k` : String(n))

/** Item detail: player, timeline of moments, summary card, details, frames and passages. */
export function ItemPage() {
  const { id = '' } = useParams()
  const { team } = useSession()
  const q = useItem(team.id, id)
  const item = q.data
  const player = useRef<HTMLMediaElement | null>(null)
  const [embedSeek, setEmbedSeek] = useState<number | null>(null)

  useEffect(() => { if (id) void markOpened(id) }, [id])

  // Ask sources link here with #t=<seconds>.
  useEffect(() => {
    const t = Number(new URLSearchParams(location.hash.slice(1)).get('t'))
    if (t > 0 && item) seek(t * 1000)
  }, [item?.id]) // eslint-disable-line react-hooks/exhaustive-deps

  function seek(ms: number) {
    if (player.current) {
      player.current.currentTime = ms / 1000
      void player.current.play().catch(() => {})
      player.current.scrollIntoView({ behavior: 'smooth', block: 'nearest' })
    } else {
      setEmbedSeek(ms)
    }
  }

  return (
    <div className="mx-auto max-w-4xl space-y-5">
      <Link to="/" className="inline-flex items-center gap-1 text-sm text-muted-foreground no-underline hover:text-foreground">
        <ArrowLeft className="size-4" /> Library
      </Link>
      <ErrorNotice error={q.error} />
      {q.isPending ? (
        <Skeleton className="h-64 rounded-xl" />
      ) : (
        item && (
          <>
            <Header item={item} />
            <Media item={item} player={player} seekMs={embedSeek} />
            {item.card && <SummaryCardView item={item} />}
            <Details item={item} />
            <Timeline item={item} onSeek={seek} />
            {item.images.length > 0 && <Frames item={item} onSeek={seek} />}
            <Passages item={item} onSeek={seek} />
            <TextHistory item={item} />
            <Related itemId={item.id} ready={item.status === 'ready'} />
          </>
        )
      )}
    </div>
  )
}

const PRECISION_CHOICES: { value: OccurredPrecision; label: string }[] = [
  { value: 'minute', label: 'Exact time' }, { value: 'hour', label: 'About the hour' }, { value: 'day', label: 'That day' },
  { value: 'month', label: 'That month' }, { value: 'year', label: 'That year' },
]

/** "Seen: 13 Feb 2023, 10:00": when the person saw it, which may differ from when they saved it (docs/18 section 4). */
function SeenAt({ item, canChange }: { item: ItemDetail; canChange: boolean }) {
  const { team } = useSession()
  const update = useUpdateItem(team.id, item.id)
  const [edit, setEdit] = useState(false)
  const initial = new Date(item.occurred_at)
  const local = new Date(initial.getTime() - initial.getTimezoneOffset() * 60_000).toISOString().slice(0, 16)
  const [value, setValue] = useState(local)
  const [precision, setPrecision] = useState<OccurredPrecision>(item.occurred_precision === 'estimated' ? 'day' : item.occurred_precision)
  const estimated = item.occurred_precision === 'estimated'
  if (!edit)
    return (
      <p className="text-sm text-muted-foreground">
        Seen {estimated ? 'about ' : ''}<b className="font-medium text-foreground">{formatOccurred(item.occurred_at, item.occurred_precision)}</b>
        {estimated && ' (estimated)'}
        {canChange && <> · <button type="button" className="underline underline-offset-2" onClick={() => setEdit(true)}>Change</button></>}
      </p>
    )
  return (
    <form className="flex flex-wrap items-end gap-2 text-sm" onSubmit={e => {
      e.preventDefault()
      update.mutate({ occurred_at: new Date(value).toISOString(), occurred_precision: precision, time_zone: Intl.DateTimeFormat().resolvedOptions().timeZone }, { onSuccess: () => setEdit(false) })
    }}>
      <label className="space-y-1"><span className="block text-xs text-muted-foreground">When did you see this?</span>
        <input type="datetime-local" value={value} onChange={e => setValue(e.target.value)} required className="h-9 rounded-md border border-border bg-background px-3" />
      </label>
      <label className="space-y-1"><span className="block text-xs text-muted-foreground">How sure</span>
        <select value={precision} onChange={e => setPrecision(e.target.value as OccurredPrecision)} className="h-9 rounded-md border border-border bg-background px-2">
          {PRECISION_CHOICES.map(c => <option key={c.value} value={c.value}>{c.label}</option>)}
        </select>
      </label>
      <Button type="submit" size="sm" disabled={update.isPending}>Save</Button>
      <Button type="button" size="sm" variant="ghost" onClick={() => setEdit(false)}>Cancel</Button>
      <ErrorNotice error={update.error} />
    </form>
  )
}

function Header({ item }: { item: ItemDetail }) {
  const { team, me } = useSession()
  const navigate = useNavigate()
  const update = useUpdateItem(team.id, item.id)
  const del = useDeleteItem()
  const share = useShareItem(item.id)
  const [editTitle, setEditTitle] = useState(false)
  const [title, setTitle] = useState(item.title ?? '')
  const [shareTo, setShareTo] = useState('')
  const [shared, setShared] = useState<string | null>(null)
  const canChange = item.saved_by.user_id === me.user_id || team.role === 'owner'
  const others = me.teams.filter(t => t.id !== team.id)

  return (
    <Card>
      <CardContent className="space-y-3 pt-5">
        <div className="flex flex-wrap items-center gap-2 text-xs text-muted-foreground">
          <span className="grid size-7 place-items-center rounded-lg bg-muted text-nav-icon"><TypeIcon type={item.type} className="size-4" /></span>
          {TYPE_LABEL[item.type]}
          {item.source_domain && ` · ${item.source_domain}`}
          <StatusBadge status={item.status} extraction={item.extraction_status} />
          <span className="ml-auto flex items-center gap-1">
            {canChange && (
              <Button variant="ghost" size="sm" onClick={() => setEditTitle(v => !v)} aria-label="Edit title"><Pencil /></Button>
            )}
            {canChange && (
              <Button variant="ghost" size="sm" aria-label="Delete" disabled={del.isPending}
                onClick={() => {
                  if (window.confirm('Delete this item with its passages, frames and files? This cannot be undone.'))
                    del.mutate(item.id, { onSuccess: () => navigate('/') })
                }}>
                {del.isPending ? <Loader2 className="animate-spin" /> : <Trash2 />}
              </Button>
            )}
          </span>
        </div>
        {editTitle ? (
          <form className="flex gap-2" onSubmit={e => { e.preventDefault(); update.mutate({ title }, { onSuccess: () => setEditTitle(false) }) }}>
            <Input value={title} onChange={e => setTitle(e.target.value)} maxLength={300} autoFocus />
            <Button type="submit" disabled={!title.trim() || update.isPending}><Check /> Save</Button>
          </form>
        ) : (
          <h1 className="text-xl font-semibold">{item.title ?? item.url ?? 'Text note'}</h1>
        )}
        {item.url && (
          <a href={item.url} target="_blank" rel="noreferrer noopener" className="inline-flex max-w-full items-center gap-1 text-sm break-all text-muted-foreground underline">
            {item.url} <ExternalLink className="size-3.5 shrink-0" />
          </a>
        )}
        <p className="text-sm text-muted-foreground">
          Saved by {item.saved_by.display_name} · {timeAgo(item.created_at)}
          {item.author && ` · by ${item.author}`}
          {item.published_at && ` · posted ${new Date(item.published_at).toLocaleDateString()}`}
          {item.duration_ms != null && ` · ${clock(item.duration_ms)}`}
          {item.edited_at && ` · edited ${timeAgo(item.edited_at)}`}
        </p>
        <SeenAt item={item} canChange={canChange} />
        <NoteAndTags item={item} />
        {item.error && <p className="text-sm text-warning">{item.error}</p>}
        <ErrorNotice error={update.error ?? del.error ?? share.error} />
        {others.length > 0 && (
          <div className="flex flex-wrap items-center gap-2 border-t pt-3 text-xs">
            <Share2 className="size-3.5 text-muted-foreground" />
            <span className="text-muted-foreground">Copy to</span>
            <select value={shareTo} onChange={e => setShareTo(e.target.value)} className="h-8 rounded-lg border bg-card px-2">
              <option value="">a space…</option>
              {others.map(t => <option key={t.id} value={t.id}>{t.kind === 'personal' ? 'My mind (private)' : t.name}</option>)}
            </select>
            <Button size="sm" variant="outline" disabled={!shareTo || share.isPending}
              onClick={() => share.mutate(shareTo, { onSuccess: () => { setShared(others.find(t => t.id === shareTo)?.name ?? 'space'); setShareTo('') } })}>
              Copy
            </Button>
            {shared && <span className="text-success">Copied to {shared}</span>}
          </div>
        )}
      </CardContent>
    </Card>
  )
}

function NoteAndTags({ item }: { item: ItemDetail }) {
  const { team } = useSession()
  const update = useUpdateItem(team.id, item.id)
  const [editing, setEditing] = useState(false)
  const [note, setNote] = useState(item.note ?? '')
  const [tags, setTags] = useState(item.tags.join(', '))
  if (editing)
    return (
      <form className="space-y-2 rounded-lg bg-muted p-3" onSubmit={e => {
        e.preventDefault()
        update.mutate({ note: note.trim() || null, tags: [...new Set(tags.split(/[,\s]+/).map(t => t.replace(/^#/, '').trim()).filter(Boolean))] },
          { onSuccess: () => setEditing(false) })
      }}>
        <Textarea value={note} onChange={e => setNote(e.target.value)} rows={2} maxLength={2000} placeholder="Your note" />
        <Input value={tags} onChange={e => setTags(e.target.value)} placeholder="tags, comma separated" />
        <div className="flex justify-end gap-2">
          <Button type="button" variant="ghost" size="sm" onClick={() => setEditing(false)}>Cancel</Button>
          <Button type="submit" size="sm" disabled={update.isPending}>Save</Button>
        </div>
      </form>
    )
  return (
    <div className="space-y-2">
      {item.note && <p className="rounded-lg bg-muted p-3 text-sm">{item.note}</p>}
      <div className="flex flex-wrap items-center gap-1.5">
        {item.tags.map(t => <Link key={t} to={`/?tag=${encodeURIComponent(t)}`} className="rounded-full border px-2 py-0.5 text-xs no-underline">#{t}</Link>)}
        <button type="button" onClick={() => setEditing(true)} className="cursor-pointer text-xs text-muted-foreground underline">
          {item.note || item.tags.length ? 'Edit note and tags' : 'Add a note or tags'}
        </button>
      </div>
    </div>
  )
}

function Media({ item, player, seekMs }: { item: ItemDetail; player: React.MutableRefObject<HTMLMediaElement | null>; seekMs: number | null }) {
  const yt = item.url?.match(/(?:youtube\.com\/(?:watch\?v=|shorts\/)|youtu\.be\/)([\w-]{11})/)?.[1]
  if (item.original_url && item.original_type?.startsWith('audio/'))
    return <audio ref={el => { player.current = el }} controls preload="metadata" src={item.original_url} className="w-full" />
  if (item.original_url && item.original_type?.startsWith('video/'))
    return (
      <video ref={el => { player.current = el }} controls preload="metadata" src={item.original_url}
        className="max-h-[70vh] w-full rounded-xl border bg-black" />
    )
  if (yt)
    return (
      <div className="aspect-video overflow-hidden rounded-xl border bg-black">
        <iframe key={seekMs ?? 0} title="Video" className="size-full" allow="encrypted-media; picture-in-picture" allowFullScreen
          src={`https://www.youtube-nocookie.com/embed/${yt}?start=${Math.floor((seekMs ?? 0) / 1000)}${seekMs != null ? '&autoplay=1' : ''}`} />
      </div>
    )
  return null
}

function SummaryCardView({ item }: { item: ItemDetail }) {
  const c = item.card!
  const lists: [string, string[] | undefined][] = [
    ['Key points', c.key_points], ['Steps', c.steps], ['Tools and commands', c.tools], ['Decisions', c.decisions], ['Action items', c.action_items],
  ]
  return (
    <Card>
      <CardHeader><CardTitle>Summary</CardTitle>{c.topic && <Badge variant="outline">{c.topic}</Badge>}</CardHeader>
      <CardContent className="space-y-3">
        {c.summary && <p className="text-sm leading-relaxed">{c.summary}</p>}
        <div className="grid gap-4 sm:grid-cols-2">
          {lists.filter(([, v]) => v?.length).map(([label, v]) => (
            <div key={label}>
              <p className="mb-1 text-xs font-medium text-muted-foreground">{label}</p>
              <ul className={cn('space-y-1 pl-4 text-sm', label === 'Steps' ? 'list-decimal' : 'list-disc')}>
                {v!.map((x, i) => <li key={i}>{label === 'Tools and commands' ? <code className="text-[13px]">{x}</code> : x}</li>)}
              </ul>
            </div>
          ))}
        </div>
      </CardContent>
    </Card>
  )
}

function Details({ item }: { item: ItemDetail }) {
  const m = item.source_meta ?? {}
  const rows: [string, React.ReactNode][] = []
  if (m.creator || m.creator_handle)
    rows.push(['Creator', <Link key="c" to={`/people?creator=${encodeURIComponent(m.creator_handle ?? m.creator!)}`}>{m.creator}{m.creator_handle && ` @${m.creator_handle}`}</Link>])
  if (m.hashtags?.length)
    rows.push(['Hashtags', <span key="h" className="flex flex-wrap gap-1">{m.hashtags.map(h => <Link key={h} to={`/search?q=${encodeURIComponent('#' + h)}&hashtag=${encodeURIComponent(h)}`} className="rounded-full border px-2 text-xs no-underline">#{h}</Link>)}</span>])
  if (m.mentions?.length) rows.push(['Mentions', m.mentions.map(x => `@${x}`).join(' ')])
  if (m.music && (m.music.track || m.music.artist)) rows.push(['Music', <span key="m" className="inline-flex items-center gap-1"><Music className="size-3.5" />{[m.music.track, m.music.artist].filter(Boolean).join(' · ')}</span>])
  if (m.location) rows.push(['Location', m.location])
  if (m.language) rows.push(['Language', m.language])
  if (m.stats) rows.push(['Stats', <span key="s" className="inline-flex items-center gap-1"><Eye className="size-3.5" />{[fmt(m.stats.views) && `${fmt(m.stats.views)} views`, fmt(m.stats.likes) && `${fmt(m.stats.likes)} likes`, fmt(m.stats.comments) && `${fmt(m.stats.comments)} comments`].filter(Boolean).join(' · ')}{m.stats.read_at && <span className="text-muted-foreground"> (as of {new Date(m.stats.read_at).toLocaleDateString()})</span>}</span>])
  if (m.transcript_provider || m.video_provider) rows.push(['Processed with', [m.transcript_provider && `speech: ${m.transcript_provider}`, m.video_provider && `video: ${m.video_provider}`].filter(Boolean).join(' · ')])
  if (m.links?.length) rows.push(['Links in text', <span key="l" className="flex flex-col">{m.links.slice(0, 8).map(l => <a key={l} href={l} target="_blank" rel="noreferrer noopener" className="truncate text-xs">{l}</a>)}</span>])
  if (!rows.length) return null
  return (
    <Card>
      <CardHeader><CardTitle>Details</CardTitle></CardHeader>
      <CardContent>
        <dl className="grid grid-cols-[120px_1fr] gap-x-4 gap-y-2 text-sm">
          {rows.map(([k, v]) => (
            <Fragment key={k}><dt className="text-muted-foreground">{k}</dt><dd className="min-w-0">{v}</dd></Fragment>
          ))}
        </dl>
      </CardContent>
    </Card>
  )
}

/** Timeline of `segment` chunks: each line joins speech, on-screen text and what is shown. */
function Timeline({ item, onSeek }: { item: ItemDetail; onSeek: (ms: number) => void }) {
  const { team, me } = useSession()
  const update = useUpdateItem(team.id, item.id)
  const segs = item.chunks.filter(c => c.kind === 'segment')
  const names = item.source_meta?.speaker_names ?? {}
  const speakers = item.source_meta?.speakers ?? [...new Set(segs.map(s => s.speaker).filter(Boolean) as string[])]
  const [renaming, setRenaming] = useState(false)
  const [draft, setDraft] = useState<Record<string, string>>(names)
  const canChange = item.saved_by.user_id === me.user_id || team.role === 'owner'
  if (!segs.length) return null
  const label = (s?: string | null) => (s ? names[s] ?? s : null)
  return (
    <Card>
      <CardHeader>
        <CardTitle>Timeline</CardTitle>
        <span className="flex items-center gap-2 text-xs text-muted-foreground">
          {segs.length} moments
          {speakers.length > 0 && canChange && (
            <Button variant="ghost" size="sm" onClick={() => setRenaming(v => !v)}><Users /> Name speakers</Button>
          )}
        </span>
      </CardHeader>
      <CardContent className="space-y-3">
        {renaming && (
          <form className="flex flex-wrap items-end gap-2 rounded-lg bg-muted p-3" onSubmit={e => {
            e.preventDefault()
            const clean = Object.fromEntries(Object.entries(draft).filter(([, v]) => v.trim()).map(([k, v]) => [k, v.trim()]))
            update.mutate({ speaker_names: clean }, { onSuccess: () => setRenaming(false) })
          }}>
            {speakers.map(s => (
              <label key={s} className="space-y-1 text-xs">
                <span className="text-muted-foreground">{s}</span>
                <Input value={draft[s] ?? ''} onChange={e => setDraft(d => ({ ...d, [s]: e.target.value }))} placeholder="Name" className="h-8 w-36" maxLength={60} />
              </label>
            ))}
            <Button type="submit" size="sm" disabled={update.isPending}>Save names</Button>
            <ErrorNotice error={update.error} />
          </form>
        )}
        <ol className="space-y-2">
          {segs.map(s => <SegmentRow key={s.id} c={s} speaker={label(s.speaker)} onSeek={onSeek} />)}
        </ol>
      </CardContent>
    </Card>
  )
}

function SegmentRow({ c, speaker, onSeek }: { c: Chunk; speaker: string | null; onSeek: (ms: number) => void }) {
  const lines = c.content.split('\n').map(l => {
    const m = /^(Said(?: \([^)]*\))?|On screen|Shown|Sounds):\s*(.*)$/.exec(l)
    return m ? { k: m[1].startsWith('Said') ? 'Said' : m[1], v: m[2] } : { k: '', v: l }
  })
  return (
    <li className="grid grid-cols-[64px_1fr] gap-3 rounded-lg border p-3">
      <button type="button" onClick={() => onSeek(c.start_ms ?? 0)}
        className="h-fit cursor-pointer rounded-md bg-nav-active px-1.5 py-0.5 font-mono text-xs font-medium text-nav-icon-active hover:bg-nav-ink hover:text-white">
        {clock(c.start_ms ?? 0)}
      </button>
      <div className="min-w-0 space-y-1 text-sm">
        {lines.map((l, i) => (
          <p key={i} className={cn(l.k && l.k !== 'Said' && 'text-[13px] text-muted-foreground')}>
            {l.k === 'Said' && speaker && <span className="mr-1.5 rounded bg-muted px-1.5 py-0.5 text-xs font-medium">{speaker}</span>}
            {l.k && l.k !== 'Said' && <span className="mr-1 text-xs font-medium text-foreground/70">{l.k}:</span>}
            {l.k === 'On screen' ? <span className="font-mono text-[12.5px]">{l.v}</span> : l.v}
          </p>
        ))}
      </div>
    </li>
  )
}

function Frames({ item, onSeek }: { item: ItemDetail; onSeek: (ms: number) => void }) {
  return (
    <Card>
      <CardHeader><CardTitle>Frames</CardTitle><span className="text-xs text-muted-foreground">{item.images.length} scenes</span></CardHeader>
      <CardContent>
        <ul className="grid grid-cols-3 gap-3 sm:grid-cols-5">
          {item.images.map(img => (
            <li key={img.id} className="space-y-1">
              <button type="button" onClick={() => img.frame_ms != null && onSeek(img.frame_ms)} className="block w-full cursor-pointer">
                <img src={img.url} alt={img.description ?? img.ocr_text ?? 'Video frame'} loading="lazy" className="aspect-[9/16] w-full rounded-lg border bg-muted object-cover" />
              </button>
              <p className="truncate text-xs text-muted-foreground" title={img.ocr_text ?? undefined}>
                {img.frame_ms != null ? clock(img.frame_ms) : img.role}{img.ocr_text && ` · ${img.ocr_text}`}
              </p>
            </li>
          ))}
        </ul>
      </CardContent>
    </Card>
  )
}

function Passages({ item, onSeek }: { item: ItemDetail; onSeek: (ms: number) => void }) {
  const rest = useMemo(() => item.chunks.filter(c => c.kind !== 'segment' && c.kind !== 'summary' && c.kind !== 'metadata'), [item.chunks])
  const isText = item.type === 'note' || item.type === 'snippet' || (!item.url && !item.original_url)
  if (isText) return <TextBody item={item} />
  return (
    <Card>
      <CardHeader><CardTitle>Extracted content</CardTitle><span className="text-xs text-muted-foreground">{rest.length} passages</span></CardHeader>
      <CardContent>
        {rest.length === 0 ? (
          <p className="text-sm text-muted-foreground">
            {item.chunks.some(c => c.kind === 'segment') ? 'Everything is in the timeline above.' : item.status === 'ready' || item.status === 'failed' ? 'Nothing could be extracted.' : 'Processing; passages appear here when ready.'}
          </p>
        ) : (
          <ol className="space-y-3">
            {rest.map(c => (
              <li key={c.id} className="rounded-lg border p-3">
                <p className="mb-1 text-xs text-muted-foreground">
                  {KIND_LABEL[c.kind] ?? c.kind}
                  {c.heading && ` · ${c.heading}`}
                  {c.start_ms != null && <> · <button type="button" className="cursor-pointer underline" onClick={() => onSeek(c.start_ms!)}>{clock(c.start_ms)}</button></>}
                </p>
                <p className={cn('text-sm whitespace-pre-wrap', c.heading?.startsWith('code') && 'font-mono text-[13px]')}>{c.content}</p>
              </li>
            ))}
          </ol>
        )}
      </CardContent>
    </Card>
  )
}

/** Notes, snippets and pasted text: show the text and allow editing (history kept, D36). */
function TextBody({ item }: { item: ItemDetail }) {
  const { team, me } = useSession()
  const update = useUpdateItem(team.id, item.id)
  const [editing, setEditing] = useState(false)
  const [text, setText] = useState(item.shared_text ?? '')
  const canChange = item.saved_by.user_id === me.user_id || team.role === 'owner'
  const code = item.type === 'snippet'
  return (
    <Card>
      <CardHeader>
        <CardTitle>{code ? 'Code' : 'Text'}</CardTitle>
        {canChange && !editing && item.shared_text != null && (
          <Button variant="ghost" size="sm" onClick={() => { setText(item.shared_text ?? ''); setEditing(true) }}><Pencil /> Edit</Button>
        )}
      </CardHeader>
      <CardContent className="space-y-2">
        {editing ? (
          <form className="space-y-2" onSubmit={e => { e.preventDefault(); update.mutate({ text }, { onSuccess: () => setEditing(false) }) }}>
            <Textarea value={text} onChange={e => setText(e.target.value)} rows={12} maxLength={100_000} className={cn(code && 'font-mono text-[13px]')} />
            <ErrorNotice error={update.error} />
            <div className="flex justify-end gap-2">
              <Button type="button" variant="ghost" size="sm" onClick={() => setEditing(false)}>Cancel</Button>
              <Button type="submit" size="sm" disabled={!text.trim() || update.isPending}>{update.isPending && <Loader2 className="animate-spin" />} Save and re-index</Button>
            </div>
          </form>
        ) : (
          <pre className={cn('overflow-x-auto rounded-lg border bg-muted p-3 text-sm whitespace-pre-wrap', code ? 'font-mono text-[13px]' : 'font-sans')}>
            {item.shared_text ?? item.chunks.filter(c => c.kind !== 'metadata' && c.kind !== 'summary').map(c => c.content).join('\n\n')}
          </pre>
        )}
      </CardContent>
    </Card>
  )
}

function TextHistory({ item }: { item: ItemDetail }) {
  const { team } = useSession()
  const [open, setOpen] = useState(false)
  const edits = useEdits(team.id, item.id, open && !!item.edited_at)
  if (!item.edited_at) return null
  return (
    <Card>
      <CardHeader>
        <CardTitle>Earlier versions</CardTitle>
        <Button variant="ghost" size="sm" onClick={() => setOpen(v => !v)}><History /> {open ? 'Hide' : 'Show'}</Button>
      </CardHeader>
      {open && (
        <CardContent className="space-y-2">
          <ErrorNotice error={edits.error} />
          {edits.data?.map((e, i) => (
            <details key={i} className="rounded-lg border p-3 text-sm">
              <summary className="cursor-pointer text-xs text-muted-foreground">Replaced {timeAgo(e.edited_at)}</summary>
              <pre className="mt-2 whitespace-pre-wrap font-sans">{e.old_text}</pre>
            </details>
          ))}
        </CardContent>
      )}
    </Card>
  )
}

function Related({ itemId, ready }: { itemId: string; ready: boolean }) {
  const { team } = useSession()
  const q = useSimilar(team.id, itemId, ready)
  if (!q.data?.length) return null
  return (
    <section className="space-y-2">
      <h2 className="text-sm font-semibold">Related</h2>
      <div className="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
        {q.data.map(i => <ItemCard key={i.id} item={i} />)}
      </div>
      <ErrorNotice error={q.error ? new Error(errorMessage(q.error)) : null} />
    </section>
  )
}
