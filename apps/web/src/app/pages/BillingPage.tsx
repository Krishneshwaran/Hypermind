import { useMutation, useQuery } from '@tanstack/react-query'
import { CheckCircle2, Loader2 } from 'lucide-react'
import { useSearchParams } from 'react-router-dom'
import { api } from '@/api/client'
import { Button } from '@/components/ui/button'
import { Card, CardContent } from '@/components/ui/card'
import { cn } from '@/lib/utils'
import { ErrorNotice, PageHeader } from '../components/common'
import { useSession } from '../session'

type Plan = { id: string; name: string; description: string; monthly_price_cents: number | null; currency: string; limits: Record<string, number>; features: string[]; purchasable: boolean }
type Meter = { used: number; limit: number | null }
type Billing = {
  plan: { id: string; name: string; monthly_price_cents: number | null }
  status: 'active' | 'trialing' | 'past_due' | 'canceled' | 'incomplete'
  period: { start: string; end: string }
  cancel_at_period_end: boolean
  usage: Record<string, Meter>
  can_manage: boolean
  has_customer: boolean
  provider_configured: boolean
}

const METERS: [string, string, string?][] = [
  ['items_per_month', 'Items saved'], ['ask_per_month', 'Questions asked'], ['video_minutes_per_month', 'Video and audio', 'min'],
  ['mcp_calls_per_month', 'AI-tool lookups'], ['storage_mb', 'Files', 'MB'], ['members', 'People'],
]

const price = (c: number | null, cur: string) => (c === null ? 'Contact us' : c === 0 ? 'Free' : new Intl.NumberFormat(undefined, { style: 'currency', currency: cur.toUpperCase(), maximumFractionDigits: 0 }).format(c / 100) + ' / month')
const limitText = (n: number | undefined, unit = '') => (n === undefined ? '' : n < 0 ? 'Unlimited' : `${n.toLocaleString()}${unit ? ' ' + unit : ''}`)

/** Plan, usage this month, upgrade and manage (docs/18 section 8.3). Payments happen on the provider's hosted page. */
export function BillingPage() {
  const { team } = useSession()
  const [params] = useSearchParams()
  const b = useQuery({ queryKey: ['billing', team.id], queryFn: () => api<Billing>('/v1/billing') })
  const plans = useQuery({ queryKey: ['plans'], queryFn: () => api<{ plans: Plan[] }>('/v1/billing/plans', { team: false }).then(r => r.plans) })
  const go = useMutation({
    mutationFn: (path: string) => api<{ url: string }>(path.split('|')[0], { method: 'POST', body: path.includes('|') ? JSON.stringify({ plan: path.split('|')[1] }) : undefined }),
    onSuccess: r => location.assign(r.url),
  })
  if (b.isPending || plans.isPending) return <Loader2 className="size-5 animate-spin" aria-label="Loading" />
  const bill = b.data
  const period = bill ? `${new Date(bill.period.start).toLocaleDateString()} to ${new Date(bill.period.end).toLocaleDateString()}` : ''
  return (
    <div className="max-w-5xl space-y-5">
      <PageHeader title="Plan and usage" description={team.kind === 'personal' ? 'Your private space.' : team.name} />
      <ErrorNotice error={b.error ?? plans.error ?? go.error} />
      {params.get('checkout') === 'success' && <p role="status" className="flex items-center gap-2 text-sm text-success"><CheckCircle2 className="size-4" /> Thank you. Your plan updates in a moment.</p>}
      {bill?.status === 'past_due' && <p role="alert" className="rounded-md border border-warning/40 bg-warning/10 p-3 text-sm">Your last payment did not go through. Your plan stays active for a few days while we retry. Update your card to keep it.</p>}
      {bill && (
        <Card>
          <CardContent className="space-y-4 pt-5">
            <div className="flex flex-wrap items-center gap-3">
              <div>
                <h2 className="text-lg font-semibold">{bill.plan.name}</h2>
                <p className="text-sm text-muted-foreground">
                  {bill.cancel_at_period_end ? `Ends on ${new Date(bill.period.end).toLocaleDateString()}` : `Month: ${period}`}
                </p>
              </div>
              {bill.can_manage && bill.has_customer && <Button className="ml-auto" variant="outline" size="sm" onClick={() => go.mutate('/v1/billing/portal')} disabled={go.isPending}>Manage payment and invoices</Button>}
            </div>
            <ul className="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
              {METERS.map(([key, label, unit]) => {
                const m = bill.usage[key]
                if (!m) return null
                const pct = m.limit && m.limit > 0 ? Math.min(100, (m.used / m.limit) * 100) : 0
                return (
                  <li key={key} className="space-y-1.5">
                    <div className="flex justify-between text-sm"><span>{label}</span><span className="text-muted-foreground">{Math.round(m.used).toLocaleString()} / {m.limit === null ? 'unlimited' : m.limit.toLocaleString()}{unit && m.limit !== null ? ` ${unit}` : ''}</span></div>
                    <div className="h-1.5 overflow-hidden rounded-full bg-muted" role="progressbar" aria-label={label} aria-valuenow={Math.round(pct)} aria-valuemin={0} aria-valuemax={100}>
                      <div className={cn('h-full rounded-full', pct >= 100 ? 'bg-destructive' : pct >= 80 ? 'bg-warning' : 'bg-nav-ink')} style={{ width: `${pct}%` }} />
                    </div>
                  </li>
                )
              })}
            </ul>
          </CardContent>
        </Card>
      )}
      <div className="grid gap-3 md:grid-cols-2 xl:grid-cols-4">
        {plans.data?.map(p => {
          const current = bill?.plan.id === p.id
          return (
            <Card key={p.id} className={cn(current && 'border-nav-ink')}>
              <CardContent className="flex h-full flex-col gap-3 pt-5">
                <div>
                  <h3 className="font-semibold">{p.name}</h3>
                  <p className="text-lg">{price(p.monthly_price_cents, p.currency)}</p>
                  <p className="mt-1 text-xs text-muted-foreground">{p.description}</p>
                </div>
                <ul className="space-y-1 text-xs text-muted-foreground">
                  <li>{limitText(p.limits.items_per_month)} items a month</li>
                  <li>{limitText(p.limits.storage_mb, 'MB')} of files</li>
                  <li>{limitText(p.limits.video_minutes_per_month, 'min')} of video and audio</li>
                  <li>{limitText(p.limits.members)} people</li>
                  {p.features.map(f => <li key={f} className="flex gap-1"><CheckCircle2 className="mt-0.5 size-3 shrink-0 text-success" /> {f}</li>)}
                </ul>
                <div className="mt-auto pt-2">
                  {current ? <span className="text-sm font-medium">Your plan</span>
                    : p.purchasable && bill?.can_manage && p.monthly_price_cents ? <Button size="sm" className="w-full" onClick={() => go.mutate(`/v1/billing/checkout|${p.id}`)} disabled={go.isPending}>Choose {p.name}</Button>
                    : p.monthly_price_cents === null ? <Button size="sm" variant="outline" className="w-full" asChild><a href="mailto:hello@hypermind.app">Contact us</a></Button>
                    : <span className="text-xs text-muted-foreground">{bill?.can_manage ? 'Online payment is not set up yet.' : 'Ask the team owner to change the plan.'}</span>}
                </div>
              </CardContent>
            </Card>
          )
        })}
      </div>
    </div>
  )
}
