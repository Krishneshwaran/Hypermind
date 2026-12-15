import { useInfiniteQuery, useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { api } from './client'
import type {
  AskMode, AskResponse, Capabilities, DayView, Granularity, ItemDetail, OccurredPrecision, RecallInterpreted, RecallResult, ItemList, ItemSummary, ItemType, LlmModel, LlmProviderId, Me, NearResult, People,
  Recap, ReviewCard, SearchResult, TeamSettings, TeamWithRole, TimelineDay, Topic, TopicPage,
} from './types'

export const useMe = (enabled = true) =>
  useQuery({ queryKey: ['me'], queryFn: () => api<Me>('/v1/me', { team: false }), enabled, retry: false })

export function useCreateTeam() {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (body: { name: string; display_name: string }) =>
      api<{ team: TeamWithRole }>('/v1/teams', { method: 'POST', team: false, body: JSON.stringify(body) }),
    onSuccess: () => qc.invalidateQueries({ queryKey: ['me'] }),
  })
}

/** "My mind": the caller's private space (docs/17 section 7.1). */
export function usePersonalSpace() {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: () => api<{ space: TeamWithRole }>('/v1/spaces/personal', { method: 'POST', team: false }).then(r => r.space),
    onSuccess: () => qc.invalidateQueries({ queryKey: ['me'] }),
  })
}

export type LibraryFilter = {
  types: ItemType[]
  status: string | null
  since?: string
  until?: string
  creator?: string
  hashtag?: string
  saved_by?: string
  tag?: string
}

function filterParams(f: LibraryFilter): URLSearchParams {
  const p = new URLSearchParams()
  if (f.types.length) p.set('types', f.types.join(','))
  if (f.status) p.set('status', f.status)
  for (const k of ['since', 'until', 'creator', 'hashtag', 'saved_by', 'tag'] as const) if (f[k]) p.set(k, f[k]!)
  return p
}

/** Library: newest first. Polls every 3 s while anything is still queued or processing. */
export function useItems(team: string, filter: LibraryFilter, enabled = true) {
  return useInfiniteQuery({
    queryKey: ['items', team, filter],
    enabled,
    initialPageParam: null as string | null,
    queryFn: ({ pageParam }) => {
      const p = filterParams(filter)
      p.set('limit', '30')
      if (pageParam) p.set('cursor', pageParam)
      return api<ItemList>(`/v1/items?${p}`)
    },
    getNextPageParam: last => last.next_cursor,
    refetchInterval: q =>
      q.state.data?.pages.some(pg => pg.items.some(i => i.status === 'queued' || i.status === 'processing')) ? 3000 : false,
  })
}

export const useItem = (team: string, id: string) =>
  useQuery({
    queryKey: ['item', team, id],
    queryFn: () => api<{ item: ItemDetail }>(`/v1/items/${id}`).then(r => r.item),
    refetchInterval: q => (q.state.data && ['queued', 'processing'].includes(q.state.data.status) ? 3000 : false),
  })

export const useSimilar = (team: string, id: string, enabled: boolean) =>
  useQuery({
    queryKey: ['similar', team, id],
    enabled,
    queryFn: () => api<{ items: ItemSummary[] }>(`/v1/items/${id}/similar?limit=6`).then(r => r.items),
    staleTime: 5 * 60_000,
  })

export const useEdits = (team: string, id: string, enabled: boolean) =>
  useQuery({
    queryKey: ['edits', team, id],
    enabled,
    retry: false,
    queryFn: () => api<{ edits: { edited_by: string; edited_at: string; old_text: string }[] }>(`/v1/items/${id}/edits`).then(r => r.edits),
  })

export type SaveInput = { url?: string; text?: string; upload_id?: string; note?: string; tags?: string[]; type_hint?: ItemType }

export function useSaveItem() {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (body: SaveInput) => api<{ item: ItemSummary }>('/v1/items', { method: 'POST', body: JSON.stringify(body) }),
    onSuccess: () => qc.invalidateQueries({ queryKey: ['items'] }),
  })
}

export type ItemPatch = {
  note?: string | null
  tags?: string[]
  title?: string
  text?: string
  speaker_names?: Record<string, string>
  /** When the person saw it (docs/18 section 4.2). */
  occurred_at?: string
  occurred_precision?: OccurredPrecision
  time_zone?: string
}

export function useUpdateItem(team: string, id: string) {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (body: ItemPatch) => api<{ item: ItemSummary }>(`/v1/items/${id}`, { method: 'PATCH', body: JSON.stringify(body) }),
    onSuccess: () => {
      void qc.invalidateQueries({ queryKey: ['item', team, id] })
      void qc.invalidateQueries({ queryKey: ['items'] })
      void qc.invalidateQueries({ queryKey: ['edits', team, id] })
    },
  })
}

export function useDeleteItem() {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (id: string) => api<void>(`/v1/items/${id}`, { method: 'DELETE' }),
    onSuccess: () => qc.invalidateQueries({ queryKey: ['items'] }),
  })
}

export const useShareItem = (id: string) =>
  useMutation({
    mutationFn: (teamId: string) =>
      api<{ item: ItemSummary }>(`/v1/items/${id}/share`, { method: 'POST', body: JSON.stringify({ team_id: teamId }) }),
  })

export const markOpened = (id: string) => api<void>(`/v1/items/${id}/opened`, { method: 'POST' }).catch(() => {})

/** Uploads a file through the API, then marks it complete (docs/16 sections 6-7). */
export async function uploadFile(file: File | Blob, filename: string, onProgress?: (s: string) => void): Promise<string> {
  const type = (file.type || 'application/octet-stream').split(';')[0]
  onProgress?.('Preparing upload…')
  const t = await api<{ upload_id: string }>('/v1/uploads', {
    method: 'POST',
    body: JSON.stringify({ filename, content_type: type, size_bytes: file.size }),
  })
  onProgress?.('Uploading…')
  await api<void>(`/v1/uploads/${t.upload_id}/content`, { method: 'PUT', body: file, headers: { 'Content-Type': type } })
  await api(`/v1/uploads/${t.upload_id}/complete`, { method: 'POST' })
  return t.upload_id
}

export type SearchMode = 'all' | 'text' | 'image'
export type SearchFilters = { types: ItemType[]; since?: string; until?: string; creator?: string; hashtag?: string }

export const useSearch = (team: string, q: string, mode: SearchMode, types: ItemType[], extra: Omit<SearchFilters, 'types'> = {}) =>
  useQuery({
    queryKey: ['search', team, q, mode, types, extra],
    enabled: q.trim().length > 0,
    queryFn: () => {
      const p = new URLSearchParams({ q, mode, limit: '20' })
      if (types.length) p.set('types', types.join(','))
      for (const [k, v] of Object.entries(extra)) if (v) p.set(k, v)
      return api<{ results: SearchResult[] }>(`/v1/search?${p}`).then(r => r.results)
    },
    staleTime: 60_000,
  })

/** Find something from a vague memory: picture, rough time, kind of thing, a few words (docs/18 section 5). */
export const useRecall = (team: string, q: string) =>
  useQuery({
    queryKey: ['recall', team, q],
    enabled: q.trim().length > 0,
    queryFn: () => api<{ interpreted: RecallInterpreted; results: RecallResult[] }>(`/v1/recall?${new URLSearchParams({ q, limit: '12' })}`),
    staleTime: 60_000,
  })

export type TokenInfo = { id: string; name: string; prefix: string; created_at: string; last_used_at: string | null }

export const useTokens = (team: string) =>
  useQuery({ queryKey: ['tokens', team], queryFn: () => api<{ tokens: TokenInfo[] }>('/v1/tokens').then(r => r.tokens) })

export function useCreateToken() {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (name: string) => api<{ id: string; token: string }>('/v1/tokens', { method: 'POST', body: JSON.stringify({ name }) }),
    onSuccess: () => qc.invalidateQueries({ queryKey: ['tokens'] }),
  })
}

export function useRevokeToken() {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (id: string) => api<void>(`/v1/tokens/${id}`, { method: 'DELETE' }),
    onSuccess: () => qc.invalidateQueries({ queryKey: ['tokens'] }),
  })
}

// ------------------------------------------------------------------ AI answers and settings (D1)

export const useSettings = (team: string) =>
  useQuery({ queryKey: ['settings', team], queryFn: () => api<TeamSettings>('/v1/settings') })

export function useSaveSettings(team: string) {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (body: Partial<Omit<TeamSettings, 'updated_at'>> & Pick<TeamSettings, 'llm_provider' | 'llm_model' | 'frame_descriptions'>) =>
      api<TeamSettings>('/v1/settings', { method: 'PUT', body: JSON.stringify(body) }),
    onSuccess: s => qc.setQueryData(['settings', team], s),
  })
}

export const useCapabilities = (team: string) =>
  useQuery({ queryKey: ['llm-providers', team], queryFn: () => api<Capabilities>('/v1/llm/providers') })

export const useLlmProviders = (team: string) => {
  const q = useCapabilities(team)
  return { ...q, data: q.data?.providers }
}

/** Asks the provider live, so it is cached for 5 minutes and not retried on errors. */
export const useLlmModels = (team: string, provider: LlmProviderId | null) =>
  useQuery({
    queryKey: ['llm-models', team, provider],
    enabled: !!provider,
    queryFn: () => api<{ models: LlmModel[] }>(`/v1/llm/providers/${provider}/models`).then(r => r.models),
    staleTime: 5 * 60_000,
    retry: false,
  })

export type AskInput = {
  question: string
  types?: ItemType[]
  limit?: number
  since?: string
  until?: string
  creator?: string
  hashtag?: string
  item_ids?: string[]
  mode?: AskMode
}

export const useAsk = () =>
  useMutation({
    mutationFn: (body: AskInput) => api<AskResponse>('/v1/ask', { method: 'POST', body: JSON.stringify(body) }),
  })

// ------------------------------------------------------------------ library (docs/17)

/** The viewer's IANA time zone, so "a day" matches their calendar (daylight saving included). */
export const LOCAL_TZ = Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC'

export const useTimeline = (team: string, since: string, until: string, granularity: Granularity = 'day') =>
  useQuery({
    queryKey: ['timeline', team, since, until, granularity],
    queryFn: () => {
      const p = new URLSearchParams({ since, until, tz: LOCAL_TZ, granularity })
      return api<{ days: TimelineDay[] }>(`/v1/timeline?${p}`).then(r => r.days)
    },
  })

/** The items closest in time to a wall-clock moment ("2023-02-13T10:00"), read in the viewer's zone. */
export const useTimeNear = (team: string, local: string | null) =>
  useQuery({
    queryKey: ['timeline-near', team, local],
    enabled: !!local,
    queryFn: () => api<NearResult>(`/v1/timeline/near?${new URLSearchParams({ local: `${local}:00`, tz: LOCAL_TZ, limit: '12' })}`),
  })

export const useTimelineDay = (team: string, date: string) =>
  useQuery({
    queryKey: ['timeline-day', team, date],
    queryFn: () => api<DayView>(`/v1/timeline/day?${new URLSearchParams({ date, tz: LOCAL_TZ })}`),
  })

export const usePeople = (team: string) => useQuery({ queryKey: ['people', team], queryFn: () => api<People>('/v1/people') })

export const useTopics = (team: string) =>
  useQuery({ queryKey: ['topics', team], queryFn: () => api<{ topics: Topic[] }>('/v1/topics').then(r => r.topics) })

export const useTopic = (team: string, id: string) =>
  useQuery({ queryKey: ['topic', team, id], queryFn: () => api<{ topic: TopicPage }>(`/v1/topics/${id}`).then(r => r.topic) })

export const useRecaps = (team: string, period: 'day' | 'week') =>
  useQuery({
    queryKey: ['recaps', team, period],
    queryFn: () => api<{ recaps: Recap[] }>(`/v1/recaps?period=${period}`).then(r => r.recaps),
  })

export const useResurface = (team: string) =>
  useQuery({
    queryKey: ['resurface', team],
    queryFn: () => api<{ on_this_day: ItemSummary[]; never_opened: ItemSummary[]; rediscover: ItemSummary[] }>('/v1/resurface'),
    staleTime: 10 * 60_000,
  })

export const useReview = (team: string) =>
  useQuery({ queryKey: ['review', team], queryFn: () => api<{ cards: ReviewCard[]; due: number; total: number }>('/v1/review') })

export function useGrade(team: string) {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: ({ id, grade }: { id: string; grade: 'again' | 'hard' | 'good' | 'easy' }) =>
      api<{ due_at: string }>(`/v1/review/${id}`, { method: 'POST', body: JSON.stringify({ grade }) }),
    onSuccess: () => qc.invalidateQueries({ queryKey: ['review', team] }),
  })
}

export function useForgetRange() {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (body: { since: string; until: string; only_mine: boolean }) =>
      api<{ deleted: number }>('/v1/forget', { method: 'POST', body: JSON.stringify(body) }),
    onSuccess: () => qc.invalidateQueries(),
  })
}

export function useImport() {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (body: { content: string; tags: string[] }) =>
      api<{ found: number; created: number; with_times: number; duplicates: number; invalid: number; skipped: number; stopped_by_quota: string | null }>('/v1/import', {
        method: 'POST',
        body: JSON.stringify(body),
      }),
    onSuccess: () => qc.invalidateQueries({ queryKey: ['items'] }),
  })
}

export const useInbound = (team: string) =>
  useQuery({
    queryKey: ['inbound', team],
    retry: false,
    queryFn: () => api<{ address: string | null; configured: boolean }>('/v1/inbound'),
  })
