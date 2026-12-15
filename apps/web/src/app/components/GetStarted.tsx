import { CheckCircle2, Circle, X } from 'lucide-react'
import { useState } from 'react'
import { Link } from 'react-router-dom'
import { Card, CardContent } from '@/components/ui/card'
import { useSession } from '../session'

const KEY = 'hypermind.getstarted.dismissed'

type Step = { done: boolean; title: string; text: string; to: string; cta: string }

/** A short checklist for new accounts: the first things that make the product click (docs/18 section 8.4). */
export function GetStarted({ itemCount }: { itemCount: number }) {
  const { me, team } = useSession()
  const [hidden, setHidden] = useState(() => localStorage.getItem(KEY) === '1')
  const steps: Step[] = [
    { done: itemCount > 0, title: 'Save your first memory', text: 'A link, a note, a screenshot or a reel.', to: '/save', cta: 'Save something' },
    { done: me.email_verified !== false, title: 'Confirm your email', text: 'So you can reset your password and get recaps.', to: '/settings/account', cta: 'Open account' },
    { done: itemCount >= 3, title: 'Save three things, then try Recall', text: 'Describe one the way you would remember it: how it looked, roughly when.', to: '/recall', cta: 'Try Recall' },
    { done: false, title: 'Install the browser extension', text: 'Save the page you are on with one click.', to: '/settings', cta: 'Get the extension' },
    ...(team.kind === 'team' ? [{ done: false, title: 'Invite a teammate', text: 'A shared memory is better with more than one person.', to: '/settings/team', cta: 'Invite' }] : []),
  ]
  const finished = steps.filter(s => s.done).length
  if (hidden || itemCount > 25) return null
  return (
    <Card>
      <CardContent className="space-y-3 pt-5">
        <div className="flex items-center gap-2">
          <h2 className="text-base font-semibold">Get started</h2>
          <span className="text-xs text-muted-foreground">{finished} of {steps.length}</span>
          <button type="button" aria-label="Hide" className="ml-auto cursor-pointer text-muted-foreground hover:text-foreground" onClick={() => { localStorage.setItem(KEY, '1'); setHidden(true) }}><X className="size-4" /></button>
        </div>
        <ul className="grid gap-2 md:grid-cols-2">
          {steps.map(s => (
            <li key={s.title} className="flex gap-2 text-sm">
              {s.done ? <CheckCircle2 className="mt-0.5 size-4 shrink-0 text-success" /> : <Circle className="mt-0.5 size-4 shrink-0 text-muted-foreground" />}
              <span><b className={s.done ? 'font-medium text-muted-foreground line-through' : 'font-medium'}>{s.title}</b>
                <span className="block text-xs text-muted-foreground">{s.text} {!s.done && <Link to={s.to} className="underline">{s.cta}</Link>}</span></span>
            </li>
          ))}
        </ul>
      </CardContent>
    </Card>
  )
}
