import { Brain, ChevronsUpDown, Library, LogOut, Map, PlusCircle, Search, Settings, Sparkles } from 'lucide-react'
import type { ComponentType } from 'react'
import { NavLink } from 'react-router-dom'
import { cn } from '@/lib/utils'
import { useSession } from '../session'

type NavItem = { to: string; label: string; icon: ComponentType<{ className?: string; strokeWidth?: number }>; soon?: boolean }

const NAV: NavItem[] = [
  { to: '/', label: 'Library', icon: Library },
  { to: '/save', label: 'Save', icon: PlusCircle },
  { to: '/search', label: 'Search', icon: Search },
  { to: '/ask', label: 'Ask', icon: Sparkles },
  { to: '/map', label: 'Map', icon: Map },
  { to: '/settings', label: 'Settings', icon: Settings },
]

function initials(name: string) {
  return name.split(/\s+/).filter(Boolean).slice(0, 2).map(p => p[0]?.toUpperCase() ?? '').join('') || '?'
}

/** Navigation panel in the TMM style: team header, sections, account foot. */
export function Sidebar({ onNavigate }: { onNavigate?: () => void }) {
  const { me, team, setTeam, signOut } = useSession()
  return (
    <div className="flex h-full w-[260px] shrink-0 flex-col overflow-hidden rounded-2xl border border-nav-border bg-nav-surface">
      <div className="flex shrink-0 items-center gap-2.5 px-3 pt-3">
        <span className="grid size-8 shrink-0 place-items-center rounded-[9px] bg-nav-ink text-white">
          <Brain className="size-4" strokeWidth={2.25} />
        </span>
        <div className="min-w-0 flex-1">
          <p className="truncate text-sm font-semibold text-nav-foreground">HyperMind</p>
          {me.teams.length > 1 ? (
            <label className="relative flex items-center">
              <span className="sr-only">Active team</span>
              <select
                value={team.id}
                onChange={e => setTeam(e.target.value)}
                className="w-full cursor-pointer appearance-none truncate bg-transparent pr-5 text-xs text-nav-muted-strong outline-none"
              >
                {me.teams.map(t => (
                  <option key={t.id} value={t.id}>
                    {t.name}
                  </option>
                ))}
              </select>
              <ChevronsUpDown className="pointer-events-none absolute right-0 size-3.5 text-nav-muted" />
            </label>
          ) : (
            <p className="truncate text-xs text-nav-muted-strong">{team.name}</p>
          )}
        </div>
      </div>

      <nav className="mt-4 min-h-0 flex-1 overflow-y-auto px-3" aria-label="Primary">
        <p className="px-1.5 pb-1 text-xs font-medium text-nav-muted">Workspace</p>
        <ul className="space-y-0.5">
          {NAV.map(item => (
            <li key={item.to}>
              {item.soon ? (
                <span
                  aria-disabled="true"
                  className="flex h-9 w-full items-center gap-2.5 rounded-[10px] px-2.5 text-sm text-nav-muted"
                >
                  <item.icon className="size-[18px] shrink-0" strokeWidth={1.75} />
                  <span className="flex-1">{item.label}</span>
                  <span className="rounded-full border border-nav-border px-1.5 text-[10px]">soon</span>
                </span>
              ) : (
                <NavLink
                  to={item.to}
                  end={item.to === '/'}
                  onClick={onNavigate}
                  className={({ isActive }) =>
                    cn(
                      'flex h-9 w-full items-center gap-2.5 rounded-[10px] px-2.5 text-sm no-underline transition-colors',
                      isActive ? 'bg-nav-active font-medium text-nav-icon-active' : 'text-nav-foreground hover:bg-nav-hover',
                    )
                  }
                >
                  <item.icon className="size-[18px] shrink-0" strokeWidth={1.75} />
                  {item.label}
                </NavLink>
              )}
            </li>
          ))}
        </ul>
      </nav>

      <div className="shrink-0 px-3 pb-3">
        <div className="flex items-center gap-2.5 rounded-xl border border-nav-border p-2">
          <span className="grid size-8 shrink-0 place-items-center rounded-full bg-nav-active text-[11px] font-semibold text-nav-foreground">
            {initials(me.display_name)}
          </span>
          <span className="min-w-0 flex-1">
            <span className="block truncate text-sm font-medium text-nav-foreground">{me.display_name}</span>
            <span className="block truncate text-xs text-nav-muted">{team.role === 'owner' ? 'Team owner' : 'Member'}</span>
          </span>
          <button
            type="button"
            onClick={signOut}
            aria-label="Sign out"
            title="Sign out"
            className="grid size-8 shrink-0 cursor-pointer place-items-center rounded-[9px] text-nav-icon transition-colors hover:bg-nav-hover hover:text-nav-foreground"
          >
            <LogOut className="size-4" strokeWidth={1.75} />
          </button>
        </div>
      </div>
    </div>
  )
}