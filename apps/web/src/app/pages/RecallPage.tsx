import { Brain, Clock, Eye, Tag } from 'lucide-react'
import { useState, type FormEvent } from 'react'
import { useSearchParams } from 'react-router-dom'
import { useRecall } from '@/api/hooks'
import type { RecallWhy } from '@/api/types'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Skeleton } from '@/components/ui/skeleton'
import { ErrorNotice, PageHeader } from '../components/common'
import { ItemCard } from '../components/ItemCard'
import { useSession } from '../session'

const EXAMPLES = [
  'a black screen with a countdown, about 3 months ago',
  'red slide with big white text last summer',
  'that reel about docker in March',
  'screenshot with pricing cards',
]

const WHY_ICON = { meaning: Brain, visual: Eye, time: Clock, kind: Tag } as const
const WHY_LABEL = { meaning: 'Words', visual: 'Picture', time: 'Time', kind: 'Kind' } as const

const label = (t: string) => t.replace('colour_', '').replace(/_/g, ' ')

/** Recall (docs/18 section 5): describe what you remember (the look, roughly when, what kind) and get candidates. */
export function RecallPage() {
  const { team } = useSession()
  const [params, setParams] = useSearchParams()
  const q = params.get('q') ?? ''
  const recall = useRecall(team.id, q)
  const i = recall.data?.interpreted

  return (
    <div className="space-y-5">
      <PageHeader
        title="Recall"
        description="Remember only a feeling? Describe how it looked, roughly when you saw it, and what kind of thing it was."
      />
      <Form key={q} initial={q} onSubmit={v => setParams({ q: v })} />
      {!q && (
        <div className="flex flex-wrap gap-2">
          {EXAMPLES.map(e => (
            <button key={e} type="button" onClick={() => setParams({ q: e })}
              className="cursor-pointer rounded-full border border-border bg-card px-3 py-1.5 text-xs hover:bg-accent">{e}</button>
          ))}
        </div>
      )}
      <ErrorNotice error={recall.error} />
      {q && recall.isPending && <div className="grid gap-3 sm:grid-cols-2 xl:grid-cols-3">{Array.from({ length: 3 }, (_, k) => <Skeleton key={k} className="h-44 rounded-xl" />)}</div>}
      {i && (
        <p className="flex flex-wrap items-center gap-1.5 text-sm text-muted-foreground">
          Understood as:
          {i.visual.map(t => <Chip key={t} icon={Eye} text={label(t)} />)}
          {i.time && <Chip icon={Clock} text={i.time.phrase} />}
          {i.kinds.map(k => <Chip key={k} icon={Tag} text={k.replace('_', ' ')} />)}
          {i.query && <span>words “{i.query}”</span>}
          {!i.visual.length && !i.time && !i.kinds.length && <span>just your words</span>}
          {!i.visual_available && i.visual.length === 0 && <span className="text-xs">(picture matching needs the latest database update)</span>}
        </p>
      )}
      {recall.data && recall.data.results.length === 0 && (
        <p className="text-sm text-muted-foreground">Nothing close yet. Try fewer details, or a wider time such as “last year”.</p>
      )}
      <div className="grid gap-3 sm:grid-cols-2 xl:grid-cols-3">
        {recall.data?.results.map(r => (
          <div key={r.item.id} className="space-y-1.5">
            <ItemCard item={r.item} snippet={r.match.snippet} />
            <ul className="flex flex-wrap gap-1.5">
              {r.why.map((w, k) => <WhyChip key={k} why={w} />)}
            </ul>
          </div>
        ))}
      </div>
    </div>
  )
}

function Chip({ icon: Icon, text }: { icon: typeof Eye; text: string }) {
  return <span className="inline-flex items-center gap-1 rounded-full bg-muted px-2 py-0.5 text-xs text-foreground"><Icon className="size-3" />{text}</span>
}

function WhyChip({ why }: { why: RecallWhy }) {
  const Icon = WHY_ICON[why.kind]
  return (
    <li title={why.detail} className="inline-flex max-w-full items-center gap-1 rounded-full border border-border px-2 py-0.5 text-[11px] text-muted-foreground">
      <Icon className="size-3 shrink-0" /><span className="truncate">{WHY_LABEL[why.kind]}: {why.detail}</span>
    </li>
  )
}

function Form({ initial, onSubmit }: { initial: string; onSubmit: (q: string) => void }) {
  const [draft, setDraft] = useState(initial)
  function submit(e: FormEvent) {
    e.preventDefault()
    if (draft.trim()) onSubmit(draft.trim())
  }
  return (
    <form onSubmit={submit} className="flex gap-2">
      <Input value={draft} onChange={e => setDraft(e.target.value)} placeholder="Describe what you remember" aria-label="What do you remember?" maxLength={500} className="h-10" autoFocus />
      <Button type="submit" className="h-10" disabled={!draft.trim()}>Recall</Button>
    </form>
  )
}
