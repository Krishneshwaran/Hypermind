import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { CheckCircle2, Laptop, Loader2, ShieldCheck } from 'lucide-react'
import { useState, type FormEvent, type ReactNode } from 'react'
import { api, errorMessage } from '@/api/client'
import { Button } from '@/components/ui/button'
import { Card, CardContent } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { timeAgo } from '@/lib/format'
import { ErrorNotice, PageHeader } from '../components/common'
import { useSession } from '../session'

type Device = { id: string; created_at: string; last_used_at: string | null; user_agent: string | null; ip_prefix: string | null; current: boolean }

function Section({ title, description, children }: { title: string; description?: string; children: ReactNode }) {
  return (
    <Card>
      <CardContent className="space-y-3 pt-5">
        <div>
          <h2 className="text-base font-semibold">{title}</h2>
          {description && <p className="text-sm text-muted-foreground">{description}</p>}
        </div>
        {children}
      </CardContent>
    </Card>
  )
}

/** Account security (docs/18 section 8.1): email, password, two-factor, devices, deleting the account. */
export function AccountPage() {
  const { me, signOut } = useSession()
  return (
    <div className="max-w-3xl space-y-5">
      <PageHeader title="Account" description="Your sign-in, your devices, and your data." />
      <EmailSection />
      <PasswordSection />
      <MfaSection enabled={!!me.mfa_enabled} />
      <DevicesSection onAllOut={signOut} />
      <DeleteSection onDeleted={signOut} />
    </div>
  )
}

function EmailSection() {
  const { me } = useSession()
  const resend = useMutation({ mutationFn: () => api<void>('/v1/auth/resend-verification', { method: 'POST', team: false }) })
  if (me.email === undefined) return null
  return (
    <Section title="Email">
      <p className="flex flex-wrap items-center gap-2 text-sm">
        <b>{me.email}</b>
        {me.email_verified ? <span className="inline-flex items-center gap-1 text-success"><CheckCircle2 className="size-4" /> confirmed</span> : <span className="text-warning">not confirmed yet</span>}
      </p>
      {!me.email_verified && (
        <div className="flex items-center gap-3">
          <Button size="sm" variant="outline" disabled={resend.isPending || resend.isSuccess} onClick={() => resend.mutate()}>
            {resend.isSuccess ? 'Sent. Check your inbox.' : 'Send the confirmation email again'}
          </Button>
          <ErrorNotice error={resend.error} />
        </div>
      )}
    </Section>
  )
}

function PasswordSection() {
  const [current, setCurrent] = useState('')
  const [next, setNext] = useState('')
  const m = useMutation({
    mutationFn: () => api<void>('/v1/auth/change-password', { method: 'POST', team: false, body: JSON.stringify({ current_password: current, new_password: next }) }),
    onSuccess: () => { setCurrent(''); setNext('') },
  })
  return (
    <Section title="Password" description="Changing it signs out your other devices.">
      <form className="grid max-w-sm gap-2" onSubmit={(e: FormEvent) => { e.preventDefault(); m.mutate() }}>
        <Input type="password" value={current} onChange={e => setCurrent(e.target.value)} placeholder="Current password" aria-label="Current password" autoComplete="current-password" required />
        <Input type="password" value={next} onChange={e => setNext(e.target.value)} placeholder="New password (10+ characters)" aria-label="New password" autoComplete="new-password" required minLength={10} />
        <div className="flex items-center gap-3">
          <Button type="submit" size="sm" disabled={m.isPending || !current || next.length < 10}>Change password</Button>
          {m.isSuccess && <span className="text-sm text-success">Changed.</span>}
        </div>
        <ErrorNotice error={m.error} />
      </form>
    </Section>
  )
}

function MfaSection({ enabled }: { enabled: boolean }) {
  const qc = useQueryClient()
  const status = useQuery({ queryKey: ['mfa'], queryFn: () => api<{ enabled: boolean; recovery_codes_left: number }>('/v1/auth/mfa', { team: false }) })
  const [setup, setSetup] = useState<{ secret: string; otpauth_url: string } | null>(null)
  const [code, setCode] = useState('')
  const [codes, setCodes] = useState<string[] | null>(null)
  const [password, setPassword] = useState('')
  const [off, setOff] = useState(false)
  const start = useMutation({ mutationFn: () => api<{ secret: string; otpauth_url: string }>('/v1/auth/mfa/setup', { method: 'POST', team: false }), onSuccess: setSetup })
  const enable = useMutation({
    mutationFn: () => api<{ recovery_codes: string[] }>('/v1/auth/mfa/enable', { method: 'POST', team: false, body: JSON.stringify({ code }) }),
    onSuccess: r => { setCodes(r.recovery_codes); setSetup(null); setCode(''); void qc.invalidateQueries({ queryKey: ['mfa'] }); void qc.invalidateQueries({ queryKey: ['me'] }) },
  })
  const disable = useMutation({
    mutationFn: () => api<void>('/v1/auth/mfa/disable', { method: 'POST', team: false, body: JSON.stringify({ password, code }) }),
    onSuccess: () => { setOff(false); setCode(''); setPassword(''); void qc.invalidateQueries({ queryKey: ['mfa'] }); void qc.invalidateQueries({ queryKey: ['me'] }) },
  })
  const on = status.data?.enabled ?? enabled
  return (
    <Section title="Two-factor sign-in" description="A code from an authenticator app (1Password, Google Authenticator, Authy) is needed after your password.">
      {on && !codes && (
        <div className="space-y-2 text-sm">
          <p className="flex items-center gap-2"><ShieldCheck className="size-4 text-success" /> On. {status.data?.recovery_codes_left ?? '?'} recovery codes left.</p>
          {!off ? <Button size="sm" variant="outline" onClick={() => setOff(true)}>Turn off</Button> : (
            <form className="grid max-w-sm gap-2" onSubmit={e => { e.preventDefault(); disable.mutate() }}>
              <Input type="password" value={password} onChange={e => setPassword(e.target.value)} placeholder="Password" aria-label="Password" required />
              <Input value={code} onChange={e => setCode(e.target.value)} placeholder="Code or recovery code" aria-label="Code" required />
              <div className="flex gap-2"><Button type="submit" size="sm" variant="destructive" disabled={disable.isPending}>Turn off</Button><Button type="button" size="sm" variant="ghost" onClick={() => setOff(false)}>Cancel</Button></div>
              <ErrorNotice error={disable.error} />
            </form>
          )}
        </div>
      )}
      {codes && (
        <div className="space-y-2 text-sm">
          <p className="font-medium">Save these recovery codes now. Each works once, and they will not be shown again.</p>
          <pre className="rounded-md border border-border bg-muted p-3 font-mono text-xs">{codes.join('\n')}</pre>
          <Button size="sm" onClick={() => setCodes(null)}>I saved them</Button>
        </div>
      )}
      {!on && !setup && !codes && <Button size="sm" onClick={() => start.mutate()} disabled={start.isPending}>Set up two-factor</Button>}
      {setup && (
        <form className="grid max-w-sm gap-2 text-sm" onSubmit={e => { e.preventDefault(); enable.mutate() }}>
          <p>Add this key to your authenticator app (choose “enter a setup key”), then type the 6-digit code it shows.</p>
          <code className="break-all rounded-md border border-border bg-muted p-2 text-xs">{setup.secret}</code>
          <a href={setup.otpauth_url} className="text-xs underline">Open in an authenticator on this device</a>
          <Input value={code} onChange={e => setCode(e.target.value)} placeholder="123456" aria-label="Code" inputMode="numeric" autoComplete="one-time-code" required />
          <Button type="submit" size="sm" disabled={enable.isPending || code.trim().length < 6}>Turn on</Button>
          <ErrorNotice error={enable.error} />
        </form>
      )}
      <ErrorNotice error={start.error} />
    </Section>
  )
}

function DevicesSection({ onAllOut }: { onAllOut: () => void }) {
  const qc = useQueryClient()
  const q = useQuery({ queryKey: ['devices'], queryFn: () => api<{ sessions: Device[] }>('/v1/auth/sessions', { team: false }).then(r => r.sessions) })
  const revoke = useMutation({ mutationFn: (id: string) => api<void>(`/v1/auth/sessions/${id}`, { method: 'DELETE', team: false }), onSuccess: () => qc.invalidateQueries({ queryKey: ['devices'] }) })
  const all = useMutation({ mutationFn: () => api<void>('/v1/auth/logout-all', { method: 'POST', team: false }), onSuccess: onAllOut })
  return (
    <Section title="Devices" description="Where you are signed in. Sign out any you do not recognise.">
      {q.isPending ? <Loader2 className="size-4 animate-spin" /> : (
        <ul className="divide-y divide-border">
          {q.data?.map(d => (
            <li key={d.id} className="flex items-center gap-3 py-2 text-sm">
              <Laptop className="size-4 shrink-0 text-nav-icon" />
              <span className="min-w-0 flex-1">
                <span className="block truncate">{d.user_agent ?? 'Unknown device'}{d.current && <b className="ml-2 text-xs text-success">this device</b>}</span>
                <span className="block text-xs text-muted-foreground">{d.ip_prefix ?? 'unknown network'} · active {timeAgo(d.last_used_at ?? d.created_at)} · signed in {new Date(d.created_at).toLocaleDateString()}</span>
              </span>
              {!d.current && <Button size="sm" variant="outline" onClick={() => revoke.mutate(d.id)} disabled={revoke.isPending}>Sign out</Button>}
            </li>
          ))}
        </ul>
      )}
      <ErrorNotice error={q.error ?? revoke.error ?? all.error} />
      <Button size="sm" variant="outline" onClick={() => all.mutate()} disabled={all.isPending}>Sign out everywhere</Button>
    </Section>
  )
}

function DeleteSection({ onDeleted }: { onDeleted: () => void }) {
  const [open, setOpen] = useState(false)
  const [password, setPassword] = useState('')
  const [confirm, setConfirm] = useState('')
  const del = useMutation({
    mutationFn: () => api<void>('/v1/me', { method: 'DELETE', team: false, body: JSON.stringify({ password, confirm }) }),
    onSuccess: onDeleted,
  })
  return (
    <Section title="Delete account" description="Erases your account and everything in your private spaces: items, passages, frames, vectors and files. This cannot be undone. Items you saved into shared teams stay with those teams.">
      {!open ? <Button size="sm" variant="destructive" onClick={() => setOpen(true)}>Delete my account…</Button> : (
        <form className="grid max-w-sm gap-2" onSubmit={e => { e.preventDefault(); del.mutate() }}>
          <Input type="password" value={password} onChange={e => setPassword(e.target.value)} placeholder="Password" aria-label="Password" required />
          <Input value={confirm} onChange={e => setConfirm(e.target.value)} placeholder="Type: delete my account" aria-label="Confirmation" required />
          <div className="flex gap-2">
            <Button type="submit" size="sm" variant="destructive" disabled={del.isPending || confirm !== 'delete my account' || !password}>Delete everything</Button>
            <Button type="button" size="sm" variant="ghost" onClick={() => setOpen(false)}>Cancel</Button>
          </div>
          {del.error && <p role="alert" className="text-sm text-destructive">{errorMessage(del.error)}</p>}
        </form>
      )}
    </Section>
  )
}
