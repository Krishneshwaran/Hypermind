import {
  BookOpen, Brain, CalendarDays, ChevronsUpDown, CreditCard, GraduationCap, Library, Lock, LogOut, Map, Newspaper, PlusCircle, Search,
  Settings, Shield, Sparkles, Users,
} from 'lucide-react'
import type { ComponentType } from 'react'
import { NavLink, useNavigate } from 'react-router-dom'
import { usePersonalSpace } from '@/api/hooks'
import { cn } from '@/lib/utils'
import { useSession } from '../session'

type NavItem = { to: string; label: string; icon: ComponentType<{ className?: string; strokeWidth?: number }> }

const SECTIONS: { title: string; items: NavItem[] }[] = [
  {
    title: 'Capture',
    items: [
      { to: '/', label: 'Library', icon: Library },
      { to: '/save', label: 'Save', icon: PlusCircle },
      { to: '/timeline', label: 'Time travel', icon: CalendarDays },
    ],
  },
  {
    title: 'Recall',
    items: [
      { to: '/search', label: 'Search', icon: Search },
      { to: '/recall', label: 'Recall', icon: Brain },
      { to: '/ask', label: 'Ask', icon: Sparkles },
      { to: '/map', label: 'Map', icon: Map },
      { to: '/people', label: 'People', icon: Users },
    ],
  },
  {
    title: 'Knowledge',
    items: [
      { to: '/topics', label: 'Topics', icon: BookOpen },
      { to: '/recaps', label: 'Recaps', icon: Newspaper },
      { to: '/review', label: 'Review', icon: GraduationCap },
    ],
  },
]

function initials(name: string) {
  return name.split(/\s+/).filter(Boolean).slice(0, 2).map(p => p[0]?.toUpperCase() ?? '').join('') || '?'
}

const spaceName = (t: { name: string; kind?: string }) => (t.kind === 'personal' ? 'My mind (private)' : t.name)

/** Navigation panel in the TMM style: space switcher, sections, settings and account foot. */
export function Sidebar({ onNavigate }: { onNavigate?: () => void }) {
  const { me, team, setTeam, signOut } = useSession()
  const personal = usePersonalSpace()
  const navigate = useNavigate()
  const hasPersonal = me.teams.some(t => t.kind === 'personal')

  function pick(value: string) {
    if (value === '__personal') {
      personal.mutate(undefined, { onSuccess: s => { setTeam(s.id); navigate('/') } })
      return
    }
    setTeam(value)
  }

  const link = (item: NavItem) => (
    <li key={item.to}>
      <NavLink
        to={item.to}
        end={item.to === '/' || item.to === '/settings'}
        onClick={onNavigate}
        className={({ isActive }) =>
          cn('flex h-9 w-full items-center gap-2.5 rounded-[10px] px-2.5 text-sm no-underline transition-colors',
            isActive ? 'bg-nav-active font-medium text-nav-icon-active' : 'text-nav-foreground hover:bg-nav-hover')}
      >
        <item.icon className="size-[18px] shrink-0" strokeWidth={1.75} />
        {item.label}
      </NavLink>
    </li>
  )

  return (
    <div className="flex h-full w-[260px] shrink-0 flex-col overflow-hidden rounded-2xl border border-nav-border bg-nav-surface">
      <div className="flex shrink-0 items-center gap-2.5 px-3 pt-3">
        <span className="grid size-8 shrink-0 place-items-center rounded-[9px] bg-nav-ink text-white">
          {team.kind === 'personal' ? <Lock className="size-4" strokeWidth={2.25} /> : <Brain className="size-4" strokeWidth={2.25} />}
        </span>
        <div className="min-w-0 flex-1">
          <p className="truncate text-sm font-semibold text-nav-foreground">HyperMind</p>
          <label className="relative flex items-center">
            <span className="sr-only">Active space</span>
            <select
              value={team.id}
              onChange={e => pick(e.target.value)}
              disabled={personal.isPending}
              className="w-full cursor-pointer appearance-none truncate bg-transparent pr-5 text-xs text-nav-muted-strong outline-none"
            >
              {me.teams.map(t => <option key={t.id} value={t.id}>{spaceName(t)}</option>)}
              {!hasPersonal && <option value="__personal">+ My mind (private space)</option>}
            </select>
            <ChevronsUpDown className="pointer-events-none absolute right-0 size-3.5 text-nav-muted" />
          </label>
        </div>
      </div>

      <nav className="mt-3 min-h-0 flex-1 space-y-3 overflow-y-auto px-3" aria-label="Primary">
        {SECTIONS.map(s => (
          <div key={s.title}>
            <p className="px-1.5 pb-1 text-xs font-medium text-nav-muted">{s.title}</p>
            <ul className="space-y-0.5">{s.items.map(link)}</ul>
          </div>
        ))}
        <ul className="space-y-0.5 border-t border-nav-border pt-3">{link({ to: '/settings', label: 'Settings', icon: Settings })}{link({ to: '/settings/team', label: team.kind === 'personal' ? 'Teams' : 'Members', icon: Users })}{link({ to: '/settings/billing', label: 'Plan and usage', icon: CreditCard })}{link({ to: '/settings/account', label: 'Account & security', icon: Lock })}{me.is_admin && link({ to: '/admin', label: 'Operator console', icon: Shield })}</ul>
      </nav>

      <div className="shrink-0 px-3 pb-3">
        <div className="flex items-center gap-2.5 rounded-xl border border-nav-border p-2">
          <span className="grid size-8 shrink-0 place-items-center rounded-full bg-nav-active text-[11px] font-semibold text-nav-foreground">
            {initials(me.display_name)}
          </span>
          <span className="min-w-0 flex-1">
            <span className="block truncate text-sm font-medium text-nav-foreground">{me.display_name}</span>
            <span className="block truncate text-xs text-nav-muted">{team.kind === 'personal' ? 'Private space' : team.role === 'owner' ? 'Team owner' : 'Member'}</span>
          </span>
          <button type="button" onClick={signOut} aria-label="Sign out" title="Sign out"
            className="grid size-8 shrink-0 cursor-pointer place-items-center rounded-[9px] text-nav-icon transition-colors hover:bg-nav-hover hover:text-nav-foreground">
            <LogOut className="size-4" strokeWidth={1.75} />
          </button>
        </div>
      </div>
    </div>
  )
}
