import { TYPE_LABEL, clock, timeAgo } from '@/lib/format'
import { ArrowLeft, ExternalLink } from 'lucide-react'
import { Link, useParams } from 'react-router-dom'
import { useItem } from '@/api/hooks'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import { Skeleton } from '@/components/ui/skeleton'
import { ErrorNotice, StatusBadge, TypeIcon } from '../components/common'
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
}

/** Item detail (docs/09-web-app.md): status, source and the extracted passages. */
export function ItemPage() {
  const { id = '' } = useParams()
  const { team } = useSession()
  const q = useItem(team.id, id)
  const item = q.data

  return (
    <div className="mx-auto max-w-3xl space-y-5">
      <Link to="/" className="inline-flex items-center gap-1 text-sm text-muted-foreground no-underline hover:text-foreground">
        <ArrowLeft className="size-4" /> Library
      </Link>
      <ErrorNotice error={q.error} />
      {q.isPending ? (
        <Skeleton className="h-64 rounded-xl" />
      ) : (
        item && (
          <>
            <Card>
              <CardContent className="space-y-3 pt-5">
                <div className="flex flex-wrap items-center gap-2 text-xs text-muted-foreground">
                  <span className="grid size-7 place-items-center rounded-lg bg-muted text-nav-icon">
                    <TypeIcon type={item.type} className="size-4" />
                  </span>
                  {TYPE_LABEL[item.type]}
                  {item.source_domain && ` · ${item.source_domain}`}
                  <StatusBadge status={item.status} extraction={item.extraction_status} />
                </div>
                <h1 className="text-xl font-semibold">{item.title ?? item.url ?? 'Text note'}</h1>
                {item.url && (
                  <a href={item.url} target="_blank" rel="noreferrer noopener" className="inline-flex max-w-full items-center gap-1 text-sm break-all text-muted-foreground underline">
                    {item.url} <ExternalLink className="size-3.5 shrink-0" />
                  </a>
                )}
                <p className="text-sm text-muted-foreground">
                  Saved by {item.saved_by.display_name} · {timeAgo(item.created_at)}
                  {item.author && ` · by ${item.author}`}
                </p>
                {item.note && <p className="rounded-lg bg-muted p-3 text-sm">{item.note}</p>}
                {item.error && <p className="text-sm text-destructive">{item.error}</p>}
                {item.tags.length > 0 && (
                  <div className="flex flex-wrap gap-1.5">
                    {item.tags.map(t => (
                      <span key={t} className="rounded-full border border-border px-2 py-0.5 text-xs">#{t}</span>
                    ))}
                  </div>
                )}
              </CardContent>
            </Card>

            {item.images.length > 0 && (
              <Card>
                <CardHeader>
                  <CardTitle>Frames</CardTitle>
                  <span className="text-xs text-muted-foreground">{item.images.length} images</span>
                </CardHeader>
                <CardContent>
                  <ul className="grid grid-cols-2 gap-3 sm:grid-cols-4">
                    {item.images.map(img => (
                      <li key={img.id} className="space-y-1">
                        <img src={img.url} alt={img.ocr_text ?? 'Video frame'} loading="lazy" className="aspect-[9/16] w-full rounded-lg border border-border bg-muted object-cover" />
                        <p className="text-xs text-muted-foreground">
                          {img.frame_ms != null ? clock(img.frame_ms) : img.role}
                          {img.ocr_text && ` · ${img.ocr_text.slice(0, 60)}`}
                        </p>
                      </li>
                    ))}
                  </ul>
                </CardContent>
              </Card>
            )}

            <Card>
              <CardHeader>
                <CardTitle>Extracted content</CardTitle>
                <span className="text-xs text-muted-foreground">{item.chunks.length} passages</span>
              </CardHeader>
              <CardContent>
                {item.chunks.length === 0 ? (
                  <p className="text-sm text-muted-foreground">
                    {item.status === 'ready' || item.status === 'failed' ? 'Nothing could be extracted.' : 'Processing; passages appear here when ready.'}
                  </p>
                ) : (
                  <ol className="space-y-3">
                    {item.chunks.map(c => (
                      <li key={c.id} className="rounded-lg border border-border p-3">
                        <p className="mb-1 text-xs text-muted-foreground">
                          {KIND_LABEL[c.kind] ?? c.kind}
                          {c.heading && ` · ${c.heading}`}
                          {c.start_ms != null && ` · ${clock(c.start_ms)}${c.end_ms != null && c.end_ms !== c.start_ms ? ` – ${clock(c.end_ms)}` : ''}`}
                        </p>
                        <p className="text-sm whitespace-pre-wrap">{c.content}</p>
                      </li>
                    ))}
                  </ol>
                )}
              </CardContent>
            </Card>
          </>
        )
      )}
    </div>
  )
}