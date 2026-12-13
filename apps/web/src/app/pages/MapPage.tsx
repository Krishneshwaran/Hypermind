import { useQuery } from '@tanstack/react-query'
import { ArrowLeft, ArrowUpRight, Layers, Loader2, Search, Shapes, X } from 'lucide-react'
import { useCallback, useEffect, useMemo, useState, type FormEvent } from 'react'
import { Link, useNavigate } from 'react-router-dom'
import { api } from '@/api/client'
import { useSearch } from '@/api/hooks'
import type { ItemSummary, ItemType } from '@/api/types'
import { Button } from '@/components/ui/button'
import { TYPE_LABEL, timeAgo } from '@/lib/format'
import { cn } from '@/lib/utils'
import { Hub, Terrain } from '@lucasmarkes/hairline/react'
import { ErrorNotice, StatusBadge, TypeIcon } from '../components/common'
import { HairlineState } from '../components/HairlineState'
import { MapCanvas2D } from '../components/MapCanvas2D'
import { MapScene } from '../components/MapScene'
import { useSession } from '../session'

type MapCluster = { id: string; label: string; keywords: string[]; size: number; center: [number, number]; center_z: number | null }
type MapPoint = {
  id: string; x: number; y: number; z: number | null; cluster_id: string | null; type: ItemType
  title: string | null; thumbnail_url: string | null; saved_by: string
}
type MapData = {
  map_run: { id: string; finished_at: string; item_count: number } | null
  clusters: MapCluster[]
  points: MapPoint[]
  pending_count: number
}
type ColorBy = 'group' | 'type'
type Tab = 'groups' | 'types' | 'items'

// Tableau 10, then the darker half of Tableau 20: distinct, calm, colour-blind friendlier (also used by Embedding Atlas).
const PALETTE = ['#4e79a7', '#f28e2b', '#59a14f', '#e15759', '#b07aa1', '#76b7b2', '#edc948', '#ff9da7', '#9c755f', '#bab0ac',
  '#499894', '#b6992d', '#d37295', '#79706e', '#86bcb6', '#f1ce63', '#8cd17d', '#ff9d9a', '#d4a6c8', '#a0cbe8']
const NONE = '#a8a29e'
const SIMILAR = 6

/** "user · design · law" -> "User · Design": two words read faster on a map than three (Nomic-style topic labels). */
function shortLabel(label: string) {
  return label.split('·').map(w => w.trim()).filter(Boolean).slice(0, 2).map(w => w[0].toUpperCase() + w.slice(1)).join(' · ')
}

/**
 * Team map. Layout after Apple's Embedding Atlas and Nomic Atlas: the map is the canvas, groups carry
 * floating labels, and one side panel (groups, types, items, or the selected item) is linked to it.
 */
export function MapPage() {
  const [touch] = useState(() => typeof window !== 'undefined' && window.matchMedia('(pointer: coarse)').matches)
  const { team } = useSession()
  const navigate = useNavigate()
  const map = useQuery({ queryKey: ['map', team.id], queryFn: () => api<MapData>('/v1/map'), refetchInterval: 30_000 })
  // First 100 ready items (API page limit); points beyond that show without a summary.
  const items = useQuery({
    queryKey: ['map-items', team.id],
    queryFn: () => api<{ items: ItemSummary[] }>('/v1/items?limit=100&status=ready').then(r => r.items),
  })

  const [colorBy, setColorBy] = useState<ColorBy>('group')
  const [view, setView] = useState<'2d' | '3d'>('2d')
  const [tab, setTab] = useState<Tab>('groups')
  const [focus, setFocus] = useState<Set<string>>(new Set()) // groups or types, by colorBy
  const [emphasis, setEmphasis] = useState<string | null>(null) // group hovered in the panel
  const [selected, setSelected] = useState<string | null>(null)
  const [hover, setHover] = useState<{ p: MapPoint; x: number; y: number } | null>(null)
  const [draft, setDraft] = useState('')
  const [query, setQuery] = useState('')
  const search = useSearch(team.id, query, 'all', [])

  const d = map.data
  const points = useMemo(() => d?.points ?? [], [d])
  const clusters = useMemo(() => d?.clusters ?? [], [d])
  const clusterById = useMemo(() => new Map(clusters.map(c => [c.id, c])), [clusters])
  const groupColor = useMemo(() => new Map(clusters.map((c, i) => [c.id, PALETTE[i % PALETTE.length]])), [clusters])
  const types = useMemo(() => {
    const n = new Map<ItemType, number>()
    points.forEach(p => n.set(p.type, (n.get(p.type) ?? 0) + 1))
    return [...n.entries()].sort((a, b) => b[1] - a[1])
  }, [points])
  const typeColor = useMemo(() => new Map(types.map(([t], i) => [t, PALETTE[i % PALETTE.length]])), [types])
  const groupCount = useMemo(() => {
    const n = new Map<string, number>()
    points.forEach(p => p.cluster_id && n.set(p.cluster_id, (n.get(p.cluster_id) ?? 0) + 1))
    return n
  }, [points])
  // Stable array: a new one each render would rebuild the 3D geometry every time.
  const sceneClusters = useMemo(
    () => clusters.map(c => ({ ...c, label: shortLabel(c.label), color: groupColor.get(c.id) ?? NONE, size: groupCount.get(c.id) ?? c.size })),
    [clusters, groupColor, groupCount],
  )
  const keyOf = useCallback((p: MapPoint) => (colorBy === 'group' ? p.cluster_id ?? 'none' : p.type), [colorBy])
  const colorOf = useCallback(
    (p: MapPoint) => (colorBy === 'group' ? (p.cluster_id ? groupColor.get(p.cluster_id) : undefined) : typeColor.get(p.type)) ?? NONE,
    [colorBy, groupColor, typeColor],
  )

  // Search keeps the strong matches (>= 30 % of the best score) so the map stays selective.
  const hits = useMemo(() => {
    if (!query || !search.data || search.isFetching) return null
    const best = search.data[0]?.score ?? 0
    return search.data.filter(r => r.score >= best * 0.3).map(r => r.item.id)
  }, [query, search.data, search.isFetching])
  const active = useMemo(() => {
    const hitSet = hits ? new Set(hits) : null
    return new Set(points.filter(p => (!hitSet || hitSet.has(p.id)) && (!focus.size || focus.has(keyOf(p)))).map(p => p.id))
  }, [points, hits, focus, keyOf])
  const filtered = active.size !== points.length

  const byId = useMemo(() => new Map((items.data ?? []).map(i => [i.id, i])), [items.data])
  const pointById = useMemo(() => new Map(points.map(p => [p.id, p])), [points])
  const listed = useMemo(
    () => (hits ? hits.filter(id => active.has(id)) : points.filter(p => active.has(p.id)).map(p => p.id)),
    [hits, points, active],
  )
  // Nearest items in the layout: the map's own idea of "related".
  const similar = useMemo(() => {
    const s = selected ? pointById.get(selected) : undefined
    if (!s) return []
    const dist = (p: MapPoint) => (p.x - s.x) ** 2 + (p.y - s.y) ** 2 + ((p.z ?? 0) - (s.z ?? 0)) ** 2
    return points.filter(p => p.id !== s.id).sort((a, b) => dist(a) - dist(b)).slice(0, SIMILAR)
  }, [selected, pointById, points])

  useEffect(() => {
    if (query) setTab('items')
  }, [query])

  const toggleFocus = (key: string) =>
    setFocus(f => {
      const n = new Set(f)
      if (n.has(key)) n.delete(key)
      else n.add(key)
      return n
    })
  const clearAll = () => {
    setFocus(new Set())
    setQuery('')
    setDraft('')
    setSelected(null)
  }
  const submit = (e: FormEvent) => {
    e.preventDefault()
    setQuery(draft.trim())
  }

  if (map.isPending) return <HairlineState figure={Hub} label="Loading the team map">Loading the map…</HairlineState>
  if (map.error) return <ErrorNotice error={map.error} />
  if (!d?.map_run || points.length === 0) {
    return (
      <div className="rounded-2xl border bg-card">
        <HairlineState figure={Terrain} label="An empty map waiting for items">
          No map yet. The map is built once the team has 5 ready items; it can take a minute after that.
        </HairlineState>
      </div>
    )
  }

  const sel = selected ? pointById.get(selected) : undefined

  return (
    <div className="-m-1 flex flex-col gap-3 lg:h-[calc(100dvh-124px)] lg:min-h-[560px] lg:flex-row">
      {/* Map canvas */}
      <section className="relative h-[62vh] min-h-[420px] min-w-0 flex-1 overflow-hidden rounded-2xl border bg-card lg:h-auto" aria-label="Team map">
        {view === '2d' ? (
          <MapCanvas2D
            className="absolute inset-0"
            points={points}
            clusters={sceneClusters}
            active={active}
            filtered={filtered}
            emphasis={emphasis}
            selected={selected}
            colorOf={colorOf}
            tintGroups={colorBy === 'group'}
            onHover={setHover}
            onSelect={setSelected}
            onOpen={id => navigate(`/items/${id}`)}
          />
        ) : (
        <MapScene
          className="absolute inset-0"
          points={points}
          clusters={sceneClusters}
          active={active}
          filtered={filtered}
          emphasis={emphasis}
          selected={selected}
          colorOf={colorOf}
          showGroupLabels={colorBy === 'group'}
          onHover={setHover}
          onSelect={setSelected}
          onOpen={id => navigate(`/items/${id}`)}
        />
        )}

        {/* Floating toolbar */}
        <div className="pointer-events-none absolute inset-x-3 top-3 flex flex-wrap items-start gap-2">
          <form onSubmit={submit} role="search" className="pointer-events-auto relative w-full max-w-sm">
            <Search className="pointer-events-none absolute top-1/2 left-3 z-10 size-4 -translate-y-1/2 text-muted-foreground" />
            <input
              value={draft}
              onChange={e => setDraft(e.target.value)}
              placeholder="Find on the map…"
              aria-label="Find on the map"
              className="h-10 w-full rounded-xl border border-border bg-card/95 pr-9 pl-9 text-sm shadow-sm backdrop-blur outline-none placeholder:text-muted-foreground focus:border-nav-icon/40"
            />
            {search.isFetching ? (
              <Loader2 className="absolute top-1/2 right-3 size-4 -translate-y-1/2 animate-spin text-muted-foreground" aria-label="Searching" />
            ) : draft ? (
              <button type="button" aria-label="Clear search" onClick={() => { setDraft(''); setQuery('') }} className="absolute top-1/2 right-2.5 grid size-5 -translate-y-1/2 cursor-pointer place-items-center rounded text-muted-foreground hover:bg-muted">
                <X className="size-3.5" />
              </button>
            ) : null}
          </form>
          <div className="pointer-events-auto flex h-10 items-center gap-0.5 rounded-xl border border-border bg-card/95 p-1 shadow-sm backdrop-blur" role="group" aria-label="Colour by">
            {([['group', 'Groups', Layers], ['type', 'Types', Shapes]] as const).map(([v, label, Icon]) => (
              <button
                key={v}
                type="button"
                aria-pressed={colorBy === v}
                onClick={() => { setColorBy(v); setFocus(new Set()); setTab(v === 'group' ? 'groups' : 'types') }}
                className={cn('flex h-full cursor-pointer items-center gap-1.5 rounded-lg px-2.5 text-xs transition-colors',
                  colorBy === v ? 'bg-nav-ink text-white' : 'text-muted-foreground hover:bg-muted hover:text-foreground')}
              >
                <Icon className="size-3.5" /> {label}
              </button>
            ))}
          </div>
          <div className="pointer-events-auto flex h-10 items-center gap-0.5 rounded-xl border border-border bg-card/95 p-1 shadow-sm backdrop-blur" role="group" aria-label="View">
            {(['2d', '3d'] as const).map(v => (
              <button
                key={v}
                type="button"
                aria-pressed={view === v}
                onClick={() => setView(v)}
                className={cn('h-full cursor-pointer rounded-lg px-2.5 text-xs font-medium uppercase transition-colors',
                  view === v ? 'bg-nav-ink text-white' : 'text-muted-foreground hover:bg-muted hover:text-foreground')}
              >
                {v}
              </button>
            ))}
          </div>
          {(filtered || selected) && (
            <button type="button" onClick={clearAll} className="pointer-events-auto flex h-10 cursor-pointer items-center gap-1.5 rounded-xl border border-border bg-card/95 px-3 text-xs shadow-sm backdrop-blur hover:bg-muted">
              <X className="size-3.5" /> {filtered ? `Clear · ${active.size} of ${points.length}` : 'Clear selection'}
            </button>
          )}
        </div>

        {hover && <HoverCard hover={hover} group={hover.p.cluster_id ? clusterById.get(hover.p.cluster_id)?.label : undefined} color={colorOf(hover.p)} />}

        <p className="pointer-events-none absolute bottom-3 left-3 rounded-md bg-card/80 px-2 py-1 text-[11px] text-muted-foreground backdrop-blur">
          {touch
            ? (view === '2d' ? 'Drag to move · pinch to zoom · tap a dot' : 'Drag to rotate · pinch to zoom · tap a dot')
            : (view === '2d' ? 'Drag to move · scroll to zoom · click a dot · double-click to open' : 'Drag to rotate · scroll to zoom · click a dot · double-click to open')}
          {d.pending_count > 0 && ` · ${d.pending_count} new not placed yet`}
        </p>
      </section>

      {/* Side panel */}
      <aside className="flex min-h-0 w-full shrink-0 flex-col overflow-hidden rounded-2xl border bg-card lg:w-[340px]">
        {sel ? (
          <Details
            point={sel}
            item={byId.get(sel.id)}
            group={sel.cluster_id ? clusterById.get(sel.cluster_id) : undefined}
            color={colorOf(sel)}
            similar={similar}
            byId={byId}
            colorOf={colorOf}
            onBack={() => setSelected(null)}
            onPick={setSelected}
          />
        ) : (
          <>
            <div className="border-b px-4 pt-4 pb-3">
              <h1 className="text-base font-semibold">Team map</h1>
              <p className="mt-0.5 text-xs text-muted-foreground">
                {points.length} items · {clusters.length} groups · updated {timeAgo(d.map_run.finished_at)}
              </p>
              <div className="mt-3 flex gap-1 rounded-[10px] bg-muted p-1" role="tablist">
                {([['groups', 'Groups'], ['types', 'Types'], ['items', query ? `Matches (${listed.length})` : 'Items']] as const).map(([v, label]) => (
                  <button
                    key={v}
                    type="button"
                    role="tab"
                    aria-selected={tab === v}
                    onClick={() => setTab(v)}
                    className={cn('h-7 flex-1 cursor-pointer rounded-[8px] text-xs transition-colors', tab === v ? 'bg-card font-medium shadow-sm' : 'text-muted-foreground hover:text-foreground')}
                  >
                    {label}
                  </button>
                ))}
              </div>
            </div>
            <div className="min-h-0 flex-1 overflow-y-auto p-2">
              {tab === 'groups' && (
                <ul className="space-y-0.5" onMouseLeave={() => setEmphasis(null)}>
                  {clusters.map(c => {
                    const n = groupCount.get(c.id) ?? 0
                    const on = focus.has(c.id)
                    return (
                      <li key={c.id}>
                        <button
                          type="button"
                          aria-pressed={on}
                          onMouseEnter={() => setEmphasis(c.id)}
                          onFocus={() => setEmphasis(c.id)}
                          onClick={() => { if (colorBy !== 'group') { setColorBy('group'); setFocus(new Set([c.id])) } else toggleFocus(c.id) }}
                          className={cn('w-full cursor-pointer rounded-lg px-2.5 py-2 text-left transition-colors hover:bg-muted',
                            on && 'bg-muted', colorBy === 'group' && focus.size > 0 && !on && 'opacity-50')}
                        >
                          <span className="flex items-center gap-2">
                            <span className="size-2.5 shrink-0 rounded-full" style={{ background: groupColor.get(c.id) }} />
                            <span className="truncate text-sm font-medium">{shortLabel(c.label)}</span>
                            <span className="ml-auto text-xs tabular-nums text-muted-foreground">{n}</span>
                          </span>
                          <span className="mt-1.5 ml-[18px] block h-1 overflow-hidden rounded-full bg-muted">
                            <span className="block h-full rounded-full" style={{ width: `${(n / Math.max(1, ...groupCount.values())) * 100}%`, background: groupColor.get(c.id) }} />
                          </span>
                          <span className="mt-1.5 ml-[18px] block truncate text-[11px] text-muted-foreground">{c.keywords.join(' · ')}</span>
                        </button>
                      </li>
                    )
                  })}
                </ul>
              )}
              {tab === 'types' && (
                <ul className="space-y-0.5">
                  {types.map(([t, n]) => {
                    const on = focus.has(t)
                    return (
                      <li key={t}>
                        <button
                          type="button"
                          aria-pressed={on}
                          onClick={() => { if (colorBy !== 'type') { setColorBy('type'); setFocus(new Set([t])) } else toggleFocus(t) }}
                          className={cn('grid w-full cursor-pointer grid-cols-[110px_1fr_28px] items-center gap-2 rounded-lg px-2.5 py-2 text-left text-sm hover:bg-muted',
                            on && 'bg-muted', colorBy === 'type' && focus.size > 0 && !on && 'opacity-50')}
                        >
                          <span className="flex items-center gap-2 truncate">
                            <TypeIcon type={t} className="size-4 shrink-0 text-nav-icon" /> {TYPE_LABEL[t]}
                          </span>
                          <span className="h-1.5 overflow-hidden rounded-full bg-muted">
                            <span className="block h-full rounded-full" style={{ width: `${(n / types[0][1]) * 100}%`, background: colorBy === 'type' ? typeColor.get(t) : '#4e79a7' }} />
                          </span>
                          <span className="text-right text-xs tabular-nums text-muted-foreground">{n}</span>
                        </button>
                      </li>
                    )
                  })}
                </ul>
              )}
              {tab === 'items' && (
                listed.length === 0 ? (
                  <p className="px-3 py-8 text-center text-sm text-muted-foreground">{query && search.isFetching ? 'Searching…' : 'Nothing matches.'}</p>
                ) : (
                  <ul className="space-y-0.5">
                    {listed.map(id => {
                      const p = pointById.get(id)
                      return p ? <ItemRow key={id} point={p} item={byId.get(id)} color={colorOf(p)} onPick={() => setSelected(id)} /> : null
                    })}
                  </ul>
                )
              )}
            </div>
          </>
        )}
      </aside>
    </div>
  )
}

function ItemRow({ point, item, color, onPick }: { point: MapPoint; item?: ItemSummary; color: string; onPick: () => void }) {
  return (
    <li>
      <button type="button" onClick={onPick} className="flex w-full cursor-pointer items-start gap-2.5 rounded-lg px-2.5 py-2 text-left hover:bg-muted">
        <span className="relative mt-0.5 grid size-7 shrink-0 place-items-center rounded-lg bg-muted text-nav-icon">
          <TypeIcon type={point.type} className="size-3.5" />
          <span className="absolute -right-0.5 -bottom-0.5 size-2.5 rounded-full border-2 border-card" style={{ background: color }} />
        </span>
        <span className="min-w-0 flex-1">
          <span className="line-clamp-2 text-sm font-medium">{point.title ?? item?.url ?? '(untitled)'}</span>
          <span className="block truncate text-[11px] text-muted-foreground">
            {TYPE_LABEL[point.type]}{item?.source_domain && ` · ${item.source_domain}`}{item && ` · ${item.saved_by.display_name}`}
          </span>
        </span>
      </button>
    </li>
  )
}

function Details({ point, item, group, color, similar, byId, colorOf, onBack, onPick }: {
  point: MapPoint; item?: ItemSummary; group?: MapCluster; color: string; similar: MapPoint[]
  byId: Map<string, ItemSummary>; colorOf: (p: MapPoint) => string; onBack: () => void; onPick: (id: string) => void
}) {
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div className="flex items-center gap-2 border-b px-2 py-2">
        <Button variant="ghost" size="sm" onClick={onBack}><ArrowLeft /> Map</Button>
      </div>
      <div className="min-h-0 flex-1 space-y-4 overflow-y-auto p-4">
        {point.thumbnail_url && <img src={point.thumbnail_url} alt="" className="aspect-video w-full rounded-lg border object-cover" />}
        <div className="space-y-2">
          <div className="flex flex-wrap items-center gap-2 text-xs text-muted-foreground">
            <TypeIcon type={point.type} className="size-3.5" /> {TYPE_LABEL[point.type]}
            {item?.source_domain && <span>· {item.source_domain}</span>}
            {item && <StatusBadge status={item.status} extraction={item.extraction_status} />}
          </div>
          <h2 className="text-base leading-snug font-semibold">{point.title ?? item?.url ?? '(untitled)'}</h2>
          {item && <p className="text-xs text-muted-foreground">Saved by {item.saved_by.display_name} · {timeAgo(item.created_at)}</p>}
          {group && (
            <p className="inline-flex items-center gap-1.5 rounded-full border px-2.5 py-1 text-xs">
              <span className="size-2 rounded-full" style={{ background: color }} /> {shortLabel(group.label)}
            </p>
          )}
          {item?.tags.length ? <p className="text-xs text-muted-foreground">{item.tags.map(t => `#${t}`).join(' ')}</p> : null}
        </div>
        <div className="flex gap-2">
          <Button asChild size="sm" className="flex-1">
            <Link to={`/items/${point.id}`} className="no-underline">Open item</Link>
          </Button>
          {item?.url && (
            <Button asChild size="sm" variant="outline">
              <a href={item.url} target="_blank" rel="noreferrer noopener" className="no-underline">Source <ArrowUpRight /></a>
            </Button>
          )}
        </div>
        <div>
          <p className="mb-1.5 text-xs font-medium text-muted-foreground">Nearby on the map</p>
          <ul className="-mx-2 space-y-0.5">
            {similar.map(p => <ItemRow key={p.id} point={p} item={byId.get(p.id)} color={colorOf(p)} onPick={() => onPick(p.id)} />)}
          </ul>
        </div>
      </div>
    </div>
  )
}

function HoverCard({ hover, group, color }: { hover: { p: MapPoint; x: number; y: number }; group?: string; color: string }) {
  const { p, x, y } = hover
  return (
    <div className="pointer-events-none absolute z-10 w-64 rounded-xl border bg-card p-3 text-xs shadow-lg" style={{ left: Math.max(8, x + 14), top: Math.max(60, y + 14) }}>
      {p.thumbnail_url && <img src={p.thumbnail_url} alt="" className="mb-2 aspect-video w-full rounded-md border object-cover" />}
      <p className="flex items-center gap-1.5 text-muted-foreground"><TypeIcon type={p.type} className="size-3.5" />{TYPE_LABEL[p.type]}</p>
      <p className="mt-1 line-clamp-3 text-sm font-medium text-foreground">{p.title ?? '(untitled)'}</p>
      {group && (
        <p className="mt-1.5 flex items-center gap-1.5 truncate text-muted-foreground">
          <span className="size-2 shrink-0 rounded-full" style={{ background: color }} /> {shortLabel(group)}
        </p>
      )}
    </div>
  )
}
