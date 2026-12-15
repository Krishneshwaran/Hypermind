import { ChevronLeft, ChevronRight, Clock, Loader2, Search } from 'lucide-react'
import { useMemo, useState } from 'react'
import { LOCAL_TZ, useTimeNear, useTimeline, useTimelineDay } from '@/api/hooks'
import type { Granularity, ItemType } from '@/api/types'
import { Button } from '@/components/ui/button'
import { Card, CardContent } from '@/components/ui/card'
import { Skeleton } from '@/components/ui/skeleton'
import { TYPE_LABEL, offsetLabel } from '@/lib/format'
import { cn } from '@/lib/utils'
import { ErrorNotice, PageHeader } from '../components/common'
import { ItemCard } from '../components/ItemCard'
import { useSession } from '../session'

const DAY = 86_400_000
const WEEKS = 26

const pad = (n: number) => String(n).padStart(2, '0')
function localDay(d: Date) {
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`
}
/** Value for `<input type="datetime-local">`: local wall clock, minute precision. */
function localMinute(d: Date) {
  return `${localDay(d)}T${pad(d.getHours())}:${pad(d.getMinutes())}`
}

const JUMPS: { label: string; back: (d: Date) => void }[] = [
  { label: 'Yesterday', back: d => d.setDate(d.getDate() - 1) },
  { label: 'A week ago', back: d => d.setDate(d.getDate() - 7) },
  { label: 'A month ago', back: d => d.setMonth(d.getMonth() - 1) },
  { label: 'A year ago', back: d => d.setFullYear(d.getFullYear() - 1) },
]

/** Time travel (docs/18 section 4): jump to a moment, see the nearest memories, zoom out and read any day. */
export function TimelinePage() {
  const { team } = useSession()
  const [moment, setMoment] = useState(() => localMinute(new Date()))
  const [asked, setAsked] = useState<string | null>(null)
  const near = useTimeNear(team.id, asked)
  const [day, setDay] = useState(() => localDay(new Date()))

  return (
    <div className="space-y-6">
      <PageHeader
        title="Time travel"
        description="Go to any date and time and see what you were seeing, or the closest thing to it."
      />

      <Card>
        <CardContent className="space-y-4 pt-5">
          <form
            className="flex flex-wrap items-end gap-3"
            onSubmit={e => {
              e.preventDefault()
              if (moment) setAsked(moment)
            }}
          >
            <label className="space-y-1 text-sm">
              <span className="block text-xs text-muted-foreground">Date and time ({LOCAL_TZ})</span>
              <input
                type="datetime-local"
                value={moment}
                max={localMinute(new Date())}
                onChange={e => setMoment(e.target.value)}
                className="h-9 rounded-md border border-border bg-background px-3 text-sm"
                required
              />
            </label>
            <Button type="submit" size="sm"><Search /> Go</Button>
            <span className="flex flex-wrap gap-1.5">
              {JUMPS.map(j => (
                <Button
                  key={j.label}
                  type="button"
                  variant="outline"
                  size="sm"
                  onClick={() => {
                    const d = new Date()
                    j.back(d)
                    const v = localMinute(d)
                    setMoment(v)
                    setAsked(v)
                  }}
                >
                  {j.label}
                </Button>
              ))}
            </span>
          </form>
          {asked && <NearPanel near={near} asked={asked} onOpenDay={d => { setDay(d); document.getElementById('day-view')?.scrollIntoView({ behavior: 'smooth' }) }} />}
        </CardContent>
      </Card>

      <Calendar selected={day} onSelect={setDay} />
      <div id="day-view"><DayPanel date={day} onDate={setDay} /></div>
    </div>
  )
}

function NearPanel({ near, asked, onOpenDay }: { near: ReturnType<typeof useTimeNear>; asked: string; onOpenDay: (d: string) => void }) {
  if (near.isPending) return <Skeleton className="h-24 rounded-lg" />
  if (near.error) return <ErrorNotice error={near.error} />
  const r = near.data
  const when = new Date(asked).toLocaleString(undefined, { dateStyle: 'full', timeStyle: 'short' })
  if (!r || r.items.length === 0)
    return <p className="text-sm text-muted-foreground">Nothing saved yet, so there is nothing near {when}.</p>
  const first = r.items[0]
  return (
    <div className="space-y-3">
      <p className="text-sm">
        <span className="font-medium">{when}.</span>{' '}
        {r.exact_count > 0 ? (
          <span className="text-muted-foreground">{r.exact_count} {r.exact_count === 1 ? 'memory' : 'memories'} within 30 minutes.</span>
        ) : (
          <span className="text-muted-foreground">
            Nothing at that exact time. The closest is <b className="text-foreground">{offsetLabel(first.offset_seconds)}</b>
            {r.window === '30m' || r.window === '3h' || r.window === '1d' ? ', the same day or so' : ''}.
          </span>
        )}{' '}
        <button type="button" className="text-xs underline underline-offset-2" onClick={() => onOpenDay(asked.slice(0, 10))}>
          Open that day
        </button>
      </p>
      <div className="grid gap-3 sm:grid-cols-2 xl:grid-cols-3">
        {r.items.map(n => (
          <div key={n.item.id} className="space-y-1.5">
            <span className={cn('inline-flex items-center gap-1 rounded-full px-2 py-0.5 text-xs',
              n.relation === 'at' ? 'bg-nav-ink text-white' : 'bg-muted text-muted-foreground')}>
              <Clock className="size-3" /> {offsetLabel(n.offset_seconds)}
            </span>
            <ItemCard item={n.item} />
          </div>
        ))}
      </div>
    </div>
  )
}

/** Zoomable calendar: weeks of days, months of years, or years. Click a cell to read that day. */
function Calendar({ selected, onSelect }: { selected: string; onSelect: (d: string) => void }) {
  const { team } = useSession()
  const [gran, setGran] = useState<Granularity>('day')
  const [offset, setOffset] = useState(0) // days view: half-years back
  const end = useMemo(() => {
    const d = new Date()
    d.setHours(0, 0, 0, 0)
    return new Date(d.getTime() + DAY - offset * WEEKS * 7 * DAY)
  }, [offset])
  const start = useMemo(() => {
    if (gran === 'day') {
      const s = new Date(end.getTime() - WEEKS * 7 * DAY)
      s.setDate(s.getDate() - s.getDay()) // weeks start on Sunday
      return s
    }
    // month / year views cover the last 10 years of months, or 40 years of years, ending today
    return new Date(new Date().getFullYear() - (gran === 'month' ? 9 : 39), 0, 1)
  }, [end, gran])
  const until = gran === 'day' ? end : new Date(Date.now() + DAY)
  const q = useTimeline(team.id, start.toISOString(), until.toISOString(), gran)
  const counts = useMemo(() => new Map((q.data ?? []).map(d => [d.date, d])), [q.data])
  const max = Math.max(1, ...(q.data ?? []).map(d => d.count))
  const total = (q.data ?? []).reduce((a, d) => a + d.count, 0)
  const shade = (n: number) => (n ? { background: `rgba(28,28,28,${0.2 + 0.8 * (n / max)})` } : undefined)

  const weeks: Date[][] = []
  for (let w = 0; w < WEEKS + 1; w++) weeks.push(Array.from({ length: 7 }, (_, i) => new Date(start.getTime() + (w * 7 + i) * DAY)))
  const monthNames = weeks.map((w, i) => (i === 0 || w[0].getMonth() !== weeks[i - 1][0].getMonth() ? w[0].toLocaleString(undefined, { month: 'short' }) : ''))
  const years = Array.from({ length: gran === 'month' ? 10 : 40 }, (_, i) => start.getFullYear() + i)

  return (
    <Card>
      <CardContent className="space-y-3 pt-5">
        <div className="flex flex-wrap items-center justify-between gap-2 text-sm">
          <span className="text-muted-foreground">{q.data ? `${total} memories in this view` : ' '}</span>
          <span className="flex items-center gap-1">
            {(['day', 'month', 'year'] as Granularity[]).map(g => (
              <Button key={g} variant={gran === g ? 'default' : 'ghost'} size="sm" onClick={() => setGran(g)}>
                {g === 'day' ? 'Days' : g === 'month' ? 'Months' : 'Years'}
              </Button>
            ))}
            {gran === 'day' && (
              <>
                <Button variant="ghost" size="sm" onClick={() => setOffset(o => o + 1)} aria-label="Earlier"><ChevronLeft /></Button>
                <Button variant="ghost" size="sm" onClick={() => setOffset(o => Math.max(0, o - 1))} disabled={offset === 0} aria-label="Later"><ChevronRight /></Button>
              </>
            )}
          </span>
        </div>
        <ErrorNotice error={q.error} />
        {q.isPending ? <Skeleton className="h-32 rounded-lg" /> : gran === 'day' ? (
          <div className="overflow-x-auto">
            <div className="inline-flex flex-col gap-[6px]">
              <div className="flex gap-[6px] pl-8 text-[10px] text-muted-foreground">
                {monthNames.map((m, i) => <span key={i} className="w-[18px] overflow-visible whitespace-nowrap">{m}</span>)}
              </div>
              {[0, 1, 2, 3, 4, 5, 6].map(dow => (
                <div key={dow} className="flex items-center gap-[6px]">
                  <span className="w-7 shrink-0 text-[10px] text-muted-foreground">{dow % 2 ? new Date(2026, 0, 4 + dow).toLocaleString(undefined, { weekday: 'short' }) : ''}</span>
                  {weeks.map((w, i) => {
                    const d = w[dow]
                    const key = localDay(d)
                    const n = counts.get(key)?.count ?? 0
                    const future = d.getTime() >= end.getTime()
                    return (
                      <button key={i} type="button" disabled={future} onClick={() => onSelect(key)}
                        title={`${d.toLocaleDateString()}: ${n}`} aria-label={`${d.toDateString()}, ${n} memories`}
                        className={cn('size-[18px] rounded-[4px] transition-transform enabled:cursor-pointer enabled:hover:scale-125',
                          future ? 'opacity-0' : n === 0 ? 'bg-muted' : '', key === selected && 'ring-2 ring-nav-ink ring-offset-1')}
                        style={shade(n)} />
                    )
                  })}
                </div>
              ))}
            </div>
          </div>
        ) : gran === 'month' ? (
          <div className="overflow-x-auto">
            <div className="inline-grid grid-cols-[3rem_repeat(12,2.25rem)] gap-1 text-[11px]">
              <span />
              {Array.from({ length: 12 }, (_, m) => <span key={m} className="text-center text-muted-foreground">{new Date(2026, m, 1).toLocaleString(undefined, { month: 'short' })}</span>)}
              {years.map(y => (
                <div key={y} className="contents">
                  <span className="self-center text-muted-foreground">{y}</span>
                  {Array.from({ length: 12 }, (_, m) => {
                    const key = `${y}-${pad(m + 1)}-01`
                    const n = counts.get(key)?.count ?? 0
                    return (
                      <button key={m} type="button" title={`${key.slice(0, 7)}: ${n}`}
                        onClick={() => { onSelect(key) }}
                        className={cn('h-7 rounded-[4px] text-[10px] transition-transform hover:scale-105', n === 0 ? 'bg-muted' : 'text-white')}
                        style={shade(n)}>{n || ''}</button>
                    )
                  })}
                </div>
              ))}
            </div>
          </div>
        ) : (
          <div className="flex flex-wrap gap-2">
            {years.filter(y => counts.has(`${y}-01-01`)).length === 0 && <p className="text-sm text-muted-foreground">Nothing in this range yet.</p>}
            {years.map(y => {
              const n = counts.get(`${y}-01-01`)?.count ?? 0
              if (!n) return null
              return (
                <button key={y} type="button" onClick={() => onSelect(`${y}-01-01`)}
                  className="rounded-lg px-4 py-3 text-left text-white transition-transform hover:scale-105" style={shade(n)}>
                  <span className="block text-lg font-semibold">{y}</span>
                  <span className="text-xs opacity-90">{n} memories</span>
                </button>
              )
            })}
          </div>
        )}
      </CardContent>
    </Card>
  )
}

/** One local day, grouped by hour, with previous / next day that has memories. */
function DayPanel({ date, onDate }: { date: string; onDate: (d: string) => void }) {
  const { team } = useSession()
  const q = useTimelineDay(team.id, date)
  const d = q.data
  const heading = new Date(`${date}T12:00:00`).toLocaleDateString(undefined, { weekday: 'long', day: 'numeric', month: 'long', year: 'numeric' })
  return (
    <section className="space-y-3">
      <div className="flex flex-wrap items-center gap-2">
        <h2 className="text-base font-semibold">{heading}</h2>
        <span className="ml-auto flex gap-1">
          <Button variant="outline" size="sm" disabled={!d?.previous_day} onClick={() => d?.previous_day && onDate(d.previous_day)}>
            <ChevronLeft /> {d?.previous_day ? new Date(`${d.previous_day}T12:00:00`).toLocaleDateString(undefined, { day: 'numeric', month: 'short', year: 'numeric' }) : 'Earlier'}
          </Button>
          <Button variant="outline" size="sm" disabled={!d?.next_day} onClick={() => d?.next_day && onDate(d.next_day)}>
            {d?.next_day ? new Date(`${d.next_day}T12:00:00`).toLocaleDateString(undefined, { day: 'numeric', month: 'short', year: 'numeric' }) : 'Later'} <ChevronRight />
          </Button>
        </span>
      </div>
      <ErrorNotice error={q.error} />
      {q.isPending ? <Loader2 className="size-5 animate-spin text-muted-foreground" /> : !d || d.total === 0 ? (
        <p className="text-sm text-muted-foreground">Nothing was seen on this day. Use the arrows to jump to the nearest day that has something.</p>
      ) : (
        <div className="space-y-4">
          {d.hours.map(h => (
            <div key={h.hour} className="grid gap-2 sm:grid-cols-[4rem_1fr]">
              <span className="pt-1 text-sm font-medium text-muted-foreground">{pad(h.hour)}:00</span>
              <div className="grid gap-3 sm:grid-cols-2 xl:grid-cols-3">{h.items.map(i => <ItemCard key={i.id} item={i} />)}</div>
            </div>
          ))}
          <p className="text-xs text-muted-foreground">
            {d.total} memories · {Array.from(new Set(d.hours.flatMap(h => h.items.map(i => TYPE_LABEL[i.type as ItemType] ?? i.type)))).join(' · ')}
          </p>
        </div>
      )}
    </section>
  )
}
