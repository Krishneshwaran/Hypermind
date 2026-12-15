import { CheckCircle2, Loader2 } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { useNavigate, useParams } from 'react-router-dom'
import { useQueryClient } from '@tanstack/react-query'
import { api, errorMessage, session } from '@/api/client'
import { Button } from '@/components/ui/button'
import { Card, CardContent } from '@/components/ui/card'
import { PageHeader } from '../components/common'

/** `/join/:code`: accepts an invitation as the signed-in person. */
export function JoinPage() {
  const { code = '' } = useParams()
  const navigate = useNavigate()
  const qc = useQueryClient()
  const [state, setState] = useState<{ ok: true; name: string; id: string } | { ok: false; message: string } | null>(null)
  const started = useRef(false)
  useEffect(() => {
    if (started.current) return // React strict mode runs effects twice; the code works once
    started.current = true
    api<{ team: { id: string; name: string } }>(`/v1/invites/${encodeURIComponent(code)}/accept`, { method: 'POST', team: false })
      .then(async r => { await qc.invalidateQueries({ queryKey: ['me'] }); session.setTeam(r.team.id); setState({ ok: true, name: r.team.name, id: r.team.id }) })
      .catch(e => setState({ ok: false, message: errorMessage(e) }))
  }, [code, qc])
  return (
    <div className="max-w-xl space-y-5">
      <PageHeader title="Join a team" />
      <Card>
        <CardContent className="space-y-3 pt-5 text-sm">
          {!state && <Loader2 className="size-5 animate-spin" aria-label="Joining" />}
          {state?.ok && <>
            <p className="flex items-center gap-2"><CheckCircle2 className="size-4 text-success" /> You joined <b>{state.name}</b>.</p>
            <Button onClick={() => { navigate('/'); location.reload() }}>Open the team</Button>
          </>}
          {state && !state.ok && <>
            <p className="text-destructive">{state.message}</p>
            <Button variant="outline" onClick={() => navigate('/')}>Back to the library</Button>
          </>}
        </CardContent>
      </Card>
    </div>
  )
}
