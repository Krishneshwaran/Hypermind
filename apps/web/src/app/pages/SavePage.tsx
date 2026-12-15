import { CheckCircle2, Code2, FileUp, Link2, Loader2, Mic, Square, StickyNote, Upload } from 'lucide-react'
import { useEffect, useRef, useState, type FormEvent } from 'react'
import { Link } from 'react-router-dom'
import { ApiError, errorMessage } from '@/api/client'
import { uploadFile, useImport, useSaveItem } from '@/api/hooks'
import type { ItemType } from '@/api/types'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input, Textarea } from '@/components/ui/input'
import { clock } from '@/lib/format'
import { cn } from '@/lib/utils'
import { PageHeader } from '../components/common'

type Mode = 'links' | 'text' | 'file' | 'record' | 'import'
type Outcome = { input: string; ok: boolean; message: string; itemId?: string }
type TextKind = 'auto' | 'note' | 'snippet' | 'skill' | 'document'

const MAX_LINKS = 20
const MAX_RECORD_S = 30 * 60
const ACCEPT = 'audio/*,video/mp4,video/quicktime,video/webm,image/*,application/pdf,.docx,.md,.txt,text/plain,text/markdown'
const MODES: [Mode, string, typeof Link2][] = [
  ['links', 'Links', Link2],
  ['text', 'Text', StickyNote],
  ['file', 'File', FileUp],
  ['record', 'Record', Mic],
  ['import', 'Import', Upload],
]

function parseTags(raw: string): string[] {
  return [...new Set(raw.split(/[,\s]+/).map(t => t.replace(/^#/, '').trim()).filter(Boolean))].slice(0, 20)
}

function failure(err: unknown, input: string): Outcome {
  if (err instanceof ApiError && err.code === 'duplicate')
    return { input, ok: false, message: 'Already saved in this space', itemId: String(err.details.existing_item_id ?? '') || undefined }
  if (err instanceof ApiError && err.code === 'secret_detected')
    return { input, ok: false, message: `Not saved: looks like it contains ${(err.details.kinds as string[] | undefined)?.join(', ') ?? 'a secret'}. Remove it and try again.` }
  return { input, ok: false, message: errorMessage(err) }
}

/** Save (docs/16 sections 6-7, docs/17 section 3): links, text, files, recordings, bookmark imports. */
export function SavePage() {
  const save = useSaveItem()
  const imp = useImport()
  const [mode, setMode] = useState<Mode>('links')
  const [links, setLinks] = useState('')
  const [text, setText] = useState('')
  const [kind, setKind] = useState<TextKind>('auto')
  const [files, setFiles] = useState<File[]>([])
  const [recording, setRecording] = useState<Blob | null>(null)
  const [importText, setImportText] = useState('')
  const [note, setNote] = useState('')
  const [tags, setTags] = useState('')
  const [busy, setBusy] = useState(false)
  const [progress, setProgress] = useState<string | null>(null)
  const [outcomes, setOutcomes] = useState<Outcome[]>([])

  const urls = links.split('\n').map(l => l.trim()).filter(Boolean)
  const canSubmit =
    !busy &&
    (mode === 'links' ? urls.length > 0 && urls.length <= MAX_LINKS
      : mode === 'text' ? text.trim().length > 0
      : mode === 'file' ? files.length > 0
      : mode === 'record' ? !!recording
      : importText.trim().length > 0)

  function reset() {
    setLinks('')
    setText('')
    setFiles([])
    setRecording(null)
    setImportText('')
    setNote('')
    setTags('')
  }

  async function submit(e: FormEvent) {
    e.preventDefault()
    setBusy(true)
    setOutcomes([])
    const extra = { note: note.trim() || undefined, tags: parseTags(tags) }
    const results: Outcome[] = []
    try {
      if (mode === 'links') {
        for (const input of urls) {
          try {
            const r = await save.mutateAsync({ url: input, ...extra })
            results.push({ input, ok: true, message: 'Saved, processing now', itemId: r.item.id })
          } catch (err) {
            results.push(failure(err, input))
          }
        }
      } else if (mode === 'text') {
        const input = text.trim()
        try {
          const type_hint = kind === 'auto' ? undefined : (kind as ItemType)
          const r = await save.mutateAsync({ text: input, type_hint, ...extra })
          results.push({ input: input.slice(0, 80), ok: true, message: 'Saved, processing now', itemId: r.item.id })
        } catch (err) {
          results.push(failure(err, input.slice(0, 80)))
        }
      } else if (mode === 'file' || mode === 'record') {
        const list: [Blob, string][] = mode === 'file'
          ? files.map(f => [f, f.name])
          : [[recording!, `Recording ${new Date().toLocaleString().replace(/[/:,]/g, '-')}.${recording!.type.includes('mp4') ? 'm4a' : 'webm'}`]]
        for (const [blob, name] of list) {
          try {
            const upload_id = await uploadFile(blob, name, setProgress)
            const r = await save.mutateAsync({ upload_id, ...extra })
            results.push({ input: name, ok: true, message: 'Uploaded, processing now', itemId: r.item.id })
          } catch (err) {
            results.push(failure(err, name))
          }
        }
      } else {
        try {
          const r = await imp.mutateAsync({ content: importText, tags: extra.tags })
          results.push({
            input: `${r.found} links found`,
            ok: r.created > 0 || r.duplicates > 0,
            message: `${r.created} saved${r.with_times ? ` (${r.with_times} placed on the day you saved or watched them)` : ''}, ${r.duplicates} already saved${r.invalid ? `, ${r.invalid} not valid` : ''}${r.skipped ? `, ${r.skipped} left over: import the file again` : ''}${r.stopped_by_quota ? `. Stopped: ${r.stopped_by_quota}` : ''}`,
          })
        } catch (err) {
          results.push(failure(err, 'Import'))
        }
      }
    } finally {
      setProgress(null)
      setBusy(false)
    }
    setOutcomes(results)
    if (results.length && results.every(r => r.ok)) reset()
  }

  return (
    <div className="mx-auto max-w-2xl space-y-5">
      <PageHeader title="Save" description="Everything you save is read, split into passages and made searchable: links, notes, recordings, files." />

      <Card>
        <CardHeader>
          <div role="tablist" aria-label="What to save" className="flex flex-wrap gap-1 rounded-[10px] bg-muted p-1">
            {MODES.map(([value, label, Icon]) => (
              <button
                key={value}
                type="button"
                role="tab"
                aria-selected={mode === value}
                onClick={() => { setMode(value); setOutcomes([]) }}
                className={cn(
                  'flex h-8 cursor-pointer items-center gap-1.5 rounded-[8px] px-3 text-sm transition-colors',
                  mode === value ? 'bg-card font-medium shadow-sm' : 'text-muted-foreground hover:text-foreground',
                )}
              >
                <Icon className="size-4" /> {label}
              </button>
            ))}
          </div>
        </CardHeader>
        <CardContent>
          <form onSubmit={submit} className="space-y-4">
            {mode === 'links' && (
              <label className="block space-y-1.5">
                <span className="text-sm font-medium">Links, one per line</span>
                <Textarea value={links} onChange={e => setLinks(e.target.value)} rows={5} autoFocus
                  placeholder={'https://www.instagram.com/reel/…\nhttps://nextjs.org/docs/…\nhttps://example.com/podcast.mp3'} />
                <span className={cn('block text-xs', urls.length > MAX_LINKS ? 'text-destructive' : 'text-muted-foreground')}>
                  {urls.length} link{urls.length === 1 ? '' : 's'} (up to {MAX_LINKS}). Reels and videos get their speech, on-screen text,
                  scenes and details; articles, docs, repos, posts and audio links are read too.
                </span>
              </label>
            )}

            {mode === 'text' && (
              <div className="space-y-3">
                <label className="block space-y-1.5">
                  <span className="text-sm font-medium">Text</span>
                  <Textarea value={text} onChange={e => setText(e.target.value)} rows={8} autoFocus maxLength={100_000}
                    placeholder="A note, a decision, a chat answer, an error log, a skill file in Markdown, a code snippet…"
                    className={cn(kind === 'snippet' && 'font-mono text-[13px]')} />
                </label>
                <div className="flex flex-wrap items-center gap-1.5 text-xs">
                  <span className="text-muted-foreground">Kind:</span>
                  {(['auto', 'note', 'snippet', 'skill', 'document'] as const).map(k => (
                    <button key={k} type="button" aria-pressed={kind === k} onClick={() => setKind(k)}
                      className={cn('h-7 cursor-pointer rounded-full border px-2.5 capitalize transition-colors',
                        kind === k ? 'border-nav-ink bg-nav-ink text-white' : 'border-border bg-card hover:bg-accent')}>
                      {k === 'auto' ? 'Detect' : k === 'snippet' ? <><Code2 className="mr-1 inline size-3" />code</> : k}
                    </button>
                  ))}
                </div>
                <p className="text-xs text-muted-foreground">Text with API keys, tokens or passwords is not saved.</p>
              </div>
            )}

            {mode === 'file' && <FilePicker files={files} onChange={setFiles} />}
            {mode === 'record' && <Recorder value={recording} onChange={setRecording} />}

            {mode === 'import' && (
              <div className="space-y-2">
                <label className="block space-y-1.5">
                  <span className="text-sm font-medium">Bookmarks export</span>
                  <Textarea value={importText} onChange={e => setImportText(e.target.value)} rows={6} className="font-mono text-xs"
                    placeholder="Paste or choose an export: browser bookmarks (HTML or JSON), Pocket or Raindrop CSV, YouTube watch history or Instagram saved posts (JSON from Google Takeout / Instagram 'Download your information'), or any list of links" />
                </label>
                <label className="inline-flex cursor-pointer items-center gap-2 text-xs text-muted-foreground underline">
                  <input type="file" accept=".html,.htm,.csv,.json,.txt" className="sr-only"
                    onChange={async e => { const f = e.target.files?.[0]; if (f) setImportText(await f.text()) }} />
                  or choose the file
                </label>
                <p className="text-xs text-muted-foreground">Up to 2,000 links per import. Exports that record when you saved or watched something put each item on that day in Time travel. Links already saved are skipped; your plan's monthly limit still applies.</p>
              </div>
            )}

            {mode !== 'import' && (
              <div className="grid gap-4 sm:grid-cols-2">
                <label className="block space-y-1.5">
                  <span className="text-sm font-medium">Your note (optional)</span>
                  <Input value={note} onChange={e => setNote(e.target.value)} placeholder="Why it matters" maxLength={2000} />
                </label>
                <label className="block space-y-1.5">
                  <span className="text-sm font-medium">Tags (optional)</span>
                  <Input value={tags} onChange={e => setTags(e.target.value)} placeholder="nextjs, landing" />
                </label>
              </div>
            )}
            {mode === 'import' && (
              <label className="block space-y-1.5">
                <span className="text-sm font-medium">Tags for every imported link (optional)</span>
                <Input value={tags} onChange={e => setTags(e.target.value)} placeholder="imported" />
              </label>
            )}
            <div className="flex items-center justify-end gap-3">
              {progress && <span className="text-xs text-muted-foreground" role="status">{progress}</span>}
              <Button type="submit" disabled={!canSubmit}>
                {busy && <Loader2 className="animate-spin" />} {mode === 'import' ? 'Import' : 'Save'}
              </Button>
            </div>
          </form>
        </CardContent>
      </Card>

      {outcomes.length > 0 && (
        <Card>
          <CardHeader>
            <CardTitle>Result</CardTitle>
            <CardDescription>{outcomes.filter(o => o.ok).length} of {outcomes.length} done</CardDescription>
          </CardHeader>
          <CardContent>
            <ul className="divide-y divide-border">
              {outcomes.map((o, i) => (
                <li key={i} className="flex items-center gap-3 py-2 text-sm">
                  <CheckCircle2 className={cn('size-4 shrink-0', o.ok ? 'text-success' : 'text-muted-foreground')} />
                  <span className="min-w-0 flex-1 truncate" title={o.input}>{o.input}</span>
                  <span className={cn('shrink-0 text-xs', o.ok ? 'text-muted-foreground' : 'text-destructive')}>{o.message}</span>
                  {o.itemId && <Link to={`/items/${o.itemId}`} className="shrink-0 text-xs underline">Open</Link>}
                </li>
              ))}
            </ul>
          </CardContent>
        </Card>
      )}
    </div>
  )
}

function FilePicker({ files, onChange }: { files: File[]; onChange: (f: File[]) => void }) {
  const [over, setOver] = useState(false)
  const add = (list: FileList | null) => list && onChange([...files, ...Array.from(list)].slice(0, 10))
  return (
    <div className="space-y-2">
      <label
        onDragOver={e => { e.preventDefault(); setOver(true) }}
        onDragLeave={() => setOver(false)}
        onDrop={e => { e.preventDefault(); setOver(false); add(e.dataTransfer.files) }}
        className={cn('flex cursor-pointer flex-col items-center gap-2 rounded-xl border-2 border-dashed px-4 py-8 text-center text-sm transition-colors',
          over ? 'border-nav-ink bg-accent' : 'border-border hover:bg-accent')}
      >
        <FileUp className="size-6 text-nav-icon" />
        <span><span className="font-medium">Drop files</span> or click to choose</span>
        <span className="text-xs text-muted-foreground">Voice memos and recordings, videos, screenshots, PDFs, Word, Markdown · audio/video up to 100 MB, others 25 MB</span>
        <input type="file" multiple accept={ACCEPT} className="sr-only" onChange={e => add(e.target.files)} />
      </label>
      {files.length > 0 && (
        <ul className="space-y-1 text-sm">
          {files.map((f, i) => (
            <li key={i} className="flex items-center gap-2 rounded-lg border px-3 py-1.5">
              <span className="min-w-0 flex-1 truncate">{f.name}</span>
              <span className="text-xs text-muted-foreground">{(f.size / 1024 / 1024).toFixed(1)} MB</span>
              <button type="button" onClick={() => onChange(files.filter((_, j) => j !== i))} className="cursor-pointer text-xs underline">Remove</button>
            </li>
          ))}
        </ul>
      )}
    </div>
  )
}

/** Microphone recording with MediaRecorder (webm/opus in Chromium and Firefox, mp4 in Safari). */
function Recorder({ value, onChange }: { value: Blob | null; onChange: (b: Blob | null) => void }) {
  const [state, setState] = useState<'idle' | 'recording' | 'denied'>('idle')
  const [seconds, setSeconds] = useState(0)
  const rec = useRef<MediaRecorder | null>(null)
  const timer = useRef<number | null>(null)
  const url = useRef<string | null>(null)
  const [preview, setPreview] = useState<string | null>(null)

  useEffect(() => () => {
    if (timer.current) clearInterval(timer.current)
    rec.current?.stream.getTracks().forEach(t => t.stop())
    if (url.current) URL.revokeObjectURL(url.current)
  }, [])

  async function start() {
    try {
      const stream = await navigator.mediaDevices.getUserMedia({ audio: true })
      const type = ['audio/webm;codecs=opus', 'audio/webm', 'audio/mp4'].find(t => MediaRecorder.isTypeSupported(t))
      const r = new MediaRecorder(stream, type ? { mimeType: type } : undefined)
      const parts: Blob[] = []
      r.ondataavailable = e => e.data.size && parts.push(e.data)
      r.onstop = () => {
        stream.getTracks().forEach(t => t.stop())
        const blob = new Blob(parts, { type: (r.mimeType || 'audio/webm').split(';')[0] })
        if (url.current) URL.revokeObjectURL(url.current)
        url.current = URL.createObjectURL(blob)
        setPreview(url.current)
        onChange(blob)
      }
      rec.current = r
      r.start(1000)
      setSeconds(0)
      setState('recording')
      timer.current = window.setInterval(() => setSeconds(s => {
        if (s + 1 >= MAX_RECORD_S) stop()
        return s + 1
      }), 1000)
    } catch {
      setState('denied')
    }
  }

  function stop() {
    if (timer.current) clearInterval(timer.current)
    timer.current = null
    if (rec.current?.state === 'recording') rec.current.stop()
    setState('idle')
  }

  return (
    <div className="space-y-3">
      <div className="flex flex-col items-center gap-3 rounded-xl border px-4 py-6 text-center">
        {state === 'recording' ? (
          <>
            <span className="flex items-center gap-2 text-sm font-medium text-destructive" role="status">
              <span className="size-2.5 animate-pulse rounded-full bg-destructive" /> Recording {clock(seconds * 1000)}
            </span>
            <Button type="button" variant="outline" onClick={stop}><Square className="fill-current" /> Stop</Button>
          </>
        ) : (
          <>
            <Button type="button" onClick={() => void start()} className="rounded-full"><Mic /> {value ? 'Record again' : 'Start recording'}</Button>
            <span className="text-xs text-muted-foreground">Up to 30 minutes. The recording is transcribed with speaker labels and becomes searchable.</span>
          </>
        )}
        {state === 'denied' && <p className="text-xs text-destructive">Microphone access was blocked. Allow it in the browser and try again.</p>}
      </div>
      {preview && value && state !== 'recording' && <audio controls src={preview} className="w-full" />}
      <p className="text-xs text-muted-foreground">Only record other people with their permission.</p>
    </div>
  )
}
