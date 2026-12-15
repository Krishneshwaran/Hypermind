import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Copy, Loader2, UserMinus } from 'lucide-react'
import { useState, type FormEvent } from 'react'
import { api } from '@/api/client'
import { Button } from '@/components/ui/button'
import { Card, CardContent } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { ErrorNotice, PageHeader } from '../components/common'
import { useSession } from '../session'

type Member = { user_id: string; display_name: string; role: 'owner' | 'member'; joined_at: string; you: boolean }

/** Members of the active team, invitations, roles, leaving (docs/18 section 8.2). */
export function TeamMembersPage() {
  const { team, me } = useSession()
  const qc = useQueryClient()
  const isOwner = team.role === 'owner'
  const personal = team.kind === 'personal'
  const q = useQuery({ queryKey: ['members', team.id], queryFn: () => api<{ members: Member[] }>(`/v1/teams/${team.id}/members`, { team: false }).then(r => r.members) })
  const refresh = () => qc.invalidateQueries({ queryKey: ['members', team.id] })
  const remove = useMutation({
    mutationFn: (id: string) => api<void>(`/v1/teams/${team.id}/members/${id}`, { method: 'DELETE', team: false }),
    onSuccess: (_r, id) => { if (id === me.user_id) location.assign('/'); else void refresh() },
  })
  const role = useMutation({
    mutationFn: (v: { id: string; role: 'owner' | 'member' }) => api<void>(`/v1/teams/${team.id}/members/${v.id}`, { method: 'PATCH', team: false, body: JSON.stringify({ role: v.role }) }),
    onSuccess: refresh,
  })
  const [email, setEmail] = useState('')
  const [link, setLink] = useState<string | null>(null)
  const invite = useMutation({
    mutationFn: () => api<{ url: string }>(`/v1/teams/${team.id}/invites`, { method: 'POST', team: false, body: JSON.stringify(email.trim() ? { email: email.trim() } : {}) }),
    onSuccess: r => { setLink(r.url); setEmail('') },
  })

  if (personal)
    return (
      <div className="space-y-5"><PageHeader title="Team" description="This is your private space. Create a team to share memories with other people." /></div>
    )
  return (
    <div className="max-w-3xl space-y-5">
      <PageHeader title={team.name} description="Who can see and add to this team's memory." />
      {isOwner && (
        <Card>
          <CardContent className="space-y-3 pt-5">
            <h2 className="text-base font-semibold">Invite someone</h2>
            <form className="flex flex-wrap gap-2" onSubmit={(e: FormEvent) => { e.preventDefault(); invite.mutate() }}>
              <Input type="email" value={email} onChange={e => setEmail(e.target.value)} placeholder="Their email (optional: we will send the link)" aria-label="Email" className="max-w-sm" />
              <Button type="submit" size="sm" disabled={invite.isPending}>Create invitation link</Button>
            </form>
            {link && (
              <div className="flex items-center gap-2 text-sm">
                <code className="min-w-0 flex-1 truncate rounded-md border border-border bg-muted px-2 py-1 text-xs">{link}</code>
                <Button size="sm" variant="outline" onClick={() => void navigator.clipboard.writeText(link)}><Copy /> Copy</Button>
              </div>
            )}
            <p className="text-xs text-muted-foreground">The link works once and expires after 7 days.</p>
            <ErrorNotice error={invite.error} />
          </CardContent>
        </Card>
      )}
      <Card>
        <CardContent className="pt-5">
          {q.isPending ? <Loader2 className="size-4 animate-spin" /> : (
            <ul className="divide-y divide-border">
              {q.data?.map(m => (
                <li key={m.user_id} className="flex items-center gap-3 py-2.5 text-sm">
                  <span className="grid size-8 place-items-center rounded-full bg-muted text-xs font-medium">{m.display_name.slice(0, 2).toUpperCase()}</span>
                  <span className="min-w-0 flex-1"><b className="font-medium">{m.display_name}</b>{m.you && <span className="ml-1 text-muted-foreground">(you)</span>}
                    <span className="block text-xs text-muted-foreground">{m.role} · joined {new Date(m.joined_at).toLocaleDateString()}</span></span>
                  {isOwner && !m.you && (
                    <Button size="sm" variant="ghost" onClick={() => role.mutate({ id: m.user_id, role: m.role === 'owner' ? 'member' : 'owner' })}>
                      {m.role === 'owner' ? 'Make member' : 'Make owner'}
                    </Button>
                  )}
                  {(isOwner || m.you) && (
                    <Button size="sm" variant="outline" onClick={() => { if (confirm(m.you ? 'Leave this team?' : `Remove ${m.display_name}?`)) remove.mutate(m.user_id) }}>
                      <UserMinus /> {m.you ? 'Leave' : 'Remove'}
                    </Button>
                  )}
                </li>
              ))}
            </ul>
          )}
          <ErrorNotice error={q.error ?? remove.error ?? role.error} />
        </CardContent>
      </Card>
    </div>
  )
}
