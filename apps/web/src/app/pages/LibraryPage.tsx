import { TYPE_LABEL } from '@/lib/format'
import { Loader2 } from 'lucide-react'
import { useState } from 'react'
import { Link, useSearchParams } from 'react-router-dom'
import { useItems } from '@/api/hooks'
import { ITEM_TYPES, type ItemType } from '@/api/types'
import { Button } from '@/components/ui/button'
import { Skeleton } from '@/components/ui/skeleton'
import { cn } from '@/lib/utils'
import { Drawer } from '@lucasmarkes/hairline/react'
import { ErrorNotice, PageHeader } from '../components/common'
import { HairlineState } from '../components/HairlineState'
import { ItemCard } from '../components/ItemCard'
import { GetStarted } from '../components/GetStarted'
import { ResurfaceStrip } from './KnowledgePages'
import { useSession } from '../session'

const STATUSES = [
  { value: null, label: 'All' },
  { value: 'ready', label: 'Ready' },
  { value: 'processing', label: 'Processing' },
  { value: 'failed', label: 'Failed' },
] as const

function Chip({ active, onClick, children }: { active: boolean; onClick: () => void; children: string }) {
  return (
    <button
      type="button"
      aria-pressed={active}
      onClick={onClick}
      className={cn(
        'h-8 cursor-pointer rounded-full border px-3 text-xs transition-colors',
        active ? 'border-nav-ink bg-nav-ink text-white' : 'border-border bg-card text-foreground hover:bg-accent',
      )}
    >
      {children}
    </button>
  )
}

export function LibraryPage() {
  const { team } = useSession()
  const [types, setTypes] = useState<ItemType[]>([])
  const [status, setStatus] = useState<string | null>(null)
  const [params, setParams] = useSearchParams()
  const tag = params.get('tag') ?? undefined
  const q = useItems(team.id, { types, status, tag })
  const items = q.data?.pages.flatMap(p => p.items) ?? []

  const toggleType = (t: ItemType) => setTypes(ts => (ts.includes(t) ? ts.filter(x => x !== t) : [...ts, t]))

  return (
    <div className="space-y-5">
      <PageHeader
        title="Library"
        description={`Everything ${team.name} has saved, newest first.`}
        actions={
          <Button asChild size="sm">
            <Link to="/save" className="no-underline">Save something</Link>
          </Button>
        }
      />

      <div className="flex flex-wrap items-center gap-2">
        {STATUSES.map(s => (
          <Chip key={s.label} active={status === s.value} onClick={() => setStatus(s.value)}>
            {s.label}
          </Chip>
        ))}
        <span className="mx-1 h-5 w-px bg-border" aria-hidden />
        {ITEM_TYPES.map(t => (
          <Chip key={t} active={types.includes(t)} onClick={() => toggleType(t)}>
            {TYPE_LABEL[t]}
          </Chip>
        ))}
      </div>

      {tag && (
        <p className="text-sm">Tagged <b>#{tag}</b> · <button type="button" className="cursor-pointer underline" onClick={() => setParams({})}>show all</button></p>
      )}
      {!tag && !types.length && !status && !q.isPending && <GetStarted itemCount={items.length} />}
      {!tag && !types.length && !status && <ResurfaceStrip />}

      <ErrorNotice error={q.error} />

      {q.isPending ? (
        <div className="grid gap-3 sm:grid-cols-2 xl:grid-cols-3">
          {Array.from({ length: 6 }, (_, i) => (
            <Skeleton key={i} className="h-36 rounded-xl" />
          ))}
        </div>
      ) : items.length === 0 ? (
        <HairlineState figure={Drawer} label="An empty drawer">
          {types.length || status || tag ? (
            'Nothing matches these filters.'
          ) : (
            <>
              Nothing saved yet. <Link to="/save">Save a link or a note</Link> and it appears here once it is processed.
            </>
          )}
        </HairlineState>
      ) : (
        <div className="grid gap-3 sm:grid-cols-2 xl:grid-cols-3">
          {items.map(item => (
            <ItemCard key={item.id} item={item} />
          ))}
        </div>
      )}

      {q.hasNextPage && (
        <div className="flex justify-center">
          <Button variant="outline" onClick={() => q.fetchNextPage()} disabled={q.isFetchingNextPage}>
            {q.isFetchingNextPage && <Loader2 className="animate-spin" />} Load more
          </Button>
        </div>
      )}
    </div>
  )
}
