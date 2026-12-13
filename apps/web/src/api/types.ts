// Shapes from api/openapi.yaml (hand-written; D9 keeps generation open).

export type ItemType =
  | 'reel' | 'video' | 'social_post' | 'article' | 'docs' | 'skill'
  | 'ui_reference' | 'repo' | 'document' | 'page' | 'unknown'
export type ItemStatus = 'queued' | 'processing' | 'ready' | 'failed'

export const ITEM_TYPES: ItemType[] = [
  'article', 'docs', 'page', 'reel', 'video', 'social_post', 'skill', 'ui_reference', 'repo', 'document',
]

export type TeamWithRole = { id: string; name: string; role: 'owner' | 'member' }
export type Me = { user_id: string; display_name: string; teams: TeamWithRole[] }

export type ItemSummary = {
  id: string
  type: ItemType
  status: ItemStatus
  extraction_status: 'full' | 'partial' | 'failed' | null
  title: string | null
  source_domain: string | null
  url: string | null
  thumbnail_url: string | null
  summary: string | null
  tags: string[]
  saved_by: { user_id: string; display_name: string }
  created_at: string
  cluster: { id: string; label: string } | null
}

export type Chunk = {
  id: number
  kind: string
  heading: string | null
  content: string
  start_ms: number | null
  end_ms: number | null
}

export type ItemDetail = ItemSummary & {
  note: string | null
  shared_text: string | null
  author: string | null
  published_at: string | null
  error: string | null
  chunks: Chunk[]
  images: { id: string; role: string; url: string; frame_ms: number | null; ocr_text: string | null }[]
  collections: { id: string; name: string }[]
}

export type ItemList = { items: ItemSummary[]; next_cursor: string | null }

export type SearchResult = {
  item: ItemSummary
  score: number
  match: { kind: string; snippet: string; chunk_id: number | null; image_id: string | null; start_ms: number | null }
}

export type ApiErrorBody = { error: { code: string; message: string; details: Record<string, unknown> } }

export type LlmProviderId = 'openai' | 'anthropic' | 'gemini' | 'ollama'
export type LlmProvider = { id: LlmProviderId; label: string; configured: boolean }
export type LlmModel = { id: string; label: string }

export type TeamSettings = {
  llm_provider: LlmProviderId | null
  llm_model: string | null
  frame_descriptions: boolean
  updated_at: string | null
}

export type AskSource = { n: number; item: ItemSummary; kind: string; snippet: string; start_ms: number | null }
export type AskResponse = { answer: string; provider: LlmProviderId; model: string; sources: AskSource[] }