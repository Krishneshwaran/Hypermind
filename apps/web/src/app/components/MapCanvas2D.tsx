import { Maximize2, Minus, Plus } from 'lucide-react'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { cn } from '@/lib/utils'

export type FlatPoint = { id: string; x: number; y: number; cluster_id: string | null; title: string | null }
export type FlatCluster = { id: string; label: string; color: string; size: number }

type Props<P extends FlatPoint> = {
  points: P[]
  clusters: FlatCluster[]
  active: Set<string>
  filtered: boolean
  emphasis?: string | null
  selected: string | null
  colorOf: (p: P) => string
  /** Tint islands with the group colour (false: neutral grey, e.g. when dots are coloured by type). */
  tintGroups?: boolean
  className?: string
  onHover: (h: { p: P; x: number; y: number } | null) => void
  onSelect: (id: string | null) => void
  onOpen: (id: string) => void
}

type Xf = { k: number; x: number; y: number }
type Laid = { x: number; y: number }
type Island = { id: string; hull: Laid[]; top: Laid; cx: number; cy: number }

const SPAN = 1000 // layout units for the whole map
const MAX_SPREAD = 110 // a group is drawn at most this far from its centre: compact islands
const MIN_GAP = 22 // between dots of one group
const ISLAND_PAD = 30 // dot -> island edge
const ISLAND_GAP = 34 // between islands
const DOT_PX = 6.5
const NEUTRAL = '#a8a29e'

/**
 * Islands layout: keep each group's internal shape from the embedding layout (UMAP x/y), but shrink
 * spread-out groups and push groups apart until their circles no longer overlap. Grouping becomes
 * the first thing you see; inside a group, nearby still means similar.
 */
function layout<P extends FlatPoint>(points: P[]) {
  const pos = new Map<string, Laid>()
  if (!points.length) return { pos, islands: [] as Island[] }
  const xs = points.map(p => p.x), ys = points.map(p => p.y)
  const minX = Math.min(...xs), minY = Math.min(...ys)
  const range = Math.max(1e-9, Math.max(...xs) - minX, Math.max(...ys) - minY)
  const norm = (p: P) => ({ x: ((p.x - minX) / range) * SPAN, y: ((p.y - minY) / range) * SPAN })

  const groups = new Map<string, P[]>()
  for (const p of points) {
    const key = p.cluster_id ?? `solo:${p.id}`
    groups.set(key, [...(groups.get(key) ?? []), p])
  }
  type G = { key: string; members: P[]; c: Laid; off: Laid[]; r: number }
  const gs: G[] = [...groups].map(([key, members]) => {
    const ps = members.map(norm)
    const c = { x: ps.reduce((a, p) => a + p.x, 0) / ps.length, y: ps.reduce((a, p) => a + p.y, 0) / ps.length }
    let off = ps.map(p => ({ x: p.x - c.x, y: p.y - c.y }))
    const far = Math.max(1e-9, ...off.map(o => Math.hypot(o.x, o.y)))
    const cap = Math.min(MAX_SPREAD, 14 * Math.sqrt(members.length) + 10)
    if (far > cap) off = off.map(o => ({ x: (o.x / far) * cap, y: (o.y / far) * cap }))
    // Spread dots of one group that sit on top of each other.
    for (let it = 0; it < 40; it++) {
      for (let i = 0; i < off.length; i++) for (let j = i + 1; j < off.length; j++) {
        let dx = off[j].x - off[i].x, dy = off[j].y - off[i].y
        let d = Math.hypot(dx, dy)
        if (d >= MIN_GAP) continue
        if (d < 1e-6) { dx = Math.cos(i + j); dy = Math.sin(i + j); d = 1 }
        const push = (MIN_GAP - d) / 2
        off[i].x -= (dx / d) * push; off[i].y -= (dy / d) * push
        off[j].x += (dx / d) * push; off[j].y += (dy / d) * push
      }
    }
    const r = Math.max(0, ...off.map(o => Math.hypot(o.x, o.y))) + ISLAND_PAD
    return { key, members, c, off, r }
  })

  // Separate the islands: pairwise push-apart plus a gentle pull to the middle to stay compact.
  const mid = { x: SPAN / 2, y: SPAN / 2 }
  for (let it = 0; it < 300; it++) {
    for (const g of gs) { g.c.x += (mid.x - g.c.x) * 0.01; g.c.y += (mid.y - g.c.y) * 0.01 }
    for (let i = 0; i < gs.length; i++) for (let j = i + 1; j < gs.length; j++) {
      const a = gs[i], b = gs[j]
      let dx = b.c.x - a.c.x, dy = b.c.y - a.c.y
      let d = Math.hypot(dx, dy)
      const min = a.r + b.r + ISLAND_GAP
      if (d >= min) continue
      if (d < 1e-6) { dx = Math.cos(i * 7 + j); dy = Math.sin(i * 7 + j); d = 1 }
      const push = (min - d) / 2, wa = b.r / (a.r + b.r), wb = a.r / (a.r + b.r) // small islands move more
      a.c.x -= (dx / d) * push * wa * 2; a.c.y -= (dy / d) * push * wa * 2
      b.c.x += (dx / d) * push * wb * 2; b.c.y += (dy / d) * push * wb * 2
    }
  }

  const islands: Island[] = []
  for (const g of gs) {
    const ps = g.off.map(o => ({ x: g.c.x + o.x, y: g.c.y + o.y }))
    g.members.forEach((m, i) => pos.set(m.id, ps[i]))
    if (g.key.startsWith('solo:')) continue
    const top = ps.reduce((a, p) => (p.y < a.y ? p : a), ps[0])
    islands.push({ id: g.key, hull: convexHull(ps), top: { x: g.c.x, y: top.y }, cx: g.c.x, cy: g.c.y })
  }
  return { pos, islands }
}

/** Andrew's monotone chain. */
function convexHull(ps: Laid[]): Laid[] {
  const s = [...ps].sort((a, b) => a.x - b.x || a.y - b.y)
  if (s.length < 3) return s
  const cross = (o: Laid, a: Laid, b: Laid) => (a.x - o.x) * (b.y - o.y) - (a.y - o.y) * (b.x - o.x)
  const lo: Laid[] = [], hi: Laid[] = []
  for (const p of s) { while (lo.length >= 2 && cross(lo[lo.length - 2], lo[lo.length - 1], p) <= 0) lo.pop(); lo.push(p) }
  for (const p of s.reverse()) { while (hi.length >= 2 && cross(hi[hi.length - 2], hi[hi.length - 1], p) <= 0) hi.pop(); hi.push(p) }
  return [...lo.slice(0, -1), ...hi.slice(0, -1)]
}

const hullPath = (h: Laid[]) => (h.length ? `M${h.map(p => `${p.x},${p.y}`).join('L')}Z` : '')

/** Flat team map: groups as tinted islands with their names, items as dots inside them. */
export function MapCanvas2D<P extends FlatPoint>({
  points, clusters, active, filtered, emphasis = null, selected, colorOf, tintGroups = true, className, onHover, onSelect, onOpen,
}: Props<P>) {
  const host = useRef<HTMLDivElement>(null)
  const [size, setSize] = useState({ w: 0, h: 0 })
  const [xf, setXf] = useState<Xf>({ k: 1, x: 0, y: 0 })
  const xfRef = useRef(xf)
  useEffect(() => { xfRef.current = xf }, [xf])
  const [grabbing, setGrabbing] = useState(false)
  const moved = useRef(false)
  const anim = useRef(0)
  const { pos, islands } = useMemo(() => layout(points), [points])
  const clusterById = useMemo(() => new Map(clusters.map(c => [c.id, c])), [clusters])

  useEffect(() => {
    const el = host.current
    if (!el) return
    const ro = new ResizeObserver(() => setSize({ w: el.clientWidth, h: el.clientHeight }))
    ro.observe(el)
    return () => ro.disconnect()
  }, [])

  const glide = useCallback((to: Xf) => {
    cancelAnimationFrame(anim.current)
    const from = xfRef.current, t0 = performance.now()
    const step = (now: number) => {
      const t = Math.min(1, (now - t0) / 450), e = 1 - (1 - t) ** 3
      setXf({ k: from.k + (to.k - from.k) * e, x: from.x + (to.x - from.x) * e, y: from.y + (to.y - from.y) * e })
      if (t < 1) anim.current = requestAnimationFrame(step)
    }
    anim.current = requestAnimationFrame(step)
  }, [])

  const fitTo = useCallback((ids: string[] | null, animate: boolean) => {
    if (!size.w || !size.h) return
    const ps = (ids ?? points.map(p => p.id)).map(id => pos.get(id)).filter((p): p is Laid => !!p)
    if (!ps.length) return
    const pad = ids ? 60 : ISLAND_PAD + 26 // room for island edges and names
    const minX = Math.min(...ps.map(p => p.x)) - pad, maxX = Math.max(...ps.map(p => p.x)) + pad
    const minY = Math.min(...ps.map(p => p.y)) - pad - 24, maxY = Math.max(...ps.map(p => p.y)) + pad
    const k = Math.min(4, (size.w - 32) / (maxX - minX), (size.h - 90) / (maxY - minY)) // 90: toolbar and hint
    const to = { k, x: size.w / 2 - ((minX + maxX) / 2) * k, y: (size.h + 40) / 2 - ((minY + maxY) / 2) * k }
    if (animate) glide(to)
    else setXf(to)
  }, [size, points, pos, glide])

  // Fit on first layout and on resize, until the user pans or zooms.
  useEffect(() => { if (!moved.current) fitTo(null, false) }, [fitTo])
  // Frame matches when a search or filter narrows the map; show everything when cleared.
  const activeKey = filtered ? [...active].sort().join(',') : ''
  useEffect(() => {
    moved.current = false
    fitTo(filtered ? [...active] : null, true)
  }, [activeKey]) // eslint-disable-line react-hooks/exhaustive-deps

  // Wheel zoom around the cursor (non-passive so the page does not scroll).
  useEffect(() => {
    const el = host.current
    if (!el) return
    const onWheel = (e: WheelEvent) => {
      e.preventDefault()
      cancelAnimationFrame(anim.current)
      moved.current = true
      const r = el.getBoundingClientRect(), mx = e.clientX - r.left, my = e.clientY - r.top
      setXf(f => {
        const k = Math.min(8, Math.max(0.2, f.k * Math.exp(-e.deltaY * 0.0015)))
        return { k, x: mx - ((mx - f.x) / f.k) * k, y: my - ((my - f.y) / f.k) * k }
      })
    }
    el.addEventListener('wheel', onWheel, { passive: false })
    return () => el.removeEventListener('wheel', onWheel)
  }, [])

  const drag = useRef<{ x: number; y: number; sx: number; sy: number; moved: boolean } | null>(null)
  const onPointerDown = (e: React.PointerEvent) => {
    drag.current = { x: e.clientX, y: e.clientY, sx: xf.x, sy: xf.y, moved: false }
    ;(e.currentTarget as HTMLElement).setPointerCapture(e.pointerId)
  }
  const onPointerMove = (e: React.PointerEvent) => {
    const d = drag.current
    if (!d) return
    const dx = e.clientX - d.x, dy = e.clientY - d.y
    if (!d.moved && Math.abs(dx) + Math.abs(dy) < 4) return
    if (!d.moved) setGrabbing(true)
    d.moved = true
    moved.current = true
    onHover(null)
    setXf(f => ({ ...f, x: d.sx + dx, y: d.sy + dy }))
  }
  const onPointerUp = (e: React.PointerEvent) => {
    const d = drag.current
    drag.current = null
    setGrabbing(false)
    if (d && !d.moved) {
      const id = (document.elementFromPoint(e.clientX, e.clientY) as HTMLElement | null)?.closest<HTMLElement>('[data-id]')?.dataset.id
      onSelect(id ?? null)
    }
  }
  const zoomBy = (f: number) => {
    moved.current = true
    const cx = size.w / 2, cy = size.h / 2
    const k = Math.min(8, Math.max(0.2, xf.k * f))
    glide({ k, x: cx - ((cx - xf.x) / xf.k) * k, y: cy - ((cy - xf.y) / xf.k) * k })
  }

  const isOn = (p: P) => (!filtered || active.has(p.id)) && (!emphasis || p.cluster_id === emphasis)
  const r = DOT_PX / xf.k
  const maxSize = Math.max(1, ...clusters.map(c => c.size))
  const showTitles = xf.k > 1.6 || (filtered && active.size <= 12)

  return (
    <div
      ref={host}
      className={cn('touch-none overflow-hidden outline-none select-none', grabbing ? 'cursor-grabbing' : 'cursor-grab', className)}
      tabIndex={0}
      role="application"
      aria-roledescription="interactive map"
      aria-label={`Map of ${points.length} saved items in ${clusters.length} groups. The side panel lists the same items.`}
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={onPointerUp}
      onPointerLeave={() => onHover(null)}
      onDoubleClick={e => {
        const id = (e.target as HTMLElement).closest<HTMLElement>('[data-id]')?.dataset.id
        if (id) onOpen(id)
      }}
      onKeyDown={e => {
        if (e.key === 'Escape') onSelect(null)
        if (e.key === '+' || e.key === '=') zoomBy(1.4)
        if (e.key === '-') zoomBy(1 / 1.4)
        if (e.key === 'r' || e.key === 'R') { moved.current = false; fitTo(null, true) }
      }}
    >
      <svg width={size.w} height={size.h} className="absolute inset-0">
        <defs>
          <pattern id="hm-dots" width="22" height="22" patternUnits="userSpaceOnUse">
            <circle cx="1" cy="1" r="1" fill="#e7e5e4" />
          </pattern>
        </defs>
        <rect width="100%" height="100%" fill="url(#hm-dots)" />
        <g transform={`translate(${xf.x},${xf.y}) scale(${xf.k})`}>
          {/* Islands: the hull drawn with a thick round stroke becomes a padded, rounded blob. */}
          {islands.map(isl => {
            const c = clusterById.get(isl.id)
            const color = tintGroups ? c?.color ?? NEUTRAL : NEUTRAL
            const dim = (emphasis && emphasis !== isl.id) || (filtered && !points.some(p => p.cluster_id === isl.id && active.has(p.id)))
            const d = hullPath(isl.hull)
            return (
              <g key={isl.id} className="transition-opacity duration-200" opacity={dim ? 0.25 : 1}>
                {/* edge: a slightly wider band, then an opaque island on top leaves a thin coloured outline */}
                <path d={d} fill={color} stroke={color} strokeOpacity={0.5} fillOpacity={0.5} strokeWidth={ISLAND_PAD * 2 + 2.5 / xf.k} strokeLinejoin="round" strokeLinecap="round" />
                <path d={d} fill="#fff" stroke="#fff" strokeWidth={ISLAND_PAD * 2} strokeLinejoin="round" strokeLinecap="round" />
                <g opacity={emphasis === isl.id ? 0.2 : 0.1}>
                  <path d={d} fill={color} stroke={color} strokeWidth={ISLAND_PAD * 2} strokeLinejoin="round" strokeLinecap="round" />
                </g>
              </g>
            )
          })}
          {points.map(p => {
            const q = pos.get(p.id)
            if (!q) return null
            const on = isOn(p), sel = p.id === selected
            return (
              <g key={p.id} data-id={p.id} className="cursor-pointer" opacity={on ? 1 : 0.18}
                onPointerEnter={e => {
                  if (drag.current?.moved) return
                  const rect = host.current!.getBoundingClientRect()
                  onHover({ p, x: e.clientX - rect.left, y: e.clientY - rect.top })
                }}
                onPointerLeave={() => onHover(null)}
              >
                <circle cx={q.x} cy={q.y} r={r * 2.4} fill="transparent" />
                {sel && <circle cx={q.x} cy={q.y} r={r * 2.1} fill="none" stroke="#1c1c1c" strokeWidth={2 / xf.k} />}
                <circle cx={q.x} cy={q.y} r={sel ? r * 1.35 : r} fill={colorOf(p)} stroke="#fff" strokeWidth={1.75 / xf.k} />
              </g>
            )
          })}
        </g>
      </svg>

      {/* Names: HTML on top so they stay crisp and the same size at every zoom. */}
      <div className="pointer-events-none absolute inset-0">
        {islands.map(isl => {
          const c = clusterById.get(isl.id)
          if (!c) return null
          const sx = isl.top.x * xf.k + xf.x, sy = (isl.top.y - ISLAND_PAD) * xf.k + xf.y
          const dim = (emphasis && emphasis !== isl.id) || filtered
          return (
            <div key={isl.id} className="absolute flex -translate-x-1/2 -translate-y-1/2 items-center gap-1.5 rounded-full border border-black/5 bg-white px-2.5 py-1 font-semibold whitespace-nowrap text-stone-800 shadow-sm transition-opacity duration-200"
              style={{ left: sx, top: sy, fontSize: 11.5 + (c.size / maxSize) * 1.5, opacity: dim ? 0.45 : 1 }}>
              <span className="size-2 rounded-full" style={{ background: tintGroups ? c.color : NEUTRAL }} />
              {c.label}
              <span className="font-normal text-stone-400 tabular-nums">{c.size}</span>
            </div>
          )
        })}
        {showTitles && points.filter(isOn).map(p => {
          const q = pos.get(p.id)
          if (!q || p.id === selected) return null
          return (
            <div key={p.id} className="absolute max-w-40 -translate-x-1/2 truncate text-[10.5px] text-stone-600 [text-shadow:0_0_3px_#fff,0_0_3px_#fff]"
              style={{ left: q.x * xf.k + xf.x, top: q.y * xf.k + xf.y + DOT_PX + 2 }}>
              {p.title ?? '(untitled)'}
            </div>
          )
        })}
        {selected && pos.get(selected) && (
          <div className="absolute max-w-56 -translate-x-1/2 -translate-y-full truncate rounded-md bg-stone-900 px-2 py-0.5 text-[11px] font-medium text-white shadow"
            style={{ left: pos.get(selected)!.x * xf.k + xf.x, top: pos.get(selected)!.y * xf.k + xf.y - DOT_PX * 2 - 4 }}>
            {points.find(p => p.id === selected)?.title ?? '(untitled)'}
          </div>
        )}
      </div>

      <div className="absolute right-3 bottom-3 flex flex-col overflow-hidden rounded-lg border bg-card shadow-sm" onPointerDown={e => e.stopPropagation()}>
        <button type="button" aria-label="Zoom in" onClick={() => zoomBy(1.4)} className="grid size-8 cursor-pointer place-items-center hover:bg-muted"><Plus className="size-4" /></button>
        <button type="button" aria-label="Zoom out" onClick={() => zoomBy(1 / 1.4)} className="grid size-8 cursor-pointer place-items-center border-t hover:bg-muted"><Minus className="size-4" /></button>
        <button type="button" aria-label="Fit the whole map" onClick={() => { moved.current = false; fitTo(null, true) }} className="grid size-8 cursor-pointer place-items-center border-t hover:bg-muted"><Maximize2 className="size-4" /></button>
      </div>
    </div>
  )
}
