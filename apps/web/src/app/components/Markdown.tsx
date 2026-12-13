import { Fragment, type ReactNode } from 'react'

/**
 * Minimal Markdown for model answers: paragraphs, headings, bullet and numbered lists, fenced code,
 * inline code, bold, and `[n]` citations. Builds React elements only (no HTML from the model is
 * ever injected), so a hostile answer cannot run script or add links.
 */
export function Markdown({ text, onCite }: { text: string; onCite?: (n: number) => void }) {
  return <div className="space-y-3 text-sm leading-relaxed">{blocks(text, onCite)}</div>
}

function blocks(text: string, onCite?: (n: number) => void): ReactNode[] {
  const out: ReactNode[] = []
  const lines = text.replace(/\r\n/g, '\n').split('\n')
  let i = 0
  while (i < lines.length) {
    const line = lines[i]
    if (line.trim().startsWith('```')) {
      const code: string[] = []
      i++
      while (i < lines.length && !lines[i].trim().startsWith('```')) code.push(lines[i++])
      i++
      out.push(
        <pre key={out.length} className="overflow-x-auto rounded-lg border border-border bg-muted p-3 font-mono text-xs leading-normal">
          {code.join('\n')}
        </pre>,
      )
      continue
    }
    const h = /^(#{1,4})\s+(.*)$/.exec(line)
    if (h) {
      out.push(
        <p key={out.length} className="font-semibold text-foreground">
          {inline(h[2], onCite)}
        </p>,
      )
      i++
      continue
    }
    const listRe = /^\s*([-*•]|\d+[.)])\s+(.*)$/
    if (listRe.test(line)) {
      const ordered = /^\s*\d/.test(line)
      const items: string[] = []
      while (i < lines.length && listRe.test(lines[i])) items.push(listRe.exec(lines[i++])![2])
      const cls = ordered ? 'list-decimal space-y-1 pl-5' : 'list-disc space-y-1 pl-5'
      const children = items.map((t, k) => <li key={k}>{inline(t, onCite)}</li>)
      out.push(ordered ? <ol key={out.length} className={cls}>{children}</ol> : <ul key={out.length} className={cls}>{children}</ul>)
      continue
    }
    if (!line.trim()) {
      i++
      continue
    }
    const para: string[] = []
    while (i < lines.length && lines[i].trim() && !lines[i].trim().startsWith('```') && !listRe.test(lines[i]) && !/^#{1,4}\s/.test(lines[i]))
      para.push(lines[i++])
    out.push(<p key={out.length}>{inline(para.join(' '), onCite)}</p>)
  }
  return out
}

function inline(text: string, onCite?: (n: number) => void): ReactNode[] {
  // `code`, **bold**, or [n] / [n, m] citations.
  const re = /(`[^`]+`)|(\*\*[^*]+\*\*)|(\[(\d+(?:\s*,\s*\d+)*)\])/g
  const out: ReactNode[] = []
  let last = 0
  for (const m of text.matchAll(re)) {
    const at = m.index ?? 0
    if (at > last) out.push(text.slice(last, at))
    if (m[1]) out.push(<code key={at} className="rounded bg-muted px-1 py-0.5 font-mono text-[0.85em]">{m[1].slice(1, -1)}</code>)
    else if (m[2]) out.push(<strong key={at} className="font-semibold">{m[2].slice(2, -2)}</strong>)
    else if (m[4]) {
      out.push(
        <Fragment key={at}>
          {m[4].split(',').map(s => Number(s.trim())).map(n => (
            <button
              key={n}
              type="button"
              onClick={() => onCite?.(n)}
              aria-label={`Source ${n}`}
              className="mx-0.5 inline-grid h-[18px] min-w-[18px] cursor-pointer place-items-center rounded-[5px] bg-nav-active px-1 align-[1px] text-[10.5px] font-semibold text-nav-icon-active transition-colors hover:bg-nav-ink hover:text-white"
            >
              {n}
            </button>
          ))}
        </Fragment>,
      )
    }
    last = at + m[0].length
  }
  if (last < text.length) out.push(text.slice(last))
  return out
}
