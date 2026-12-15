// Shapes from api/openapi.yaml (hand-written; D9 keeps generation open).

export type ItemType =
  | 'reel' | 'video' | 'social_post' | 'article' | 'docs' | 'skill'
  | 'ui_reference' | 'repo' | 'document' | 'page' | 'unknown'
  | 'audio' | 'note' | 'snippet'
export type ItemStatus = 'queued' | 'processing' | 'ready' | 'failed'

export const ITEM_TYPES: ItemType[] = [
  'article', 'docs', 'page', 'reel', 'video', 'audio', 'note', 'snippet', 'social_post', 'skill', 'ui_reference', 'repo', 'document',
]

export type TeamWithRole = { id: string; name: string; role: 'owner' | 'member'; kind?: 'team' | 'personal' }
export type Me = { user_id: string; display_name: string; teams: TeamWithRole[]; email?: string; email_verified?: boolean; mfa_enabled?: boolean; is_admin?: boolean }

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
  /** When the person saw it (docs/18 section 4); equals created_at for older items. */
  occurred_at: string
  occurred_precision: OccurredPrecision
  cluster: { id: string; label: string } | null
}

export type OccurredPrecision = 'minute' | 'hour' | 'day' | 'month' | 'year' | 'estimated'
export type RecallWhy = { kind: 'meaning' | 'visual' | 'time' | 'kind'; detail: string }
export type RecallResult = SearchResult & { why: RecallWhy[] }
export type RecallInterpreted = {
  query: string; visual: string[]; kinds: string[]; visual_available: boolean
  time: { phrase: string; center: string; spread_days: number } | null
}
export type Granularity = 'day' | 'month' | 'year'
export type NearItem = { item: ItemSummary; offset_seconds: number; relation: 'before' | 'at' | 'after' }
export type NearResult = { at: string; window: string; exact_count: number; items: NearItem[] }
export type DayView = {
  date: string; tz: string; total: number
  hours: { hour: number; items: ItemSummary[] }[]
  previous_day: string | null; next_day: string | null
}

export type Chunk = {
  id: number
  kind: string
  heading: string | null
  content: string
  start_ms: number | null
  end_ms: number | null
  speaker?: string | null
}

export type SourceMeta = {
  creator?: string
  creator_handle?: string
  hashtags?: string[]
  mentions?: string[]
  music?: { track?: string; artist?: string }
  location?: string
  language?: string
  stats?: { views?: number; likes?: number; comments?: number; read_at?: string }
  has_music?: boolean
  speakers?: string[]
  speaker_names?: Record<string, string>
  transcript_provider?: string
  video_provider?: string
  text_kind?: string
  links?: string[]
  filename?: string
}

export type SummaryCard = {
  title?: string
  summary?: string
  key_points?: string[]
  tools?: string[]
  steps?: string[]
  decisions?: string[]
  action_items?: string[]
  topic?: string
}

export type ItemDetail = ItemSummary & {
  note: string | null
  shared_text: string | null
  author: string | null
  published_at: string | null
  duration_ms: number | null
  card: SummaryCard | null
  error: string | null
  source_meta: SourceMeta
  original_url: string | null
  original_type: string | null
  edited_at: string | null
  chunks: Chunk[]
  images: { id: string; role: string; url: string; frame_ms: number | null; ocr_text: string | null; description?: string | null }[]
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
export type Capabilities = {
  providers: LlmProvider[]
  audio: { elevenlabs?: boolean; local?: boolean }
  video: { gemini?: boolean; local?: boolean }
}

export type AudioProvider = 'auto' | 'elevenlabs' | 'local'
export type VideoProvider = 'auto' | 'gemini' | 'local' | 'frames' | 'off'

export type TeamSettings = {
  llm_provider: LlmProviderId | null
  llm_model: string | null
  frame_descriptions: boolean
  audio_provider: AudioProvider
  video_provider: VideoProvider
  summaries: boolean
  keep_video: boolean
  updated_at: string | null
}

export type AskMode = 'answer' | 'compare' | 'checklist' | 'draft' | 'slides' | 'skill'
export type AskSource = { n: number; item: ItemSummary; kind: string; snippet: string; start_ms: number | null }
export type AskResponse = { answer: string; provider: LlmProviderId; model: string; sources: AskSource[] }

export type TimelineDay = { date: string; count: number; types: Record<string, number> }
export type NumberedSource = { n: number; item: ItemSummary }
export type Topic = { id: string; title: string; item_count: number; updated_at: string; cluster_id: string | null }
export type TopicPage = Topic & { body: string; sources: NumberedSource[] }
export type Recap = { id: string; period: 'day' | 'week'; period_start: string; period_end: string; body: string; sources: NumberedSource[] }
export type ReviewCard = {
  id: string; question: string; answer: string; reps: number; due_at: string
  item: { id: string; title: string | null; type: ItemType } | null
}
export type People = {
  creators: { creator: string; handle: string | null; count: number; last_saved: string }[]
  savers: { user_id: string; display_name: string | null; count: number; last_saved: string }[]
}
