import { AlertTriangle, AudioLines, CheckCircle2, CircleDashed, Code2, FileText, Film, FolderGit2, Globe, Image, Loader2, MessageSquare, NotebookText, Sparkles, StickyNote, Video } from 'lucide-react'
import type { ComponentType, ReactNode } from 'react'
import { Link } from 'react-router-dom'
import { ApiError, errorMessage } from '@/api/client'
import type { ItemStatus, ItemType } from '@/api/types'
import { Badge } from '@/components/ui/badge'
import { Card, CardContent } from '@/components/ui/card'
import { cn } from '@/lib/utils'

export function PageHeader({ title, description, actions }: { title: string; description?: string; actions?: ReactNode }) {
  return (
    <div className="flex flex-wrap items-end justify-between gap-3">
      <div>
        <h1 className="text-xl font-semibold text-foreground">{title}</h1>
        {description && <p className="mt-1 text-sm text-muted-foreground">{description}</p>}
      </div>
      {actions && <div className="flex items-center gap-2">{actions}</div>}
    </div>
  )
}

/** The single inline failure surface, as in the TMM app. Renders nothing for `error: null`. */
export function ErrorNotice({ error, className }: { error: unknown; className?: string }) {
  if (error == null) return null
  return (
    <p role="alert" className={cn('text-sm text-destructive', className)}>
      {errorMessage(error)}
      {error instanceof ApiError && error.code === 'quota_exceeded' && <> <Link to="/settings/billing" className="underline">See plans</Link></>}
    </p>
  )
}

export function EmptyState({ icon: Icon, children }: { icon: ComponentType<{ className?: string }>; children: ReactNode }) {
  return (
    <Card>
      <CardContent className="flex flex-col items-center gap-3 py-10 text-center text-sm text-muted-foreground">
        <span className="grid size-11 place-items-center rounded-xl border border-border bg-muted text-nav-icon">
          <Icon className="size-5" />
        </span>
        <div className="max-w-md">{children}</div>
      </CardContent>
    </Card>
  )
}

const TYPE_ICON: Record<ItemType, ComponentType<{ className?: string }>> = {
  article: FileText,
  docs: NotebookText,
  page: Globe,
  reel: Film,
  video: Video,
  social_post: MessageSquare,
  skill: Sparkles,
  ui_reference: Image,
  repo: FolderGit2,
  document: FileText,
  audio: AudioLines,
  note: StickyNote,
  snippet: Code2,
  unknown: Globe,
}

export function TypeIcon({ type, className }: { type: ItemType; className?: string }) {
  const Icon = TYPE_ICON[type] ?? Globe
  return <Icon className={className} />
}

export function StatusBadge({ status, extraction }: { status: ItemStatus; extraction?: string | null }) {
  if (status === 'ready' && extraction === 'partial')
    return (
      <Badge variant="warning">
        <AlertTriangle /> Partial
      </Badge>
    )
  switch (status) {
    case 'ready':
      return (
        <Badge variant="success">
          <CheckCircle2 /> Ready
        </Badge>
      )
    case 'processing':
      return (
        <Badge variant="warning">
          <Loader2 className="animate-spin" /> Processing
        </Badge>
      )
    case 'queued':
      return (
        <Badge variant="secondary">
          <CircleDashed /> Queued
        </Badge>
      )
    default:
      return (
        <Badge variant="destructive">
          <AlertTriangle /> Failed
        </Badge>
      )
  }
}
