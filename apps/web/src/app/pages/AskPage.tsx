import { Query } from '@lucasmarkes/hairline/react'
import { ArrowUp, Loader2, RotateCcw, Settings2, Sparkles } from 'lucide-react'
import { useEffect, useRef, useState, type FormEvent, type KeyboardEvent } from 'react'
import { Link } from 'react-router-dom'
import { ApiError, errorMessage } from '@/api/client'
import { useAsk, useLlmProviders, useSettings } from '@/api/hooks'
import { ITEM_TYPES, type AskMode, type AskResponse, type ItemType } from '@/api/types'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Skeleton } from '@/components/ui/skeleton'
import { TYPE_LABEL, clock } from '@/lib/format'
import { cn } from '@/lib/utils'
import { PageHeader, TypeIcon } from '../components/common'
import { HairlineState } from '../components/HairlineState'
import { Markdown } from '../components/Markdown'
import { useSession } from '../session'

type Turn = { id: number; question: string; answer?: AskResponse; error?: unknown }

const EXAMPLES = [
  'What did the reels we saved say about Tailwind setup?',
  'Summarise our saved docs on Next.js routing',
  'Which UI references use dark pricing cards?',
]

/** Ask (RAG): answers from the team's saved items, with numbered sources. */
export function AskPage() {
  const { team } = useSession()
  const settings = useSettings(team.id)
  const providers = useLlmProviders(team.id)
  const ask = useAsk()
  const [turns, setTurns] = useState<Turn[]>([])
  const [draft, setDraft] = useState('')
  const [filters, setFilters] = useState<AskFilters>({ mode: 'answer', types: [], range: 'all', creator: '' })
  const endRef = useRef<HTMLDivElement>(null)
  const nextId = useRef(1)

  const s = settings.data
  const providerLabel = providers.data?.find(p => p.id === s?.llm_provider)?.label ?? s?.llm_provider
  const ready = !!s?.llm_provider && !!s.llm_model

  useEffect(() => {
    endRef.current?.scrollIntoView({ behavior: 'smooth', block: 'end' })
  }, [turns])

  function send(question: string) {
    const q = question.trim()
    if (!q || ask.isPending) return
    const id = nextId.current++
    setTurns(t => [...t, { id, question: q }])
    setDraft('')
    ask.mutate(
      {
        question: q,
        mode: filters.mode,
        types: filters.types.length ? filters.types : undefined,
        since: rangeSince(filters.range),
        creator: filters.creator.trim() || undefined,
      },
      {
        onSuccess: answer => setTurns(t => t.map(x => (x.id === id ? { ...x, answer } : x))),
        onError: error => setTurns(t => t.map(x => (x.id === id ? { ...x, error } : x))),
      },
    )
  }

  return (
    <div className="mx-auto flex min-h-full max-w-3xl flex-col">
      <PageHeader
        title="Ask"
        description="Answers come only from what your team saved: reel transcripts, frames, docs, articles and notes."
        actions={
          settings.isPending ? (
            <Skeleton className="h-6 w-40 rounded-full" />
          ) : ready ? (
            <Link to="/settings" className="no-underline" title="Change the model in Settings">
              <Badge variant="outline" className="gap-1.5 py-1 hover:bg-accent">
                <Sparkles /> {providerLabel} · <span className="max-w-[180px] truncate font-mono text-[11px]">{s.llm_model}</span>
              </Badge>
            </Link>
          ) : null
        }
      />

      <div className="flex-1 space-y-6 py-6">
        {!settings.isPending && !ready && (
          <Card className="items-start gap-3 border-warning/30 bg-warning-soft p-4">
            <p className="text-sm text-warning">
              <span className="font-medium">No AI model chosen yet.</span> Pick a provider and model in Settings to start asking questions.
            </p>
            <Button asChild size="sm" variant="outline">
              <Link to="/settings" className="no-underline">
                <Settings2 /> Open Settings
              </Link>
            </Button>
          </Card>
        )}

        {turns.length === 0 ? (
          <div className="space-y-4">
            <HairlineState figure={Query} label="A question being looked up">
              Ask in your own words. HyperMind finds the matching saved items and the model answers with numbered sources.
            </HairlineState>
            <div className="flex flex-wrap justify-center gap-2">
              {EXAMPLES.map(e => (
                <button
                  key={e}
                  type="button"
                  disabled={!ready}
                  onClick={() => send(e)}
                  className="cursor-pointer rounded-full border border-border bg-card px-3 py-1.5 text-xs text-muted-foreground transition-colors hover:bg-accent hover:text-foreground disabled:cursor-not-allowed disabled:opacity-50"
                >
                  {e}
                </button>
              ))}
            </div>
          </div>
        ) : (
          turns.map(t => <TurnView key={t.id} turn={t} onRetry={() => send(t.question)} />)
        )}
        <div ref={endRef} />
      </div>

      <AskFilterBar value={filters} onChange={setFilters} />
      <Composer value={draft} onChange={setDraft} onSubmit={() => send(draft)} disabled={!ready} pending={ask.isPending} />
    </div>
  )
}

function Composer({ value, onChange, onSubmit, disabled, pending }: {
  value: string
  onChange: (v: string) => void
  onSubmit: () => void
  disabled: boolean
  pending: boolean
}) {
  function submit(e: FormEvent) {
    e.preventDefault()
    onSubmit()
  }
  function onKeyDown(e: KeyboardEvent<HTMLTextAreaElement>) {
    if (e.key === 'Enter' && !e.shiftKey && !e.nativeEvent.isComposing) {
      e.preventDefault()
      onSubmit()
    }
  }
  return (
    <form onSubmit={submit} className="sticky bottom-0 -mx-1 bg-gradient-to-t from-background via-background to-background/0 px-1 pt-4 pb-1">
      <div className="flex items-end gap-2 rounded-2xl border border-border bg-card p-2 shadow-sm focus-within:border-nav-icon/40">
        <textarea
          value={value}
          onChange={e => onChange(e.target.value)}
          onKeyDown={onKeyDown}
          rows={1}
          maxLength={1000}
          disabled={disabled}
          aria-label="Question"
          placeholder={disabled ? 'Choose a model in Settings first' : 'Ask about anything your team saved…'}
          className="field-sizing-content max-h-40 min-h-9 flex-1 resize-none bg-transparent px-2 py-2 text-sm outline-none placeholder:text-muted-foreground disabled:cursor-not-allowed"
        />
        <Button type="submit" size="icon" className="rounded-xl" disabled={disabled || pending || !value.trim()} aria-label="Ask">
          {pending ? <Loader2 className="animate-spin" /> : <ArrowUp />}
        </Button>
      </div>
      <p className="mt-1.5 text-center text-[11px] text-muted-foreground">Enter to send · Shift+Enter for a new line · answers can be wrong, check the sources</p>
    </form>
  )
}

function TurnView({ turn, onRetry }: { turn: Turn; onRetry: () => void }) {
  const [active, setActive] = useState<number | null>(null)
  const sourcesRef = useRef<HTMLOListElement>(null)

  function cite(n: number) {
    setActive(n)
    sourcesRef.current?.querySelector<HTMLElement>(`[data-n="${n}"]`)?.scrollIntoView({ behavior: 'smooth', block: 'nearest' })
  }

  const notConfigured = turn.error instanceof ApiError && turn.error.code === 'llm_not_configured'
  return (
    <section className="space-y-3" aria-label={`Question: ${turn.question}`}>
      <div className="flex justify-end">
        <p className="max-w-[85%] rounded-2xl rounded-br-md bg-nav-ink px-4 py-2.5 text-sm whitespace-pre-wrap text-white">{turn.question}</p>
      </div>

      <Card className="gap-0 p-0">
        <div className="flex items-center gap-2 border-b border-border px-4 py-2.5 text-xs text-muted-foreground">
          <span className="grid size-6 place-items-center rounded-md bg-nav-ink text-white">
            <Sparkles className="size-3.5" />
          </span>
          HyperMind
          {turn.answer && <span className="ml-auto truncate font-mono text-[11px]">{turn.answer.model}</span>}
        </div>

        <div className="px-4 py-4">
          {turn.error ? (
            <div className="space-y-3" role="alert">
              <p className="text-sm text-destructive">{errorMessage(turn.error)}</p>
              {notConfigured ? (
                <Button asChild size="sm" variant="outline">
                  <Link to="/settings" className="no-underline"><Settings2 /> Open Settings</Link>
                </Button>
              ) : (
                <Button type="button" size="sm" variant="outline" onClick={onRetry}><RotateCcw /> Try again</Button>
              )}
            </div>
          ) : turn.answer ? (
            <Markdown text={turn.answer.answer} onCite={cite} />
          ) : (
            <div className="space-y-2" role="status" aria-label="Writing an answer">
              <p className="flex items-center gap-2 text-xs text-muted-foreground">
                <Loader2 className="size-3.5 animate-spin" /> Searching your team's memory and writing an answer…
              </p>
              <Skeleton className="h-3.5 w-[92%]" />
              <Skeleton className="h-3.5 w-[78%]" />
              <Skeleton className="h-3.5 w-[64%]" />
            </div>
          )}
        </div>

        {turn.answer && turn.answer.sources.length > 0 && (
          <div className="border-t border-border px-4 py-3">
            <p className="mb-2 text-xs font-medium text-muted-foreground">Sources</p>
            <ol ref={sourcesRef} className="grid gap-2 sm:grid-cols-2">
              {turn.answer.sources.map(src => (
                <li key={src.n} data-n={src.n}>
                  <Link
                    to={`/items/${src.item.id}${src.start_ms != null ? `#t=${Math.floor(src.start_ms / 1000)}` : ''}`}
                    onMouseEnter={() => setActive(src.n)}
                    className={cn(
                      'flex h-full gap-2.5 rounded-lg border p-2.5 no-underline transition-colors hover:bg-accent',
                      active === src.n ? 'border-nav-ink/60 bg-accent' : 'border-border',
                    )}
                  >
                    <span className="grid size-5 shrink-0 place-items-center rounded-[5px] bg-nav-active text-[10.5px] font-semibold text-nav-icon-active">{src.n}</span>
                    <span className="min-w-0 flex-1">
                      <span className="flex items-center gap-1.5 text-[11px] text-muted-foreground">
                        <TypeIcon type={src.item.type} className="size-3.5 shrink-0" />
                        <span className="truncate">
                          {TYPE_LABEL[src.item.type]}
                          {src.item.source_domain && ` · ${src.item.source_domain}`}
                          {src.start_ms != null && ` · ${clock(src.start_ms)}`}
                        </span>
                      </span>
                      <span className="mt-0.5 block truncate text-sm font-medium text-foreground">{src.item.title ?? src.item.url ?? 'Text note'}</span>
                      {src.snippet && <span className="mt-0.5 line-clamp-2 block text-xs text-muted-foreground">{src.snippet}</span>}
                    </span>
                  </Link>
                </li>
              ))}
            </ol>
          </div>
        )}
      </Card>
    </section>
  )
}

type AskFilters = { mode: AskMode; types: ItemType[]; range: 'all' | 'week' | 'month' | 'year'; creator: string }

const MODE_LABEL: Record<AskMode, string> = {
  answer: 'Answer', compare: 'Compare', checklist: 'Checklist', draft: 'Blog draft', slides: 'Slides', skill: 'Skill file',
}

function rangeSince(r: AskFilters['range']): string | undefined {
  const days = { week: 7, month: 31, year: 365, all: 0 }[r]
  return days ? new Date(Date.now() - days * 86_400_000).toISOString() : undefined
}

/** Ask with filters and output modes (docs/17 sections 6.1-6.3). */
function AskFilterBar({ value, onChange }: { value: AskFilters; onChange: (f: AskFilters) => void }) {
  const set = (p: Partial<AskFilters>) => onChange({ ...value, ...p })
  const sel = 'h-8 cursor-pointer rounded-lg border bg-card px-2 text-xs'
  return (
    <div className="flex flex-wrap items-center gap-2 pt-3 text-xs" aria-label="Ask options">
      <select aria-label="Output" value={value.mode} onChange={e => set({ mode: e.target.value as AskMode })} className={sel}>
        {(Object.keys(MODE_LABEL) as AskMode[]).map(m => <option key={m} value={m}>{MODE_LABEL[m]}</option>)}
      </select>
      <select aria-label="Saved" value={value.range} onChange={e => set({ range: e.target.value as AskFilters['range'] })} className={sel}>
        <option value="all">Any time</option>
        <option value="week">Last 7 days</option>
        <option value="month">Last month</option>
        <option value="year">Last year</option>
      </select>
      <select aria-label="Type" value={value.types[0] ?? ''} onChange={e => set({ types: e.target.value ? [e.target.value as ItemType] : [] })} className={sel}>
        <option value="">All types</option>
        {ITEM_TYPES.map(t => <option key={t} value={t}>{TYPE_LABEL[t]}</option>)}
      </select>
      <input aria-label="Creator" value={value.creator} onChange={e => set({ creator: e.target.value })} placeholder="@creator"
        className="h-8 w-32 rounded-lg border bg-card px-2 outline-none" />
      {(value.mode !== 'answer' || value.types.length || value.range !== 'all' || value.creator) && (
        <button type="button" onClick={() => onChange({ mode: 'answer', types: [], range: 'all', creator: '' })} className="cursor-pointer text-muted-foreground underline">Reset</button>
      )}
    </div>
  )
}