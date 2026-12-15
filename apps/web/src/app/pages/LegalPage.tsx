import { marked } from 'marked'
import { Link, useLocation } from 'react-router-dom'
import privacy from '../../../../../docs/legal/privacy-policy.md?raw'
import security from '../../../../../docs/legal/security.md?raw'
import subprocessors from '../../../../../docs/legal/subprocessors.md?raw'
import terms from '../../../../../docs/legal/terms-of-service.md?raw'

const DOCS: Record<string, { title: string; md: string }> = {
  '/privacy': { title: 'Privacy Policy', md: privacy },
  '/terms': { title: 'Terms of Service', md: terms },
  '/security': { title: 'Security', md: security },
  '/subprocessors': { title: 'Sub-processors', md: subprocessors },
}

/** Policy pages, rendered from docs/legal at build time. The text is our own, bundled with the app (never user input). */
export function LegalPage() {
  const { pathname } = useLocation()
  const doc = DOCS[pathname]
  if (!doc) return null
  const html = marked.parse(doc.md, { async: false, gfm: true }) as string
  return (
    <div className="nav-canvas min-h-dvh p-4">
      <article className="legal mx-auto max-w-3xl space-y-4 rounded-2xl border border-border bg-background p-6 text-sm leading-relaxed">
        <p role="note" className="rounded-md border border-warning/40 bg-warning/10 p-3 text-xs">
          Draft text, not yet in force. It will be reviewed by a lawyer and finalised before HyperMind is offered to the public.
        </p>
        <nav className="flex flex-wrap gap-3 text-xs">
          {Object.entries(DOCS).map(([to, d]) => <Link key={to} to={to} className={to === pathname ? 'font-semibold underline' : 'underline'}>{d.title}</Link>)}
          <Link to="/" className="ml-auto underline">Back to HyperMind</Link>
        </nav>
        <div dangerouslySetInnerHTML={{ __html: html }} />
      </article>
    </div>
  )
}

export const isLegalPath = (p: string) => p in DOCS
