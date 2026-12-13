import { useInfiniteQuery, useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { api } from './client'
import type {
  AskResponse, ItemDetail, ItemList, ItemSummary, ItemType, LlmModel, LlmProvider, LlmProviderId, Me, SearchResult,
  TeamSettings, TeamWithRole,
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

export type LibraryFilter = { types: ItemType[]; status: string | null }

/** Library: newest first. Polls every 3 s while anything is still queued or processing. */
export function useItems(team: string, filter: LibraryFilter) {
  return useInfiniteQuery({
    queryKey: ['items', team, filter],
    initialPageParam: null as string | null,
    queryFn: ({ pageParam }) => {
      const p = new URLSearchParams({ limit: '30' })
      if (filter.types.length) p.set('types', filter.types.join(','))
      if (filter.status) p.set('status', filter.status)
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

export type SaveInput = { url?: string; text?: string; note?: string; tags?: string[]; type_hint?: ItemType }

export function useSaveItem() {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (body: SaveInput) => api<{ item: ItemSummary }>('/v1/items', { method: 'POST', body: JSON.stringify(body) }),
    onSuccess: () => qc.invalidateQueries({ queryKey: ['items'] }),
  })
}

export type SearchMode = 'all' | 'text' | 'image'

export const useSearch = (team: string, q: string, mode: SearchMode, types: ItemType[]) =>
  useQuery({
    queryKey: ['search', team, q, mode, types],
    enabled: q.trim().length > 0,
    queryFn: () => {
      const p = new URLSearchParams({ q, mode, limit: '20' })
      if (types.length) p.set('types', types.join(','))
      return api<{ results: SearchResult[] }>(`/v1/search?${p}`).then(r => r.results)
    },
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
    mutationFn: (body: Omit<TeamSettings, 'updated_at'>) =>
      api<TeamSettings>('/v1/settings', { method: 'PUT', body: JSON.stringify(body) }),
    onSuccess: s => qc.setQueryData(['settings', team], s),
  })
}

export const useLlmProviders = (team: string) =>
  useQuery({
    queryKey: ['llm-providers', team],
    queryFn: () => api<{ providers: LlmProvider[] }>('/v1/llm/providers').then(r => r.providers),
  })

/** Asks the provider live, so it is cached for 5 minutes and not retried on errors. */
export const useLlmModels = (team: string, provider: LlmProviderId | null) =>
  useQuery({
    queryKey: ['llm-models', team, provider],
    enabled: !!provider,
    queryFn: () => api<{ models: LlmModel[] }>(`/v1/llm/providers/${provider}/models`).then(r => r.models),
    staleTime: 5 * 60_000,
    retry: false,
  })

export type AskInput = { question: string; types?: ItemType[]; limit?: number }

export const useAsk = () =>
  useMutation({
    mutationFn: (body: AskInput) => api<AskResponse>('/v1/ask', { method: 'POST', body: JSON.stringify(body) }),
  })
