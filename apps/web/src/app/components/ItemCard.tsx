import { TYPE_LABEL, formatOccurred, timeAgo } from '@/lib/format'
import { Link } from 'react-router-dom'
import type { ItemSummary } from '@/api/types'
import { Card } from '@/components/ui/card'
import { StatusBadge, TypeIcon } from './common'

/** One saved item in the library grid or search results. */
export function ItemCard({ item, snippet }: { item: ItemSummary; snippet?: string }) {
  const title = item.title ?? item.url ?? 'Text note'
  return (
    <Link to={`/items/${item.id}`} className="group block rounded-xl no-underline outline-none">
      <Card className="h-full gap-3 p-4 transition-colors group-hover:border-nav-icon/30 group-focus-visible:ring-2 group-focus-visible:ring-ring/40">
        <div className="flex items-center gap-2 text-xs text-muted-foreground">
          <span className="grid size-7 shrink-0 place-items-center rounded-lg bg-muted text-nav-icon">
            <TypeIcon type={item.type} className="size-4" />
          </span>
          <span className="truncate">
            {TYPE_LABEL[item.type]}
            {item.source_domain && ` · ${item.source_domain}`}
          </span>
          <span className="ml-auto shrink-0">
            <StatusBadge status={item.status} extraction={item.extraction_status} />
          </span>
        </div>
        {item.thumbnail_url && (
          <img src={item.thumbnail_url} alt="" loading="lazy" className="aspect-video w-full rounded-lg border border-border object-cover" />
        )}
        <h3 className="line-clamp-2 text-sm font-semibold text-foreground">{title}</h3>
        {snippet && <p className="line-clamp-3 text-sm text-muted-foreground">{snippet}</p>}
        <div className="mt-auto flex flex-wrap items-center gap-1.5 text-xs text-muted-foreground">
          <span>
            {item.saved_by.display_name} · {timeAgo(item.created_at)}
          </span>
          {Math.abs(new Date(item.occurred_at).getTime() - new Date(item.created_at).getTime()) > 36e5 && (
            <span className="rounded-full bg-muted px-2 py-0.5" title="When it was seen, not when it was saved">
              seen {item.occurred_precision === 'estimated' ? 'about ' : ''}{formatOccurred(item.occurred_at, item.occurred_precision)}
            </span>
          )}
          {item.tags.slice(0, 3).map(t => (
            <span key={t} className="rounded-full border border-border px-2 py-0.5">
              #{t}
            </span>
          ))}
        </div>
      </Card>
    </Link>
  )
}