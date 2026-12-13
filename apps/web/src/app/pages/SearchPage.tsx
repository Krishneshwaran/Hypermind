import { TYPE_LABEL } from '@/lib/format'
import { useState, type FormEvent } from 'react'
import { useSearchParams } from 'react-router-dom'
import { useSearch, type SearchMode } from '@/api/hooks'
import { ITEM_TYPES, type ItemType } from '@/api/types'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Skeleton } from '@/components/ui/skeleton'
import { cn } from '@/lib/utils'
import { Loupe, Sieve } from '@lucasmarkes/hairline/react'
import { ErrorNotice, PageHeader } from '../components/common'
import { HairlineState } from '../components/HairlineState'
import { ItemCard } from '../components/ItemCard'
import { useSession } from '../session'

const MODES: { value: SearchMode; label: string }[] = [
  { value: 'all', label: 'All' },
  { value: 'text', label: 'Text' },
  { value: 'image', label: 'Images' },
]

/** Search (docs/09-web-app.md): meaning + keyword search over everything the team saved. */
export function SearchPage() {
  const { team } = useSession()
  const [params, setParams] = useSearchParams()
  const q = params.get('q') ?? ''
  const mode = (params.get('mode') as SearchMode) || 'all'
  const types = (params.get('types')?.split(',').filter(Boolean) ?? []) as ItemType[]
  const since = params.get('since') ?? undefined
  const hashtag = params.get('hashtag') ?? undefined
  const creator = params.get('creator') ?? undefined

  const search = useSearch(team.id, q, mode, types, { since, hashtag, creator })

  function update(next: { q?: string; mode?: SearchMode; types?: ItemType[]; since?: string | null }) {
    const p = new URLSearchParams(params)
    if (next.since !== undefined) {
      if (next.since) p.set('since', next.since)
      else p.delete('since')
    }
    if (next.q !== undefined) p.set('q', next.q)
    if (next.mode) p.set('mode', next.mode)
    if (next.types?.length) p.set('types', next.types.join(','))
    else if (next.types) p.delete('types')
    setParams(p)
  }

  return (
    <div className="space-y-5">
      <PageHeader title="Search" description="Ask in your own words; results match by meaning and by keyword." />

      {/* key resets the draft when the URL query changes (e.g. from the top bar). */}
      <QueryForm key={q} initial={q} onSubmit={v => update({ q: v })} />

      <div className="flex flex-wrap items-center gap-2">
        <div className="flex gap-1 rounded-[10px] bg-muted p-1" role="group" aria-label="Search mode">
          {MODES.map(m => (
            <button
              key={m.value}
              type="button"
              aria-pressed={mode === m.value}
              onClick={() => update({ mode: m.value })}
              className={cn('h-7 cursor-pointer rounded-[8px] px-3 text-xs', mode === m.value ? 'bg-card font-medium shadow-sm' : 'text-muted-foreground')}
            >
              {m.label}
            </button>
          ))}
        </div>
        <select aria-label="Saved" value={since ? (Date.now() - new Date(since).getTime() < 8 * 86_400_000 ? 'week' : Date.now() - new Date(since).getTime() < 32 * 86_400_000 ? 'month' : 'year') : ''}
          onChange={e => update({ since: e.target.value ? new Date(Date.now() - ({ week: 7, month: 31, year: 365 } as Record<string, number>)[e.target.value] * 86_400_000).toISOString() : null })}
          className="h-8 cursor-pointer rounded-full border bg-card px-3 text-xs">
          <option value="">Any time</option><option value="week">Last 7 days</option><option value="month">Last month</option><option value="year">Last year</option>
        </select>
        {(hashtag || creator) && (
          <button type="button" onClick={() => { const p = new URLSearchParams(params); p.delete('hashtag'); p.delete('creator'); setParams(p) }}
            className="h-8 cursor-pointer rounded-full border border-nav-ink bg-nav-ink px-3 text-xs text-white">
            {hashtag ? `#${hashtag}` : `@${creator}`} ✕
          </button>
        )}
        {ITEM_TYPES.map(t => (
          <button
            key={t}
            type="button"
            aria-pressed={types.includes(t)}
            onClick={() => update({ types: types.includes(t) ? types.filter(x => x !== t) : [...types, t] })}
            className={cn(
              'h-8 cursor-pointer rounded-full border px-3 text-xs transition-colors',
              types.includes(t) ? 'border-nav-ink bg-nav-ink text-white' : 'border-border bg-card hover:bg-accent',
            )}
          >
            {TYPE_LABEL[t]}
          </button>
        ))}
      </div>

      <ErrorNotice error={search.error} />

      {!q ? (
        <HairlineState figure={Loupe} label="A magnifying glass">Search docs, articles and notes your team saved. Try a question like you would ask a colleague.</HairlineState>
      ) : search.isPending ? (
        <div className="grid gap-3 sm:grid-cols-2 xl:grid-cols-3">
          {Array.from({ length: 3 }, (_, i) => (
            <Skeleton key={i} className="h-40 rounded-xl" />
          ))}
        </div>
      ) : search.data && search.data.length === 0 ? (
        <HairlineState figure={Sieve} label="A sieve with nothing caught">Nothing in your team's memory matches “{q}”.</HairlineState>
      ) : (
        <div className="grid gap-3 sm:grid-cols-2 xl:grid-cols-3">
          {search.data?.map(r => (
            <ItemCard key={r.item.id} item={r.item} snippet={r.match.snippet} />
          ))}
        </div>
      )}
    </div>
  )
}

function QueryForm({ initial, onSubmit }: { initial: string; onSubmit: (q: string) => void }) {
  const [draft, setDraft] = useState(initial)
  function submit(e: FormEvent) {
    e.preventDefault()
    if (draft.trim()) onSubmit(draft.trim())
  }
  return (
    <form onSubmit={submit} className="flex gap-2">
      <Input value={draft} onChange={e => setDraft(e.target.value)} placeholder="e.g. how do I set up tailwind in next.js" aria-label="Search query" maxLength={500} className="h-10" autoFocus />
      <Button type="submit" className="h-10" disabled={!draft.trim()}>
        Search
      </Button>
    </form>
  )
}
