import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { Loader2 } from 'lucide-react'
import { useMemo, useState } from 'react'
import { BrowserRouter, Link, Navigate, Route, Routes } from 'react-router-dom'
import { ApiError, api, session } from '@/api/client'
import { useMe } from '@/api/hooks'
import { Button } from '@/components/ui/button'
import { ErrorNotice } from './components/common'
import { Shell } from './components/Shell'
import { AskPage } from './pages/AskPage'
import { ItemPage } from './pages/ItemPage'
import { PeoplePage, RecapsPage, ReviewPage, TopicPage, TopicsPage } from './pages/KnowledgePages'
import { RecallPage } from './pages/RecallPage'
import { TimelinePage } from './pages/TimelinePage'
import { LibraryPage } from './pages/LibraryPage'
import { MapPage } from './pages/MapPage'
import { SavePage } from './pages/SavePage'
import { SearchPage } from './pages/SearchPage'
import { SettingsPage } from './pages/SettingsPage'
import { AuthFlow, VerifyEmail } from './pages/AuthPages'
import { AccountPage } from './pages/AccountPage'
import { AdminPage } from './pages/AdminPage'
import { LegalPage } from './pages/LegalPage'
import { BillingPage } from './pages/BillingPage'
import { JoinPage } from './pages/JoinPage'
import { TeamMembersPage } from './pages/TeamMembersPage'
import { TeamSetupPage } from './pages/TeamSetupPage'
import { TokensPage } from './pages/TokensPage'
import { SessionContext, type AppSession } from './session'

function NotFoundPage() {
  return (
    <div className="flex min-h-[60vh] flex-col items-center justify-center gap-4 text-center">
      <h1 className="text-2xl font-semibold">Page not found</h1>
      <Button asChild>
        <Link to="/" className="no-underline">Back to library</Link>
      </Button>
    </div>
  )
}

function Gate() {
  const [signedIn, setSignedIn] = useState(() => !!session.token())
  const [teamId, setTeamId] = useState(() => session.team())
  const me = useMe(signedIn)

  const signOut = () => {
    // End the server session too; ignore failures (the local token is cleared either way).
    void api<void>('/v1/auth/logout', { method: 'POST', team: false }).catch(() => {})
    session.clear()
    setSignedIn(false)
    setTeamId(null)
  }

  const value = useMemo<AppSession | null>(() => {
    if (!me.data || me.data.teams.length === 0) return null
    const team = me.data.teams.find(t => t.id === teamId) ?? me.data.teams[0]
    session.setTeam(team.id)
    return {
      me: me.data,
      team,
      setTeam: id => {
        session.setTeam(id)
        setTeamId(id)
      },
      signOut,
    }
  }, [me.data, teamId])

  if (!signedIn || (me.error instanceof ApiError && me.error.status === 401)) {
    return <AuthFlow onSignedIn={() => { setSignedIn(true); void me.refetch() }} />
  }
  if (me.isPending) {
    return (
      <div className="nav-canvas grid min-h-dvh place-items-center">
        <Loader2 className="size-6 animate-spin text-nav-icon" aria-label="Loading" />
      </div>
    )
  }
  if (me.error) return <div className="p-6"><ErrorNotice error={me.error} /></div>
  if (!value) return <TeamSetupPage onSignOut={signOut} />

  return (
    <SessionContext.Provider value={value}>
      <Routes>
        {['signin', 'signup'].map(p => <Route key={p} path={p} element={<Navigate to="/" replace />} />)}
        {['privacy', 'terms', 'security', 'subprocessors'].map(p => <Route key={p} path={p} element={<LegalPage />} />)}
        {/* For the Android app's WebView: the map without the sidebar and top bar. */}
        <Route path="embed/map" element={<div className="min-h-dvh bg-background p-2"><MapPage /></div>} />
        <Route element={<Shell />}>
          <Route index element={<LibraryPage />} />
          <Route path="save" element={<SavePage />} />
          <Route path="search" element={<SearchPage />} />
          <Route path="recall" element={<RecallPage />} />
          <Route path="ask" element={<AskPage />} />
          <Route path="timeline" element={<TimelinePage />} />
          <Route path="topics" element={<TopicsPage />} />
          <Route path="topics/:id" element={<TopicPage />} />
          <Route path="recaps" element={<RecapsPage />} />
          <Route path="review" element={<ReviewPage />} />
          <Route path="people" element={<PeoplePage />} />
          <Route path="map" element={<MapPage />} />
          <Route path="items/:id" element={<ItemPage />} />
          <Route path="settings" element={<SettingsPage />} />
          <Route path="settings/account" element={<AccountPage />} />
          <Route path="settings/billing" element={<BillingPage />} />
          <Route path="admin" element={<AdminPage />} />
          <Route path="settings/team" element={<TeamMembersPage />} />
          <Route path="join/:code" element={<JoinPage />} />
          <Route path="verify-email" element={<VerifyEmail />} />
          <Route path="settings/tokens" element={<TokensPage />} />
          <Route path="*" element={<NotFoundPage />} />
        </Route>
      </Routes>
    </SessionContext.Provider>
  )
}

export function App() {
  const [client] = useState(
    () => new QueryClient({ defaultOptions: { queries: { staleTime: 30_000, retry: 1, refetchOnWindowFocus: false } } }),
  )
  return (
    <QueryClientProvider client={client}>
      <BrowserRouter>
        <Gate />
      </BrowserRouter>
    </QueryClientProvider>
  )
}