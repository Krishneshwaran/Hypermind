import { ChevronLeft, ChevronRight, Loader2 } from 'lucide-react'
import { useMemo, useState } from 'react'
import { useItems, useTimeline } from '@/api/hooks'
import { Button } from '@/components/ui/button'
import { Card, CardContent } from '@/components/ui/card'
import { Skeleton } from '@/components/ui/skeleton'
import { TYPE_LABEL } from '@/lib/format'
import { cn } from '@/lib/utils'
import type { ItemType } from '@/api/types'
import { ErrorNotice, PageHeader } from '../components/common'
import { ItemCard } from '../components/ItemCard'
import { useSession } from '../session'

const DAY = 86_400_000
const WEEKS = 26

function localDay(d: Date) {
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`
}

/** "My day": a calendar of saves (half a year) and the items of the chosen day (docs/17 section 4.1). */
export function TimelinePage() {
  const { team } = useSession()
  const [offset, setOffset] = useState(0) // in half-years back
  const end = useMemo(() => {
    const d = new Date()
    d.setHours(0, 0, 0, 0)
    return new Date(d.getTime() + DAY - offset * WEEKS * 7 * DAY)
  }, [offset])
  const start = useMemo(() => {
    const s = new Date(end.getTime() - WEEKS * 7 * DAY)
    s.setDate(s.getDate() - s.getDay()) // weeks start on Sunday
    return s
  }, [end])
  const q = useTimeline(team.id, start.toISOString(), end.toISOString())
  const counts = useMemo(() => new Map((q.data ?? []).map(d => [d.date, d])), [q.data])
  const [day, setDay] = useState(() => localDay(new Date()))
  const max = Math.max(1, ...(q.data ?? []).map(d => d.count))

  const dayStart = new Date(`${day}T00:00:00`)
  const items = useItems(team.id, { types: [], status: null, since: dayStart.toISOString(), until: new Date(dayStart.getTime() + DAY).toISOString() })
  const list = items.data?.pages.flatMap(p => p.items) ?? []

  const weeks: Date[][] = []
  for (let w = 0; w < WEEKS + 1; w++)
    weeks.push(Array.from({ length: 7 }, (_, i) => new Date(start.getTime() + (w * 7 + i) * DAY)))
  const months = weeks.map((w, i) => (i === 0 || w[0].getMonth() !== weeks[i - 1][0].getMonth() ? w[0].toLocaleString(undefined, { month: 'short' }) : ''))
  const total = (q.data ?? []).reduce((a, d) => a + d.count, 0)
  const selected = counts.get(day)

  return (
    <div className="space-y-5">
      <PageHeader title="Timeline" description="Everything you saved, day by day. Pick a day to see what you saw." />
      <Card>
        <CardContent className="space-y-3 pt-5">
          <div className="flex items-center justify-between text-sm">
            <span className="text-muted-foreground">{total} saves between {start.toLocaleDateString()} and {new Date(end.getTime() - DAY).toLocaleDateString()}</span>
            <span className="flex gap-1">
              <Button variant="ghost" size="sm" onClick={() => setOffset(o => o + 1)} aria-label="Earlier"><ChevronLeft /></Button>
              <Button variant="ghost" size="sm" onClick={() => setOffset(o => Math.max(0, o - 1))} disabled={offset === 0} aria-label="Later"><ChevronRight /></Button>
            </span>
          </div>
          <ErrorNotice error={q.error} />
          {q.isPending ? <Skeleton className="h-32 rounded-lg" /> : (
            <div className="overflow-x-auto">
              <div className="inline-flex flex-col gap-1">
                <div className="flex gap-[3px] pl-8 text-[10px] text-muted-foreground">
                  {months.map((m, i) => <span key={i} className="w-[14px] overflow-visible whitespace-nowrap">{m}</span>)}
                </div>
                {[0, 1, 2, 3, 4, 5, 6].map(dow => (
                  <div key={dow} className="flex items-center gap-[3px]">
                    <span className="w-7 text-[10px] text-muted-foreground">{dow % 2 ? new Date(2026, 0, 4 + dow).toLocaleString(undefined, { weekday: 'short' }) : ''}</span>
                    {weeks.map((w, i) => {
                      const d = w[dow]
                      const key = localDay(d)
                      const n = counts.get(key)?.count ?? 0
                      const future = d.getTime() >= end.getTime()
                      return (
                        <button key={i} type="button" disabled={future} onClick={() => setDay(key)}
                          title={`${d.toLocaleDateString()}: ${n} saved`} aria-label={`${d.toDateString()}, ${n} saved`}
                          className={cn('size-[14px] rounded-[3px] transition-transform enabled:cursor-pointer enabled:hover:scale-125',
                            future ? 'opacity-0' : n === 0 ? 'bg-muted' : '', key === day && 'ring-2 ring-nav-ink ring-offset-1')}
                          style={n ? { background: `rgba(28,28,28,${0.2 + 0.8 * (n / max)})` } : undefined} />
                      )
                    })}
                  </div>
                ))}
              </div>
            </div>
          )}
        </CardContent>
      </Card>

      <section className="space-y-3">
        <div className="flex flex-wrap items-baseline gap-2">
          <h2 className="text-base font-semibold">{dayStart.toLocaleDateString(undefined, { weekday: 'long', day: 'numeric', month: 'long', year: 'numeric' })}</h2>
          {selected && (
            <span className="text-xs text-muted-foreground">
              {Object.entries(selected.types).map(([t, n]) => `${n} ${TYPE_LABEL[t as ItemType] ?? t}`).join(' · ')}
            </span>
          )}
        </div>
        <ErrorNotice error={items.error} />
        {items.isPending ? <Loader2 className="size-5 animate-spin text-muted-foreground" /> : list.length === 0 ? (
          <p className="text-sm text-muted-foreground">Nothing saved on this day.</p>
        ) : (
          <div className="grid gap-3 sm:grid-cols-2 xl:grid-cols-3">{list.map(i => <ItemCard key={i.id} item={i} />)}</div>
        )}
      </section>
    </div>
  )
}
