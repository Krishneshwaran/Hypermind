import { useState } from 'react'
import { Link, Outlet } from 'react-router-dom'
import { useSession } from '../session'
import { Sidebar } from './Sidebar'
import { Topbar } from './Topbar'

/** App shell from the TMM workspace: grid canvas, floating nav panel, rounded content card. */
export function Shell() {
  const { me } = useSession()
  const [open, setOpen] = useState(false)
  return (
    <div className="nav-canvas flex h-dvh gap-2 p-2 text-foreground">
      <aside className="hidden shrink-0 lg:block">
        <Sidebar />
      </aside>
      {open && (
        <div className="fixed inset-0 z-40 lg:hidden" role="dialog" aria-modal="true" aria-label="Navigation">
          <button type="button" aria-label="Close navigation" className="absolute inset-0 bg-black/20" onClick={() => setOpen(false)} />
          <div className="relative h-full p-2">
            <Sidebar onNavigate={() => setOpen(false)} />
          </div>
        </div>
      )}
      <div className="flex min-w-0 flex-1 flex-col overflow-hidden rounded-2xl border border-nav-border bg-background">
        <Topbar onOpenSidebar={() => setOpen(true)} />
        {me.email_verified === false && (
          <p role="status" className="border-b border-border bg-warning/10 px-4 py-2 text-sm">
            Confirm your email address ({me.email}) to keep your account safe. We sent you a link.{' '}
            <Link to="/settings/account" className="underline">Send it again</Link>
          </p>
        )}
        <main className="flex-1 overflow-y-auto p-4 lg:px-6 lg:pt-[22px] lg:pb-6">
          <Outlet />
        </main>
      </div>
    </div>
  )
}