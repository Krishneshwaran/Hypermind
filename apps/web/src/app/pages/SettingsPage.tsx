import { Check, KeyRound, Loader2, RefreshCw } from 'lucide-react'
import { useEffect, useId, useState, type FormEvent } from 'react'
import { Link } from 'react-router-dom'
import { useLlmModels, useLlmProviders, useSaveSettings, useSettings } from '@/api/hooks'
import type { LlmProviderId, TeamSettings } from '@/api/types'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Skeleton } from '@/components/ui/skeleton'
import { timeAgo } from '@/lib/format'
import { cn } from '@/lib/utils'
import { ErrorNotice, PageHeader } from '../components/common'
import { useSession } from '../session'

const ENV_VAR: Record<LlmProviderId, string> = {
  openai: 'OPENAI_API_KEY',
  anthropic: 'ANTHROPIC_API_KEY',
  gemini: 'GEMINI_API_KEY',
  ollama: 'OLLAMA_URL',
}
const BLURB: Record<LlmProviderId, string> = {
  openai: 'GPT models through the Responses API',
  anthropic: 'Claude models through the Messages API',
  gemini: 'Gemini models through the Gemini API',
  ollama: 'Local models; data stays on your machine',
}

type Draft = Omit<TeamSettings, 'updated_at'>

/** Team settings (owner edits, members read): AI provider and model, reel frame descriptions. */
export function SettingsPage() {
  const { team } = useSession()
  const settings = useSettings(team.id)
  return (
    <div className="mx-auto max-w-3xl space-y-5">
      <PageHeader title="Settings" description={`AI features for ${team.name}. API keys stay in the server's .env and are never shown here.`} />
      <ErrorNotice error={settings.error} />
      {settings.isPending ? (
        <Skeleton className="h-96 rounded-xl" />
      ) : (
        settings.data && <SettingsForm key={settings.data.updated_at ?? 'new'} initial={settings.data} />
      )}
      <Card>
        <CardHeader>
          <CardTitle>MCP tokens</CardTitle>
          <Button asChild variant="outline" size="sm">
            <Link to="/settings/tokens" className="no-underline"><KeyRound /> Manage tokens</Link>
          </Button>
        </CardHeader>
        <CardContent>
          <CardDescription>Let Kiro or OpenCode read your team's memory before they write code.</CardDescription>
        </CardContent>
      </Card>
    </div>
  )
}

function SettingsForm({ initial }: { initial: TeamSettings }) {
  const { team } = useSession()
  const isOwner = team.role === 'owner'
  const providers = useLlmProviders(team.id)
  const save = useSaveSettings(team.id)
  const [draft, setDraft] = useState<Draft>({
    llm_provider: initial.llm_provider,
    llm_model: initial.llm_model,
    frame_descriptions: initial.frame_descriptions,
  })
  const [saved, setSaved] = useState(false)
  const models = useLlmModels(team.id, draft.llm_provider)
  const listId = useId()

  useEffect(() => {
    if (!saved) return
    const t = setTimeout(() => setSaved(false), 2000)
    return () => clearTimeout(t)
  }, [saved])

  const dirty =
    draft.llm_provider !== initial.llm_provider ||
    (draft.llm_model ?? '') !== (initial.llm_model ?? '') ||
    draft.frame_descriptions !== initial.frame_descriptions
  const model = draft.llm_model?.trim() ?? ''
  const valid = draft.llm_provider === null || /^[A-Za-z0-9._:/@-]{1,200}$/.test(model)

  function pick(p: LlmProviderId | null) {
    setDraft(d => ({
      llm_provider: p,
      llm_model: p === initial.llm_provider ? initial.llm_model : null,
      frame_descriptions: p ? d.frame_descriptions : false,
    }))
  }

  function submit(e: FormEvent) {
    e.preventDefault()
    save.mutate(
      { ...draft, llm_model: draft.llm_provider ? model : null },
      { onSuccess: () => setSaved(true) },
    )
  }

  return (
    <form onSubmit={submit} className="space-y-5">
      <Card>
        <CardHeader className="items-start">
          <div className="space-y-1.5">
            <CardTitle>AI model</CardTitle>
            <CardDescription>Used for Ask answers and, if turned on below, for describing reel frames.</CardDescription>
          </div>
          {!isOwner && <Badge variant="secondary">Only the team owner can change this</Badge>}
        </CardHeader>
        <CardContent className="space-y-5">
          <ErrorNotice error={providers.error} />
          <fieldset disabled={!isOwner} className="space-y-2">
            <legend className="mb-2 text-sm font-medium">Provider</legend>
            {providers.isPending ? (
              <Skeleton className="h-32 rounded-lg" />
            ) : (
              <div className="grid gap-2 sm:grid-cols-2">
                {providers.data?.map(p => {
                  const selected = draft.llm_provider === p.id
                  return (
                    <label
                      key={p.id}
                      className={cn(
                        'relative flex gap-3 rounded-lg border p-3 transition-colors',
                        p.configured ? 'cursor-pointer hover:bg-accent' : 'cursor-not-allowed opacity-60',
                        selected ? 'border-nav-ink bg-accent' : 'border-border',
                      )}
                    >
                      <input
                        type="radio"
                        name="provider"
                        value={p.id}
                        checked={selected}
                        disabled={!p.configured}
                        onChange={() => pick(p.id)}
                        className="mt-0.5 size-4 accent-[var(--nav-ink)]"
                      />
                      <span className="min-w-0 flex-1">
                        <span className="flex items-center gap-2 text-sm font-medium">
                          {p.label}
                          {p.configured ? (
                            <Badge variant="success" className="px-1.5 py-0 text-[10px]">Ready</Badge>
                          ) : (
                            <Badge variant="secondary" className="px-1.5 py-0 text-[10px]">Not set up</Badge>
                          )}
                        </span>
                        <span className="mt-0.5 block text-xs text-muted-foreground">
                          {p.configured ? BLURB[p.id] : <>Set <code>{ENV_VAR[p.id]}</code> in .env and restart the worker</>}
                        </span>
                      </span>
                    </label>
                  )
                })}
                <label
                  className={cn(
                    'flex cursor-pointer gap-3 rounded-lg border p-3 transition-colors hover:bg-accent sm:col-span-2',
                    draft.llm_provider === null ? 'border-nav-ink bg-accent' : 'border-border',
                  )}
                >
                  <input type="radio" name="provider" checked={draft.llm_provider === null} onChange={() => pick(null)} className="mt-0.5 size-4 accent-[var(--nav-ink)]" />
                  <span>
                    <span className="block text-sm font-medium">Off</span>
                    <span className="block text-xs text-muted-foreground">No AI calls. Saving, search and MCP keep working; Ask is unavailable.</span>
                  </span>
                </label>
              </div>
            )}
          </fieldset>

          {draft.llm_provider && (
            <div className="space-y-1.5">
              <div className="flex items-center justify-between">
                <label htmlFor={`${listId}-model`} className="text-sm font-medium">Model</label>
                <Button type="button" variant="ghost" size="sm" onClick={() => void models.refetch()} disabled={models.isFetching} aria-label="Reload models">
                  <RefreshCw className={cn(models.isFetching && 'animate-spin')} /> Reload list
                </Button>
              </div>
              <Input
                id={`${listId}-model`}
                list={listId}
                value={draft.llm_model ?? ''}
                onChange={e => setDraft(d => ({ ...d, llm_model: e.target.value }))}
                placeholder={models.isFetching ? 'Loading models…' : 'Pick from the list or type a model id'}
                disabled={!isOwner}
                autoComplete="off"
                spellCheck={false}
                className="font-mono text-[13px]"
                aria-invalid={!valid}
              />
              <datalist id={listId}>
                {models.data?.map(m => (
                  <option key={m.id} value={m.id}>{m.label !== m.id ? m.label : undefined}</option>
                ))}
              </datalist>
              {models.error ? (
                <p className="text-xs text-destructive">Could not load the model list: <ErrorText error={models.error} />. You can still type a model id.</p>
              ) : (
                <p className="text-xs text-muted-foreground">
                  {models.data ? `${models.data.length} models available to this server's key.` : ' '}
                  {draft.frame_descriptions && ' Frame descriptions need a model that accepts images.'}
                </p>
              )}
            </div>
          )}
        </CardContent>
      </Card>

      <Card>
        <CardHeader className="items-start">
          <div className="space-y-1.5">
            <CardTitle>Reels and videos</CardTitle>
            <CardDescription>
              Every reel already gets its caption, speech transcript and on-screen text. This adds what is shown on screen.
            </CardDescription>
          </div>
        </CardHeader>
        <CardContent>
          <label className={cn('flex items-start gap-3', (!isOwner || !draft.llm_provider) ? 'cursor-not-allowed opacity-60' : 'cursor-pointer')}>
            <Switch
              checked={draft.frame_descriptions}
              disabled={!isOwner || !draft.llm_provider}
              onChange={v => setDraft(d => ({ ...d, frame_descriptions: v }))}
            />
            <span>
              <span className="block text-sm font-medium">Describe video frames with AI</span>
              <span className="block text-xs text-muted-foreground">
                The model describes up to 5 frames per reel (people, objects, code or UI on screen). That is up to 5 extra calls per
                reel. Applies to reels saved or retried after you turn it on.
                {!draft.llm_provider && ' Choose a provider first.'}
              </span>
            </span>
          </label>
        </CardContent>
      </Card>

      {isOwner && (
        <div className="flex items-center justify-end gap-3">
          <ErrorNotice error={save.error} />
          {saved && !dirty && (
            <span className="flex items-center gap-1 text-sm text-success" role="status"><Check className="size-4" /> Saved</span>
          )}
          {initial.updated_at && !saved && <span className="text-xs text-muted-foreground">Last changed {timeAgo(initial.updated_at)}</span>}
          <Button type="submit" disabled={!dirty || !valid || (draft.llm_provider !== null && !model) || save.isPending}>
            {save.isPending && <Loader2 className="animate-spin" />} Save changes
          </Button>
        </div>
      )}
    </form>
  )
}

function ErrorText({ error }: { error: unknown }) {
  return <>{error instanceof Error ? error.message : 'unknown error'}</>
}

function Switch({ checked, disabled, onChange }: { checked: boolean; disabled?: boolean; onChange: (v: boolean) => void }) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      disabled={disabled}
      onClick={() => onChange(!checked)}
      className={cn(
        'relative mt-0.5 inline-flex h-5 w-9 shrink-0 cursor-pointer items-center rounded-full transition-colors disabled:cursor-not-allowed',
        checked ? 'bg-nav-ink' : 'bg-[#d9d9d9]',
      )}
    >
      <span className={cn('inline-block size-4 rounded-full bg-white shadow-sm transition-transform', checked ? 'translate-x-[18px]' : 'translate-x-0.5')} />
    </button>
  )
}
