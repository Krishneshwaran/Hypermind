import { useQuery } from '@tanstack/react-query'
import { Brain, CalendarClock, Clock, Eye, KeyRound, Lock, Plug, ScanSearch } from 'lucide-react'
import { Link } from 'react-router-dom'
import { api } from '@/api/client'
import { Button } from '@/components/ui/button'
import { Card, CardContent } from '@/components/ui/card'

type Plan = { id: string; name: string; description: string; monthly_price_cents: number | null; currency: string; limits: Record<string, number>; features: string[] }
const money = (c: number | null, cur: string) => (c === null ? 'Contact us' : c === 0 ? 'Free' : new Intl.NumberFormat(undefined, { style: 'currency', currency: cur.toUpperCase(), maximumFractionDigits: 0 }).format(c / 100) + ' / month')
const lim = (n: number | undefined, unit = '') => (n === undefined ? '' : n < 0 ? 'Unlimited' : `${n.toLocaleString()}${unit ? ' ' + unit : ''}`)

const FAQ: [string, string][] = [
  ['Is my data used to train AI models?', 'No. What you save is used only to run HyperMind for you and the teams you choose. It is not sold, not shown to advertisers and not used for training.'],
  ['Who can see what I save?', 'Your private space is visible only to you. A team space is visible to the people in that team. The operator console that runs the service shows counts and errors, never your content.'],
  ['Can I get my data out, or delete it?', 'Yes, both, yourself, at any time: export everything as Markdown, media and a JSON index, or delete your account and all private data in one step.'],
  ['What can I save?', 'Links, notes, screenshots, files, audio, and (where the site allows it) reels and videos. Imports from browser bookmarks, Pocket, Raindrop, YouTube history and Instagram saved posts keep the original dates.'],
  ['Does it need AI services?', 'Search, recall and time travel work with no AI provider at all. Questions (Ask) and video understanding use a provider your team owner chooses, or local models; nothing is sent to one unless it is switched on.'],
]

/** The public front page: what it is, how it feels, what it costs. No claims we cannot back up. */
export function LandingPage() {
  const plans = useQuery({ queryKey: ['public-plans'], queryFn: () => api<{ plans: Plan[] }>('/v1/billing/plans', { team: false }).then(r => r.plans), staleTime: 600_000, retry: false })
  return (
    <div className="nav-canvas min-h-dvh text-foreground">
      <header className="mx-auto flex max-w-6xl items-center gap-3 px-4 py-4">
        <span className="grid size-9 place-items-center rounded-[10px] bg-nav-ink text-white"><Brain className="size-4" strokeWidth={2.25} /></span>
        <b className="text-base">HyperMind</b>
        <nav className="ml-auto flex items-center gap-2 text-sm">
          <a href="#pricing" className="hidden px-2 underline-offset-4 hover:underline sm:inline">Pricing</a>
          <Button asChild variant="ghost" size="sm"><Link to="/signin" className="no-underline">Sign in</Link></Button>
          <Button asChild size="sm"><Link to="/signup" className="no-underline">Get started free</Link></Button>
        </nav>
      </header>

      <main className="mx-auto max-w-6xl space-y-16 px-4 pb-16">
        <section className="grid items-center gap-8 pt-8 md:grid-cols-2 md:pt-16">
          <div className="space-y-5">
            <h1 className="text-4xl font-semibold tracking-tight md:text-5xl">Remember everything you have ever seen.</h1>
            <p className="text-lg text-muted-foreground">
              HyperMind is your second brain. Save a reel, a page, a screenshot, a note or a recording once. Months later, find it from a
              vague memory, or travel to any date and see what you were looking at.
            </p>
            <div className="flex flex-wrap gap-3">
              <Button asChild size="lg"><Link to="/signup" className="no-underline">Start free</Link></Button>
              <Button asChild size="lg" variant="outline"><a href="#how" className="no-underline">How it works</a></Button>
            </div>
            <p className="text-xs text-muted-foreground">No credit card. Your private space is yours alone.</p>
          </div>
          <Card className="shadow-lg">
            <CardContent className="space-y-4 pt-6" aria-label="Example of a recall question">
              <p className="text-xs text-muted-foreground">Example. You remember only this:</p>
              <p className="rounded-lg border border-border bg-background p-3 text-base">“a black screen with a countdown, about 3 months ago”</p>
              <p className="flex flex-wrap items-center gap-1.5 text-sm text-muted-foreground">
                Understood as:
                <span className="inline-flex items-center gap-1 rounded-full bg-muted px-2 py-0.5 text-xs text-foreground"><Eye className="size-3" /> dark screen</span>
                <span className="inline-flex items-center gap-1 rounded-full bg-muted px-2 py-0.5 text-xs text-foreground"><Eye className="size-3" /> timer</span>
                <span className="inline-flex items-center gap-1 rounded-full bg-muted px-2 py-0.5 text-xs text-foreground"><Clock className="size-3" /> 3 months ago</span>
              </p>
              <div className="flex gap-3 rounded-lg border border-border p-3">
                <div className="grid h-16 w-28 shrink-0 place-items-center rounded-md bg-black font-mono text-lg text-white" aria-hidden>00:10:23</div>
                <div className="text-sm"><b className="font-medium">Product launch reel</b><p className="text-xs text-muted-foreground">Picture: dark screen, timer · Time: seen 1 day from “3 months ago”</p></div>
              </div>
            </CardContent>
          </Card>
        </section>

        <section id="how" className="grid gap-4 md:grid-cols-3">
          {[
            { icon: ScanSearch, title: 'Find it by feel', text: 'Describe how it looked, roughly when you saw it and what kind of thing it was. HyperMind reads the picture, the words and the date together, and shows why each result matched.' },
            { icon: CalendarClock, title: 'Travel in time', text: 'Pick any date and time, years back, and see what you were saving then, or the closest thing to it. Zoom from years down to the hour.' },
            { icon: Plug, title: 'Your AI tools remember too', text: 'Connect OpenCode, Kiro or any MCP tool. Before they write code they look up what you and your team saved, instead of guessing.' },
          ].map(f => (
            <Card key={f.title}><CardContent className="space-y-2 pt-6">
              <span className="grid size-10 place-items-center rounded-xl border border-border bg-muted text-nav-icon"><f.icon className="size-5" /></span>
              <h2 className="text-lg font-semibold">{f.title}</h2><p className="text-sm text-muted-foreground">{f.text}</p>
            </CardContent></Card>
          ))}
        </section>

        <section className="grid gap-6 md:grid-cols-3">
          {[['1', 'Save from anywhere', 'Share sheet, browser extension, a link, a file, a voice note, or import your bookmarks and history with their original dates.'],
            ['2', 'We understand it', 'Text, speech, on-screen words and what each frame looks like are read and stored, together with the picture itself.'],
            ['3', 'Bring it back', 'Search, Recall, Time travel and Ask. Everything is cited, so you can check it.']].map(([n, t, d]) => (
            <div key={n} className="flex gap-3"><span className="grid size-8 shrink-0 place-items-center rounded-full bg-nav-ink text-sm text-white">{n}</span>
              <div><h3 className="font-semibold">{t}</h3><p className="text-sm text-muted-foreground">{d}</p></div></div>
          ))}
        </section>

        <section className="grid items-start gap-6 md:grid-cols-2">
          <div className="space-y-3">
            <h2 className="flex items-center gap-2 text-2xl font-semibold"><Lock className="size-6" /> Private by design</h2>
            <p className="text-muted-foreground">A record of what you have seen is sensitive. So: private by default, nothing used to train AI, no tracking cookies, two-factor sign-in, and every team&apos;s data kept apart and checked by an automated isolation test suite.</p>
          </div>
          <ul className="space-y-2 text-sm">
            {['Export everything, or delete your account and all private data yourself.', 'Two-factor sign-in with an authenticator app, and a list of every device that is signed in.', 'A team space is only seen by its members; you choose who joins.', 'Read the policies in plain words: privacy, terms, security and the full list of companies that touch your data.'].map(t => (
              <li key={t} className="flex gap-2"><KeyRound className="mt-0.5 size-4 shrink-0 text-nav-icon" />{t}</li>))}
          </ul>
        </section>

        <section id="pricing" className="space-y-4">
          <h2 className="text-2xl font-semibold">Pricing</h2>
          {plans.isError && <p className="text-sm text-muted-foreground">Plans are shown once the service is online.</p>}
          <div className="grid gap-3 md:grid-cols-2 xl:grid-cols-4">
            {plans.data?.map(p => (
              <Card key={p.id}><CardContent className="flex h-full flex-col gap-3 pt-6">
                <div><h3 className="font-semibold">{p.name}</h3><p className="text-lg">{money(p.monthly_price_cents, p.currency)}</p><p className="mt-1 text-xs text-muted-foreground">{p.description}</p></div>
                <ul className="space-y-1 text-xs text-muted-foreground">
                  <li>{lim(p.limits.items_per_month)} items a month</li><li>{lim(p.limits.storage_mb, 'MB')} of files</li>
                  <li>{lim(p.limits.video_minutes_per_month, 'min')} of video and audio</li><li>{lim(p.limits.members)} people</li>
                  {p.features.map(f => <li key={f}>{f}</li>)}
                </ul>
                <Button asChild size="sm" variant={p.id === 'free' ? 'default' : 'outline'} className="mt-auto"><Link to="/signup" className="no-underline">{p.monthly_price_cents === null ? 'Talk to us' : 'Start free'}</Link></Button>
              </CardContent></Card>
            ))}
          </div>
          <p className="text-xs text-muted-foreground">Limits apply per month. Going over a limit never deletes anything: it just asks you to upgrade or wait for the reset.</p>
        </section>

        <section className="max-w-3xl space-y-3">
          <h2 className="text-2xl font-semibold">Questions</h2>
          {FAQ.map(([q, a]) => (
            <details key={q} className="rounded-lg border border-border bg-background p-3"><summary className="cursor-pointer font-medium">{q}</summary><p className="mt-2 text-sm text-muted-foreground">{a}</p></details>
          ))}
        </section>
      </main>

      <footer className="border-t border-border bg-background/60">
        <div className="mx-auto flex max-w-6xl flex-wrap items-center gap-4 px-4 py-6 text-xs text-muted-foreground">
          <span>© HyperMind</span>
          <Link to="/privacy" className="underline">Privacy</Link><Link to="/terms" className="underline">Terms</Link><Link to="/security" className="underline">Security</Link><Link to="/subprocessors" className="underline">Sub-processors</Link>
        </div>
      </footer>
    </div>
  )
}
