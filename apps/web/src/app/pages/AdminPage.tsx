import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Loader2 } from 'lucide-react'
import { useState } from 'react'
import { api } from '@/api/client'
import { Button } from '@/components/ui/button'
import { Card, CardContent } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { timeAgo } from '@/lib/format'
import { ErrorNotice, PageHeader } from '../components/common'

type Overview = {
  users: number; signups_7d: number; teams: number; personal_spaces: number
  items_by_status: Record<string, number>
  queue: { oldest_waiting_seconds: number | null; failed_24h: number }
  signups_by_day: { date: string; count: number }[]
  subscriptions?: { plan: string; count: number; monthly_cents: number | null }[]
  mrr_cents?: number; past_due?: number; emails_failed_24h?: number
  usage_this_month?: Record<string, number>
}
type AdminUser = { id: string; email: string; display_name: string; created_at: string; email_verified: boolean; mfa: boolean; last_login_at: string | null; spaces: number; items_saved: number }
type Failure = { item_id: string; team_id: string; type: string; domain: string | null; error: string | null; at: string; attempts: number }

const Stat = ({ label, value, hint }: { label: string; value: string | number; hint?: string }) => (
  <Card><CardContent className="pt-5"><p className="text-xs text-muted-foreground">{label}</p><p className="text-2xl font-semibold">{value}</p>{hint && <p className="text-xs text-muted-foreground">{hint}</p>}</CardContent></Card>
)

/** Operator console: health, money, accounts, failures. Never shows saved content. */
export function AdminPage() {
  const qc = useQueryClient()
  const o = useQuery({ queryKey: ['admin-overview'], queryFn: () => api<Overview>('/v1/admin/overview', { team: false }), refetchInterval: 30_000 })
  const [q, setQ] = useState('')
  const users = useQuery({ queryKey: ['admin-users', q], queryFn: () => api<{ users: AdminUser[] }>(`/v1/admin/users?q=${encodeURIComponent(q)}`, { team: false }).then(r => r.users) })
  const fails = useQuery({ queryKey: ['admin-failures'], queryFn: () => api<{ failures: Failure[] }>('/v1/admin/failures', { team: false }).then(r => r.failures) })
  const retry = useMutation({ mutationFn: (id: string) => api<void>(`/v1/admin/items/${id}/retry`, { method: 'POST', team: false }), onSuccess: () => qc.invalidateQueries({ queryKey: ['admin-failures'] }) })
  const [grant, setGrant] = useState({ team: '', plan: 'pro', days: '30', reason: '' })
  const give = useMutation({
    mutationFn: () => api<void>(`/v1/admin/teams/${grant.team.trim()}/plan`, { method: 'POST', team: false, body: JSON.stringify({ plan: grant.plan, days: Number(grant.days), reason: grant.reason }) }),
    onSuccess: () => setGrant(g => ({ ...g, team: '', reason: '' })),
  })
  const d = o.data
  const wait = d?.queue.oldest_waiting_seconds
  return (
    <div className="space-y-5">
      <PageHeader title="Operator console" description="Health, money and accounts. Saved content is never shown here." />
      <ErrorNotice error={o.error} />
      {!d ? <Loader2 className="size-5 animate-spin" /> : (
        <>
          <div className="grid gap-3 sm:grid-cols-2 lg:grid-cols-4">
            <Stat label="People" value={d.users} hint={`${d.signups_7d} new in 7 days`} />
            <Stat label="Teams / private spaces" value={`${d.teams} / ${d.personal_spaces}`} />
            <Stat label="Waiting to be processed" value={(d.items_by_status.queued ?? 0) + (d.items_by_status.processing ?? 0)} hint={wait ? `oldest ${Math.round(wait / 60)} min` : 'queue is empty'} />
            <Stat label="Failed in 24 h" value={d.queue.failed_24h} />
            {d.mrr_cents !== undefined && <Stat label="Monthly recurring revenue" value={(d.mrr_cents / 100).toLocaleString(undefined, { style: 'currency', currency: 'USD' })} hint={`${d.past_due ?? 0} past due`} />}
            {d.emails_failed_24h !== undefined && <Stat label="Emails not sent (24 h)" value={d.emails_failed_24h} />}
            {d.subscriptions?.map(s => <Stat key={s.plan} label={`${s.plan} subscriptions`} value={s.count} />)}
          </div>
          {d.usage_this_month && <p className="text-sm text-muted-foreground">This month: {Object.entries(d.usage_this_month).map(([k, v]) => `${Math.round(v).toLocaleString()} ${k.replace('_', ' ')}`).join(' · ') || 'nothing yet'}</p>}
        </>
      )}
      <Card><CardContent className="space-y-3 pt-5">
        <h2 className="text-base font-semibold">Accounts</h2>
        <Input value={q} onChange={e => setQ(e.target.value)} placeholder="Search by email" aria-label="Search accounts" className="max-w-sm" />
        <ErrorNotice error={users.error} />
        <div className="overflow-x-auto"><table className="w-full text-left text-sm">
          <thead className="text-xs text-muted-foreground"><tr><th className="py-1 pr-3">Email</th><th className="pr-3">Joined</th><th className="pr-3">Confirmed</th><th className="pr-3">2FA</th><th className="pr-3">Last sign-in</th><th className="pr-3">Items</th></tr></thead>
          <tbody>{users.data?.map(u => (
            <tr key={u.id} className="border-t border-border"><td className="py-1.5 pr-3">{u.email}<span className="block text-xs text-muted-foreground">{u.display_name}</span></td><td className="pr-3">{new Date(u.created_at).toLocaleDateString()}</td><td className="pr-3">{u.email_verified ? 'yes' : 'no'}</td><td className="pr-3">{u.mfa ? 'yes' : 'no'}</td><td className="pr-3">{u.last_login_at ? timeAgo(u.last_login_at) : 'never'}</td><td className="pr-3">{u.items_saved}</td></tr>
          ))}</tbody></table></div>
      </CardContent></Card>
      <Card><CardContent className="space-y-3 pt-5">
        <h2 className="text-base font-semibold">Failed items</h2>
        <ErrorNotice error={fails.error ?? retry.error} />
        {fails.data?.length === 0 && <p className="text-sm text-muted-foreground">Nothing has failed.</p>}
        <ul className="divide-y divide-border">{fails.data?.map(f => (
          <li key={f.item_id} className="flex items-center gap-3 py-2 text-sm"><span className="min-w-0 flex-1"><b className="font-medium">{f.type}</b>{f.domain && ` · ${f.domain}`}<span className="block truncate text-xs text-muted-foreground">{f.error ?? 'no message'} · {timeAgo(f.at)} · {f.attempts} tries</span></span>
            <Button size="sm" variant="outline" disabled={retry.isPending} onClick={() => retry.mutate(f.item_id)}>Retry</Button></li>))}</ul>
      </CardContent></Card>
      <Card><CardContent className="space-y-3 pt-5">
        <h2 className="text-base font-semibold">Give a plan without payment</h2>
        <form className="grid max-w-xl gap-2 sm:grid-cols-2" onSubmit={e => { e.preventDefault(); give.mutate() }}>
          <Input value={grant.team} onChange={e => setGrant({ ...grant, team: e.target.value })} placeholder="Space id (uuid)" aria-label="Space id" required className="sm:col-span-2" />
          <select value={grant.plan} onChange={e => setGrant({ ...grant, plan: e.target.value })} aria-label="Plan" className="h-9 rounded-md border border-border bg-background px-2 text-sm"><option>pro</option><option>team</option><option>business</option><option>free</option></select>
          <Input type="number" min={1} max={365} value={grant.days} onChange={e => setGrant({ ...grant, days: e.target.value })} aria-label="Days" />
          <Input value={grant.reason} onChange={e => setGrant({ ...grant, reason: e.target.value })} placeholder="Reason (kept in the audit log)" aria-label="Reason" required minLength={5} className="sm:col-span-2" />
          <div className="flex items-center gap-3 sm:col-span-2"><Button type="submit" size="sm" disabled={give.isPending}>Grant</Button>{give.isSuccess && <span className="text-sm text-success">Done.</span>}</div>
        </form>
        <ErrorNotice error={give.error} />
      </CardContent></Card>
    </div>
  )
}
