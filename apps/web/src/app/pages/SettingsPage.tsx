import { Check, Download, KeyRound, Loader2, RefreshCw, Trash2 } from 'lucide-react'
import { useEffect, useId, useState, type FormEvent } from 'react'
import { Link } from 'react-router-dom'
import { session } from '@/api/client'
import { useCapabilities, useForgetRange, useInbound, useLlmModels, useSaveSettings, useSettings } from '@/api/hooks'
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
      <EmailCard />
      <DataCard />
    </div>
  )
}

function EmailCard() {
  const { team } = useSession()
  const q = useInbound(team.id)
  if (q.error || !q.data) return null
  return (
    <Card>
      <CardHeader><CardTitle>Save by email</CardTitle></CardHeader>
      <CardContent className="space-y-2">
        {q.data.address ? (
          <>
            <CardDescription>Forward newsletters and emails here; each becomes a text item in {team.name}.</CardDescription>
            <code className="block rounded-lg border bg-muted px-3 py-2 text-sm break-all">{q.data.address}</code>
            {!q.data.configured && <p className="text-xs text-warning">The server still needs INBOUND_EMAIL_SECRET and a mail provider webhook.</p>}
          </>
        ) : (
          <CardDescription>Set INBOUND_EMAIL_DOMAIN and INBOUND_EMAIL_SECRET on the server to get a forward-to address.</CardDescription>
        )}
      </CardContent>
    </Card>
  )
}

function DataCard() {
  const { team } = useSession()
  const forget = useForgetRange()
  const [since, setSince] = useState('')
  const [until, setUntil] = useState('')
  const [mine, setMine] = useState(true)
  const [busy, setBusy] = useState<string | null>(null)
  const [error, setError] = useState<unknown>(null)

  async function download(format: 'json' | 'markdown') {
    setBusy(format)
    setError(null)
    try {
      const token = session.token()
      const res = await fetch(`/v1/export?format=${format}`, {
        headers: { ...(token ? { Authorization: `Bearer ${token}` } : {}), 'X-Team-Id': team.id },
      })
      if (!res.ok) throw new Error(`Export failed (${res.status})`)
      const blob = await res.blob()
      const a = document.createElement('a')
      a.href = URL.createObjectURL(blob)
      a.download = `hypermind-${team.name.replace(/\W+/g, '-')}-${new Date().toISOString().slice(0, 10)}.${format === 'json' ? 'json' : 'md'}`
      a.click()
      setTimeout(() => URL.revokeObjectURL(a.href), 1000)
    } catch (e) {
      setError(e)
    } finally {
      setBusy(null)
    }
  }

  return (
    <Card>
      <CardHeader><CardTitle>Your data</CardTitle></CardHeader>
      <CardContent className="space-y-5">
        <div className="space-y-2">
          <CardDescription>Download everything in {team.name}: items, passages, summaries and links to frames (links work for 15 minutes).</CardDescription>
          <div className="flex gap-2">
            <Button variant="outline" size="sm" disabled={!!busy} onClick={() => void download('markdown')}>
              {busy === 'markdown' ? <Loader2 className="animate-spin" /> : <Download />} Markdown
            </Button>
            <Button variant="outline" size="sm" disabled={!!busy} onClick={() => void download('json')}>
              {busy === 'json' ? <Loader2 className="animate-spin" /> : <Download />} JSON
            </Button>
          </div>
        </div>
        <form className="space-y-2 border-t pt-4" onSubmit={e => {
          e.preventDefault()
          if (!window.confirm('Delete everything saved in this period, including frames, recordings and vectors? This cannot be undone.')) return
          forget.mutate({ since: new Date(since).toISOString(), until: new Date(new Date(until).getTime() + 86_400_000).toISOString(), only_mine: mine })
        }}>
          <p className="text-sm font-medium">Forget a period</p>
          <div className="flex flex-wrap items-end gap-2">
            <label className="space-y-1 text-xs"><span className="text-muted-foreground">From</span><Input type="date" value={since} onChange={e => setSince(e.target.value)} className="h-9" /></label>
            <label className="space-y-1 text-xs"><span className="text-muted-foreground">To</span><Input type="date" value={until} onChange={e => setUntil(e.target.value)} className="h-9" /></label>
            {team.role === 'owner' && (
              <label className="flex h-9 items-center gap-2 text-xs"><input type="checkbox" checked={!mine} onChange={e => setMine(!e.target.checked)} /> Everyone's items</label>
            )}
            <Button type="submit" variant="destructive" size="sm" disabled={!since || !until || since > until || forget.isPending}>
              {forget.isPending ? <Loader2 className="animate-spin" /> : <Trash2 />} Forget
            </Button>
          </div>
          {forget.data && <p className="text-xs text-success">Deleted {forget.data.deleted} items.</p>}
          <ErrorNotice error={forget.error ?? error} />
        </form>
      </CardContent>
    </Card>
  )
}

function SettingsForm({ initial }: { initial: TeamSettings }) {
  const { team } = useSession()
  const isOwner = team.role === 'owner'
  const caps = useCapabilities(team.id)
  const providers = { ...caps, data: caps.data?.providers }
  // Fields from migration 0008 only change when the server already has them (it returns them either way).
  const extended = initial.audio_provider !== undefined
  const save = useSaveSettings(team.id)
  const [draft, setDraft] = useState<Draft>(() => {
    const { updated_at: _, ...rest } = initial
    return rest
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
    draft.frame_descriptions !== initial.frame_descriptions ||
    draft.audio_provider !== initial.audio_provider ||
    draft.video_provider !== initial.video_provider ||
    draft.summaries !== initial.summaries ||
    draft.keep_video !== initial.keep_video
  const model = draft.llm_model?.trim() ?? ''
  const valid = draft.llm_provider === null || /^[A-Za-z0-9._:/@-]{1,200}$/.test(model)

  function pick(p: LlmProviderId | null) {
    setDraft(d => ({
      ...d,
      llm_provider: p,
      llm_model: p === initial.llm_provider ? initial.llm_model : null,
      frame_descriptions: p ? d.frame_descriptions : false,
    }))
  }

  function submit(e: FormEvent) {
    e.preventDefault()
    save.mutate(
      { ...draft, llm_model: draft.llm_provider ? model : null, ...(extended ? {} : { audio_provider: undefined, video_provider: undefined, summaries: undefined, keep_video: undefined }) },
      { onSuccess: () => setSaved(true) },
    )
  }

  return (
    <form onSubmit={submit} className="space-y-5">
      <Card>
        <CardHeader className="items-start">
          <div className="space-y-1.5">
            <CardTitle>AI model</CardTitle>
            <CardDescription>Used for Ask, summaries, topic pages and recaps, and for video understanding with key frames.</CardDescription>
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
            <CardTitle>Understanding reels, videos and recordings</CardTitle>
            <CardDescription>
              Every reel and video is split into scenes with on-screen text and image search. Choose who turns speech into text and who
              watches the video. Both cloud and local engines give the same timeline.
            </CardDescription>
          </div>
        </CardHeader>
        <CardContent className="space-y-5">
          <fieldset disabled={!isOwner || !extended} className="space-y-2">
            <legend className="mb-2 text-sm font-medium">Speech to text</legend>
            <div className="grid gap-2 sm:grid-cols-3">
              <Choice name="audio" checked={draft.audio_provider === 'auto'} onSelect={() => setDraft(d => ({ ...d, audio_provider: 'auto' }))}
                title="Automatic" text="ElevenLabs when set up, else local" ready />
              <Choice name="audio" checked={draft.audio_provider === 'elevenlabs'} onSelect={() => setDraft(d => ({ ...d, audio_provider: 'elevenlabs' }))}
                title="ElevenLabs Scribe" text={caps.data?.audio.elevenlabs ? 'Cloud · speakers, sound events' : 'Set ELEVENLABS_API_KEY'} ready={!!caps.data?.audio.elevenlabs} />
              <Choice name="audio" checked={draft.audio_provider === 'local'} onSelect={() => setDraft(d => ({ ...d, audio_provider: 'local' }))}
                title="Local" text={caps.data?.audio.local ? 'WhisperX · Demucs · pyannote' : 'faster-whisper now; install WhisperX for speakers'} ready />
            </div>
          </fieldset>
          <fieldset disabled={!isOwner || !extended} className="space-y-2">
            <legend className="mb-2 text-sm font-medium">Video understanding</legend>
            <div className="grid gap-2 sm:grid-cols-3">
              <Choice name="video" checked={draft.video_provider === 'auto'} onSelect={() => setDraft(d => ({ ...d, video_provider: 'auto' }))}
                title="Automatic" text="Gemini when set up, else local, else key frames" ready />
              <Choice name="video" checked={draft.video_provider === 'gemini'} onSelect={() => setDraft(d => ({ ...d, video_provider: 'gemini' }))}
                title="Gemini" text={caps.data?.video.gemini ? 'Watches the whole video once' : 'Set GEMINI_API_KEY'} ready={!!caps.data?.video.gemini} />
              <Choice name="video" checked={draft.video_provider === 'local'} onSelect={() => setDraft(d => ({ ...d, video_provider: 'local' }))}
                title="Local model" text={caps.data?.video.local ? 'Qwen3-VL / SmolVLM2' : 'Set LOCAL_VIDEO_MODEL and install it'} ready={!!caps.data?.video.local} />
              <Choice name="video" checked={draft.video_provider === 'frames'} onSelect={() => setDraft(d => ({ ...d, video_provider: 'frames' }))}
                title="Key frames" text="Sends ~12 frames to the AI model above" ready={!!draft.llm_provider} />
              <Choice name="video" checked={draft.video_provider === 'off'} onSelect={() => setDraft(d => ({ ...d, video_provider: 'off' }))}
                title="Off" text="Scenes, on-screen text and speech only" ready />
            </div>
          </fieldset>
          <div className="space-y-3">
            <Toggle checked={draft.summaries} disabled={!isOwner || !extended} onChange={v => setDraft(d => ({ ...d, summaries: v }))}
              title="Summaries and knowledge pages"
              text="Summary card per item, topic pages per group, daily and weekly recaps, and review cards. Uses the AI model above." />
            <Toggle checked={draft.keep_video} disabled={!isOwner || !extended} onChange={v => setDraft(d => ({ ...d, keep_video: v }))}
              title="Keep video files"
              text="Store each reel's video (3-10 MB) so it plays here and can be re-analysed later. Off: only frames are kept." />
          </div>
          {!extended && <p className="text-xs text-warning">These options need database migration 0008.</p>}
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

function Choice({ name, checked, onSelect, title, text, ready }: {
  name: string; checked: boolean; onSelect: () => void; title: string; text: string; ready: boolean
}) {
  return (
    <label className={cn('flex gap-2.5 rounded-lg border p-3 text-left transition-colors', ready ? 'cursor-pointer hover:bg-accent' : 'cursor-not-allowed opacity-60',
      checked ? 'border-nav-ink bg-accent' : 'border-border')}>
      <input type="radio" name={name} checked={checked} disabled={!ready} onChange={onSelect} className="mt-0.5 size-4 accent-[var(--nav-ink)]" />
      <span className="min-w-0">
        <span className="block text-sm font-medium">{title}</span>
        <span className="block text-xs text-muted-foreground">{text}</span>
      </span>
    </label>
  )
}

function Toggle({ checked, disabled, onChange, title, text }: {
  checked: boolean; disabled: boolean; onChange: (v: boolean) => void; title: string; text: string
}) {
  return (
    <label className={cn('flex items-start gap-3', disabled ? 'cursor-not-allowed opacity-60' : 'cursor-pointer')}>
      <Switch checked={checked} disabled={disabled} onChange={onChange} />
      <span>
        <span className="block text-sm font-medium">{title}</span>
        <span className="block text-xs text-muted-foreground">{text}</span>
      </span>
    </label>
  )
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
