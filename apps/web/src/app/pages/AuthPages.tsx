import { Brain, CheckCircle2, Loader2 } from 'lucide-react'
import { useEffect, useRef, useState, type FormEvent, type ReactNode } from 'react'
import { useQuery } from '@tanstack/react-query'
import { Link, useLocation, useNavigate, useSearchParams } from 'react-router-dom'
import { ApiError, api, errorMessage, session } from '@/api/client'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { LandingPage } from './LandingPage'
import { LegalPage, isLegalPath } from './LegalPage'

type LoginResponse = { token: string; expires_at: string }

function AuthCard({ title, description, children, footer }: { title: string; description?: string; children: ReactNode; footer?: ReactNode }) {
  return (
    <div className="nav-canvas grid min-h-dvh place-items-center p-4">
      <Card className="w-full max-w-sm">
        <CardHeader className="flex-col items-start gap-3">
          <span className="grid size-9 place-items-center rounded-[10px] bg-nav-ink text-white">
            <Brain className="size-4" strokeWidth={2.25} />
          </span>
          <div className="space-y-1.5">
            <CardTitle>{title}</CardTitle>
            {description && <CardDescription>{description}</CardDescription>}
          </div>
        </CardHeader>
        <CardContent className="space-y-4">
          {children}
          {footer && <p className="text-center text-sm text-muted-foreground">{footer}</p>}
        </CardContent>
      </Card>
    </div>
  )
}

function Submit({ busy, disabled, children }: { busy: boolean; disabled?: boolean; children: ReactNode }) {
  return (
    <Button type="submit" className="w-full" disabled={busy || disabled}>
      {busy && <Loader2 className="animate-spin" />} {children}
    </Button>
  )
}

const Err = ({ text }: { text: string | null }) => (text ? <p role="alert" className="text-sm text-destructive">{text}</p> : null)

function OAuthButtons() {
  const q = useQuery({ queryKey: ['oauth-providers'], queryFn: () => api<{ providers: { id: string; name: string }[] }>('/v1/auth/oauth/providers', { team: false }).then(r => r.providers), staleTime: 300_000 })
  const [error, setError] = useState<string | null>(null)
  if (!q.data?.length) return null
  async function go(id: string) {
    setError(null)
    try {
      const r = await api<{ url: string }>(`/v1/auth/oauth/${id}/start`, { team: false })
      location.assign(r.url)
    } catch (e) {
      setError(errorMessage(e))
    }
  }
  return (
    <div className="space-y-2">
      <p className="text-center text-xs text-muted-foreground">or</p>
      {q.data.map(p => <Button key={p.id} type="button" variant="outline" className="w-full" onClick={() => go(p.id)}>Continue with {p.name}</Button>)}
      <Err text={error} />
    </div>
  )
}

/** The page the provider sends the browser back to: finishes the sign-in with the code and state in the address. */
function OAuthCallback({ onSignedIn }: { onSignedIn: () => void }) {
  const provider = useLocation().pathname.split('/').pop() ?? ''
  const [params] = useSearchParams()
  const navigate = useNavigate()
  const [error, setError] = useState<string | null>(params.get('error') ? 'The sign-in was cancelled.' : null)
  const [needCode, setNeedCode] = useState(false)
  const [code, setCode] = useState('')
  const [busy, setBusy] = useState(false)
  const started = useRef(false)
  const finish = async (mfa?: string) => {
    setBusy(true)
    setError(null)
    try {
      const r = await api<LoginResponse>(`/v1/auth/oauth/${provider}/callback`, { method: 'POST', team: false, body: JSON.stringify({ code: params.get('code'), state: params.get('state'), ...(mfa ? { mfa_code: mfa } : {}) }) })
      session.setToken(r.token)
      navigate('/', { replace: true })
      onSignedIn()
    } catch (err) {
      session.clear()
      if (err instanceof ApiError && err.code === 'mfa_required') setNeedCode(true)
      else setError(errorMessage(err))
    } finally {
      setBusy(false)
    }
  }
  useEffect(() => {
    if (started.current || !params.get('code') || error) return
    started.current = true // the code works once, and React runs effects twice in development
    void finish()
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])
  return (
    <AuthCard title="Signing you in" footer={<Link to="/signin" className="underline">Back to sign in</Link>}>
      {error && <Err text={error} />}
      {needCode ? (
        <form className="space-y-3" onSubmit={(e: FormEvent) => { e.preventDefault(); void finish(code.trim()) }}>
          <p className="text-sm">Enter the 6-digit code from your authenticator app, or a recovery code.</p>
          <Input value={code} onChange={e => setCode(e.target.value)} placeholder="123456" aria-label="Code" autoComplete="one-time-code" inputMode="numeric" autoFocus required />
          <Submit busy={busy} disabled={!code.trim()}>Verify and sign in</Submit>
        </form>
      ) : !error && <Loader2 className="size-5 animate-spin" aria-label="Signing in" />}
    </AuthCard>
  )
}

/** What a signed-out person sees: sign in, create an account, forgot / reset password, verify email. */
export function AuthFlow({ onSignedIn }: { onSignedIn: () => void }) {
  const { pathname } = useLocation()
  if (isLegalPath(pathname)) return <LegalPage />
  if (pathname === '/') return <LandingPage />
  if (pathname.startsWith('/auth/callback/')) return <OAuthCallback onSignedIn={onSignedIn} />
  if (pathname === '/signup') return <SignUp onSignedIn={onSignedIn} />
  if (pathname === '/forgot-password') return <Forgot />
  if (pathname === '/reset-password') return <Reset />
  if (pathname === '/verify-email') return <VerifyEmail />
  return <SignIn onSignedIn={onSignedIn} />
}

function SignIn({ onSignedIn }: { onSignedIn: () => void }) {
  const navigate = useNavigate()
  const [email, setEmail] = useState('')
  const [password, setPassword] = useState('')
  const [code, setCode] = useState('')
  const [needCode, setNeedCode] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)

  async function submit(e: FormEvent) {
    e.preventDefault()
    setBusy(true)
    setError(null)
    try {
      const r = await api<LoginResponse>('/v1/auth/login', {
        method: 'POST', team: false,
        body: JSON.stringify({ email: email.trim(), password, ...(needCode ? { code: code.trim() } : {}) }),
      })
      session.setToken(r.token)
      navigate('/', { replace: true })
      onSignedIn()
    } catch (err) {
      session.clear()
      if (err instanceof ApiError && err.code === 'mfa_required') setNeedCode(true)
      else if (err instanceof ApiError && err.status === 401 && !needCode) setError('Wrong email or password.')
      else setError(errorMessage(err))
    } finally {
      setBusy(false)
    }
  }

  return (
    <AuthCard title="Sign in to HyperMind" description={needCode ? 'Enter the 6-digit code from your authenticator app, or a recovery code.' : 'Everything you have seen, in one place.'}
      footer={<>New here? <Link to="/signup" className="underline">Create an account</Link></>}>
      <form onSubmit={submit} className="space-y-3">
        <Input type="email" value={email} onChange={e => setEmail(e.target.value)} placeholder="Email" aria-label="Email" autoComplete="email" autoFocus required readOnly={needCode} />
        <Input type="password" value={password} onChange={e => setPassword(e.target.value)} placeholder="Password" aria-label="Password" autoComplete="current-password" required readOnly={needCode} />
        {needCode && <Input value={code} onChange={e => setCode(e.target.value)} placeholder="123456" aria-label="Code" autoComplete="one-time-code" inputMode="numeric" autoFocus required />}
        <Err text={error} />
        <Submit busy={busy} disabled={!email.trim() || !password || (needCode && !code.trim())}>{needCode ? 'Verify and sign in' : 'Sign in'}</Submit>
        {!needCode && <p className="text-right text-xs"><Link to="/forgot-password" className="text-muted-foreground underline">Forgot your password?</Link></p>}
      </form>
      {!needCode && <OAuthButtons />}
    </AuthCard>
  )
}

function SignUp({ onSignedIn }: { onSignedIn: () => void }) {
  const navigate = useNavigate()
  const [name, setName] = useState('')
  const [email, setEmail] = useState('')
  const [password, setPassword] = useState('')
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  async function submit(e: FormEvent) {
    e.preventDefault()
    setBusy(true)
    setError(null)
    try {
      const r = await api<LoginResponse>('/v1/auth/signup', { method: 'POST', team: false, body: JSON.stringify({ email: email.trim(), password, display_name: name.trim() }) })
      session.setToken(r.token)
      navigate('/', { replace: true })
      onSignedIn()
    } catch (err) {
      session.clear()
      setError(errorMessage(err))
    } finally {
      setBusy(false)
    }
  }
  return (
    <AuthCard title="Create your account" description="A private space for everything you see, plus teams when you want them." footer={<>Have an account? <Link to="/signin" className="underline">Sign in</Link></>}>
      <form onSubmit={submit} className="space-y-3">
        <Input value={name} onChange={e => setName(e.target.value)} placeholder="Your name" aria-label="Name" autoComplete="name" autoFocus required maxLength={80} />
        <Input type="email" value={email} onChange={e => setEmail(e.target.value)} placeholder="Email" aria-label="Email" autoComplete="email" required />
        <Input type="password" value={password} onChange={e => setPassword(e.target.value)} placeholder="Password (10+ characters)" aria-label="Password" autoComplete="new-password" required minLength={10} />
        <p className="text-xs text-muted-foreground">Use a long phrase you can remember. Short or common passwords are refused.</p>
        <Err text={error} />
        <p className="text-xs text-muted-foreground">By creating an account you agree to the <Link to="/terms" className="underline">Terms</Link> and the <Link to="/privacy" className="underline">Privacy Policy</Link>.</p>
        <Submit busy={busy} disabled={!name.trim() || !email.trim() || password.length < 10}>Create account</Submit>
      </form>
      <OAuthButtons />
    </AuthCard>
  )
}

function Forgot() {
  const [email, setEmail] = useState('')
  const [sent, setSent] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  async function submit(e: FormEvent) {
    e.preventDefault()
    setBusy(true)
    setError(null)
    try {
      await api('/v1/auth/forgot-password', { method: 'POST', team: false, body: JSON.stringify({ email: email.trim() }) })
      setSent(true)
    } catch (err) {
      setError(errorMessage(err))
    } finally {
      setBusy(false)
    }
  }
  return (
    <AuthCard title="Reset your password" footer={<Link to="/signin" className="underline">Back to sign in</Link>}>
      {sent ? (
        <p className="text-sm">If an account exists for <b>{email}</b>, a link to choose a new password is on its way. It works for one hour.</p>
      ) : (
        <form onSubmit={submit} className="space-y-3">
          <Input type="email" value={email} onChange={e => setEmail(e.target.value)} placeholder="Email" aria-label="Email" autoComplete="email" autoFocus required />
          <Err text={error} />
          <Submit busy={busy} disabled={!email.trim()}>Send reset link</Submit>
        </form>
      )}
    </AuthCard>
  )
}

function Reset() {
  const [params] = useSearchParams()
  const token = params.get('token') ?? ''
  const navigate = useNavigate()
  const [password, setPassword] = useState('')
  const [done, setDone] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  async function submit(e: FormEvent) {
    e.preventDefault()
    setBusy(true)
    setError(null)
    try {
      await api('/v1/auth/reset-password', { method: 'POST', team: false, body: JSON.stringify({ token, new_password: password }) })
      setDone(true)
    } catch (err) {
      setError(errorMessage(err))
    } finally {
      setBusy(false)
    }
  }
  return (
    <AuthCard title="Choose a new password" description="You will be signed out on every device.">
      {done ? (
        <div className="space-y-3 text-sm">
          <p className="flex items-center gap-2"><CheckCircle2 className="size-4 text-success" /> Password changed.</p>
          <Button className="w-full" onClick={() => navigate('/signin')}>Sign in</Button>
        </div>
      ) : !token ? (
        <p className="text-sm text-destructive">This link is incomplete. Ask for a new reset email.</p>
      ) : (
        <form onSubmit={submit} className="space-y-3">
          <Input type="password" value={password} onChange={e => setPassword(e.target.value)} placeholder="New password (10+ characters)" aria-label="New password" autoComplete="new-password" autoFocus required minLength={10} />
          <Err text={error} />
          <Submit busy={busy} disabled={password.length < 10}>Change password</Submit>
        </form>
      )}
    </AuthCard>
  )
}

/** The link in the verification email; works signed in or out. */
export function VerifyEmail() {
  const [params] = useSearchParams()
  const token = params.get('token') ?? ''
  const [state, setState] = useState<'working' | 'ok' | 'bad'>('working')
  useEffect(() => {
    let live = true
    api('/v1/auth/verify-email', { method: 'POST', team: false, body: JSON.stringify({ token }) })
      .then(() => live && setState('ok'))
      .catch(() => live && setState('bad'))
    return () => { live = false }
  }, [token])
  return (
    <AuthCard title="Email confirmation">
      {state === 'working' && <Loader2 className="size-5 animate-spin" aria-label="Checking" />}
      {state === 'ok' && <p className="flex items-center gap-2 text-sm"><CheckCircle2 className="size-4 text-success" /> Your email is confirmed.</p>}
      {state === 'bad' && <p className="text-sm text-destructive">This link is invalid or has expired. Open the app and ask for a new one.</p>}
      <Button asChild className="w-full"><Link to="/" className="no-underline">Continue</Link></Button>
    </AuthCard>
  )
}
