import { Hub, Stack } from '@lucasmarkes/hairline/react'
import { ArrowLeft, BookOpen, CalendarDays, Check, Eye, RotateCcw } from 'lucide-react'
import { useState } from 'react'
import { Link, useParams, useSearchParams } from 'react-router-dom'
import { useGrade, useItems, usePeople, useRecaps, useResurface, useReview, useTopic, useTopics } from '@/api/hooks'
import type { NumberedSource } from '@/api/types'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import { Skeleton } from '@/components/ui/skeleton'
import { TYPE_LABEL, timeAgo } from '@/lib/format'
import { cn } from '@/lib/utils'
import { ErrorNotice, PageHeader, TypeIcon } from '../components/common'
import { HairlineState } from '../components/HairlineState'
import { ItemCard } from '../components/ItemCard'
import { Markdown } from '../components/Markdown'
import { useSession } from '../session'

function Sources({ sources, active }: { sources: NumberedSource[]; active?: number | null }) {
  return (
    <ol className="grid gap-2 sm:grid-cols-2">
      {sources.map(s => (
        <li key={s.n} data-n={s.n}>
          <Link to={`/items/${s.item.id}`} className={cn('flex gap-2.5 rounded-lg border p-2.5 no-underline hover:bg-accent', active === s.n && 'border-nav-ink/60 bg-accent')}>
            <span className="grid size-5 shrink-0 place-items-center rounded-[5px] bg-nav-active text-[10.5px] font-semibold">{s.n}</span>
            <span className="min-w-0">
              <span className="flex items-center gap-1 text-[11px] text-muted-foreground"><TypeIcon type={s.item.type} className="size-3.5" />{TYPE_LABEL[s.item.type]}</span>
              <span className="block truncate text-sm font-medium">{s.item.title ?? s.item.url ?? 'Untitled'}</span>
            </span>
          </Link>
        </li>
      ))}
    </ol>
  )
}

/** Knowledge pages (docs/17 sections 4.5, 5.1): one living page per topic, written from saved items. */
export function TopicsPage() {
  const { team } = useSession()
  const q = useTopics(team.id)
  return (
    <div className="space-y-5">
      <PageHeader title="Topics" description="One page per topic, written by AI from everything saved about it, with sources. Updated as new items arrive." />
      <ErrorNotice error={q.error} />
      {q.isPending ? <Skeleton className="h-40 rounded-xl" /> : !q.data?.length ? (
        <HairlineState figure={Hub} label="Connected topics">
          Topic pages appear once a map group has 3 or more items and an AI model is chosen in <Link to="/settings">Settings</Link>.
        </HairlineState>
      ) : (
        <div className="grid gap-3 sm:grid-cols-2 xl:grid-cols-3">
          {q.data.map(t => (
            <Link key={t.id} to={`/topics/${t.id}`} className="no-underline">
              <Card className="h-full gap-2 p-4 transition-colors hover:border-nav-icon/30">
                <span className="flex items-center gap-2 text-xs text-muted-foreground"><BookOpen className="size-3.5" />{t.item_count} items · updated {timeAgo(t.updated_at)}</span>
                <h3 className="text-base font-semibold text-foreground">{t.title}</h3>
              </Card>
            </Link>
          ))}
        </div>
      )}
    </div>
  )
}

export function TopicPage() {
  const { id = '' } = useParams()
  const { team } = useSession()
  const q = useTopic(team.id, id)
  const [active, setActive] = useState<number | null>(null)
  return (
    <div className="mx-auto max-w-3xl space-y-5">
      <Link to="/topics" className="inline-flex items-center gap-1 text-sm text-muted-foreground no-underline hover:text-foreground"><ArrowLeft className="size-4" /> Topics</Link>
      <ErrorNotice error={q.error} />
      {q.isPending ? <Skeleton className="h-64 rounded-xl" /> : q.data && (
        <>
          <PageHeader title={q.data.title} description={`From ${q.data.item_count} saved items · updated ${timeAgo(q.data.updated_at)}`} />
          <Card><CardContent className="pt-5"><Markdown text={q.data.body} onCite={setActive} /></CardContent></Card>
          <section className="space-y-2"><h2 className="text-sm font-semibold">Sources</h2><Sources sources={q.data.sources} active={active} /></section>
        </>
      )}
    </div>
  )
}

export function RecapsPage() {
  const { team } = useSession()
  const [period, setPeriod] = useState<'day' | 'week'>('week')
  const q = useRecaps(team.id, period)
  return (
    <div className="mx-auto max-w-3xl space-y-5">
      <PageHeader title="Recaps" description="The main ideas from what was saved, written by AI each day and each week."
        actions={
          <div className="flex gap-1 rounded-[10px] bg-muted p-1" role="group" aria-label="Period">
            {(['week', 'day'] as const).map(p => (
              <button key={p} type="button" aria-pressed={period === p} onClick={() => setPeriod(p)}
                className={cn('h-7 cursor-pointer rounded-[8px] px-3 text-xs capitalize', period === p ? 'bg-card font-medium shadow-sm' : 'text-muted-foreground')}>
                {p === 'week' ? 'Weekly' : 'Daily'}
              </button>
            ))}
          </div>
        } />
      <ErrorNotice error={q.error} />
      {q.isPending ? <Skeleton className="h-48 rounded-xl" /> : !q.data?.length ? (
        <HairlineState figure={Stack} label="A stack of notes">No recaps yet. They are written after a day or week with saves, when an AI model is chosen in Settings.</HairlineState>
      ) : q.data.map(r => (
        <Card key={r.id}>
          <CardHeader>
            <CardTitle className="flex items-center gap-2"><CalendarDays className="size-4" />
              {period === 'week' ? `Week of ${new Date(r.period_start).toLocaleDateString()}` : new Date(r.period_start).toLocaleDateString(undefined, { weekday: 'long', day: 'numeric', month: 'long' })}
            </CardTitle>
          </CardHeader>
          <CardContent className="space-y-4">
            <Markdown text={r.body} />
            <details><summary className="cursor-pointer text-xs text-muted-foreground">{r.sources.length} sources</summary><div className="mt-2"><Sources sources={r.sources} /></div></details>
          </CardContent>
        </Card>
      ))}
    </div>
  )
}

/** Spaced review (docs/17 section 5.3): short questions from your saved items, on a schedule. */
export function ReviewPage() {
  const { team } = useSession()
  const q = useReview(team.id)
  const grade = useGrade(team.id)
  const [shown, setShown] = useState(false)
  const card = q.data?.cards[0]
  return (
    <div className="mx-auto max-w-2xl space-y-5">
      <PageHeader title="Review" description={q.data ? `${q.data.due} due · ${q.data.total} cards from your saved items` : 'Questions from what you saved, so you remember it.'} />
      <ErrorNotice error={q.error ?? grade.error} />
      {q.isPending ? <Skeleton className="h-48 rounded-xl" /> : !card ? (
        <HairlineState figure={Stack} label="Nothing due">
          {q.data?.total ? 'All done for now. Come back later.' : 'Review cards are made from items with a summary (needs an AI model in Settings).'}
        </HairlineState>
      ) : (
        <Card>
          <CardContent className="space-y-4 pt-6">
            {card.item && <Link to={`/items/${card.item.id}`} className="flex items-center gap-1.5 text-xs text-muted-foreground"><TypeIcon type={card.item.type} className="size-3.5" />{card.item.title ?? 'Saved item'}</Link>}
            <p className="text-lg font-medium">{card.question}</p>
            {shown ? (
              <>
                <p className="rounded-lg bg-muted p-3 text-sm">{card.answer}</p>
                <div className="grid grid-cols-4 gap-2">
                  {(['again', 'hard', 'good', 'easy'] as const).map(g => (
                    <Button key={g} variant={g === 'good' ? 'default' : 'outline'} disabled={grade.isPending} className="capitalize"
                      onClick={() => grade.mutate({ id: card.id, grade: g }, { onSuccess: () => setShown(false) })}>
                      {g === 'again' ? <RotateCcw /> : g === 'good' ? <Check /> : null}{g}
                    </Button>
                  ))}
                </div>
              </>
            ) : (
              <Button onClick={() => setShown(true)} className="w-full"><Eye /> Show answer</Button>
            )}
          </CardContent>
        </Card>
      )}
    </div>
  )
}

/** Things to look at again, shown on the Library page (docs/17 section 5.2). */
export function ResurfaceStrip() {
  const { team } = useSession()
  const q = useResurface(team.id)
  const groups = q.data ? ([
    ['On this day', q.data.on_this_day],
    ['Saved but never opened', q.data.never_opened],
    ['Rediscover', q.data.rediscover],
  ] as const).filter(([, l]) => l.length) : []
  if (!groups.length) return null
  const [label, list] = groups[0]
  return (
    <section className="space-y-2" aria-label={label}>
      <div className="flex items-baseline gap-3">
        <h2 className="text-sm font-semibold">{label}</h2>
        {groups.slice(1).map(([l]) => <span key={l} className="text-xs text-muted-foreground">{l}</span>)}
      </div>
      <div className="grid gap-3 sm:grid-cols-2 xl:grid-cols-3">{list.slice(0, 3).map(i => <ItemCard key={i.id} item={i} />)}</div>
    </section>
  )
}

/** Creators and teammates (docs/17 section 4.4). */
export function PeoplePage() {
  const { team } = useSession()
  const [params, setParams] = useSearchParams()
  const creator = params.get('creator') ?? ''
  const saver = params.get('saved_by') ?? ''
  const people = usePeople(team.id)
  const items = useItems(team.id, { types: [], status: null, creator: creator || undefined, saved_by: saver || undefined }, !!(creator || saver))
  const list = items.data?.pages.flatMap(p => p.items) ?? []
  return (
    <div className="space-y-5">
      <PageHeader title="People" description="Everything from one creator, or everything one teammate saved." />
      <ErrorNotice error={people.error ?? items.error} />
      <div className="grid gap-4 lg:grid-cols-[280px_1fr]">
        <div className="space-y-4">
          <Card>
            <CardHeader><CardTitle>Teammates</CardTitle></CardHeader>
            <CardContent className="space-y-0.5">
              {people.data?.savers.map(s => (
                <button key={s.user_id} type="button" onClick={() => setParams({ saved_by: s.user_id })}
                  className={cn('flex w-full cursor-pointer items-center justify-between rounded-lg px-2 py-1.5 text-sm hover:bg-muted', saver === s.user_id && 'bg-muted font-medium')}>
                  <span className="truncate">{s.display_name ?? s.user_id}</span><span className="text-xs text-muted-foreground">{s.count}</span>
                </button>
              ))}
            </CardContent>
          </Card>
          <Card>
            <CardHeader><CardTitle>Creators</CardTitle></CardHeader>
            <CardContent className="max-h-[50vh] space-y-0.5 overflow-y-auto">
              {people.data?.creators.length === 0 && <p className="text-xs text-muted-foreground">Creators of saved reels and articles appear here.</p>}
              {people.data?.creators.map(c => (
                <button key={c.creator} type="button" onClick={() => setParams({ creator: c.handle ?? c.creator })}
                  className={cn('flex w-full cursor-pointer items-center justify-between rounded-lg px-2 py-1.5 text-left text-sm hover:bg-muted', creator === (c.handle ?? c.creator) && 'bg-muted font-medium')}>
                  <span className="min-w-0 truncate">{c.creator}{c.handle && <span className="text-muted-foreground"> @{c.handle}</span>}</span>
                  <span className="text-xs text-muted-foreground">{c.count}</span>
                </button>
              ))}
            </CardContent>
          </Card>
        </div>
        <div>
          {!creator && !saver ? <p className="text-sm text-muted-foreground">Pick a person.</p> : (
            <div className="grid gap-3 sm:grid-cols-2 xl:grid-cols-3">{list.map(i => <ItemCard key={i.id} item={i} />)}</div>
          )}
        </div>
      </div>
    </div>
  )
}
