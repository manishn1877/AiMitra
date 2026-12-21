// Typed wrappers over the Tauri commands added in AiMitra 0.4 (see src-tauri/src/hub*.rs).
import { invoke } from '@tauri-apps/api/core'

// ---------------------------------------------------------------- providers
export type ProviderKind = 'openai_compat' | 'ollama' | 'anthropic' | 'gemini'

export interface ProviderView {
  id: string
  name: string
  kind: ProviderKind
  baseUrl: string
  enabled: boolean
  extraHeaders: Record<string, string>
  hasApiKey: boolean
  /** The on-device llama.cpp engine; cannot be edited. */
  builtin?: boolean
}

export interface ProviderInput {
  id: string
  name: string
  kind: ProviderKind
  baseUrl: string
  enabled: boolean
  extraHeaders: Record<string, string>
  /** Empty or missing keeps the stored key. */
  apiKey?: string
  clearKey?: boolean
}

export interface ConnectionStatus {
  ok: boolean
  latencyMs: number
  message: string
  modelCount: number
}

export interface ModelInfo {
  id: string
  name: string
  providerId: string
  contextLength?: number | null
  supportsVision?: boolean | null
  sizeBytes?: number | null
}

export interface ProviderModels {
  providerId: string
  models: ModelInfo[]
  error: string | null
}

export interface GenParams {
  temperature?: number
  topP?: number
  maxTokens?: number
  topK?: number
  seed?: number
  presencePenalty?: number
  frequencyPenalty?: number
  stop?: string[]
}

// ------------------------------------------------------------ conversations
export interface Folder {
  id: string
  name: string
  parentId: string | null
  sort: number
  createdAt: number
}

export interface Conversation {
  id: string
  title: string
  folderId: string | null
  pinned: boolean
  archived: boolean
  projectId: string | null
  personaId: string | null
  modelRef: string | null
  createdAt: number
  updatedAt: number
  currentMessageId: string | null
  summary: string | null
  summaryUpto: string | null
}

export interface Source {
  id: number
  documentId: string
  title: string
  page: number | null
  snippet: string
}

export interface MessageMeta {
  timing?: { tokens?: number | null; tokensPerSecond?: number | null; generationMs?: number; firstTokenMs?: number | null; retries?: number }
  sources?: Source[]
  stopped?: boolean
  providerId?: string
  attachments?: { name: string; text: string }[]
  images?: { mime: string; base64: string }[]
}

export interface Message {
  id: string
  conversationId: string
  parentId: string | null
  role: 'user' | 'assistant' | 'system' | 'tool'
  content: string
  model: string | null
  createdAt: number
  meta: MessageMeta
}

export interface PathItem extends Message {
  siblingIds: string[]
  siblingIndex: number
}

export interface SearchResult {
  conversation: Conversation
  snippet: string
}

export interface Persona {
  id: string
  name: string
  description: string
  systemPrompt: string
  params: GenParams
  modelRef: string | null
  createdAt: number
  updatedAt: number
}

export interface PersonaInput {
  id?: string
  name: string
  description?: string
  systemPrompt?: string
  params?: GenParams
  modelRef?: string | null
}

// -------------------------------------------------------------------- chat
export interface SendArgs {
  requestId: string
  /** Skills picked for this message with /name. */
  skillNames?: string[]
  conversationId?: string | null
  parentId?: string | null
  asRoot?: boolean
  content?: string
  attachments?: { name: string; text: string }[]
  images?: { mime: string; base64: string }[]
  providerId: string
  model: string
  personaId?: string | null
  params?: GenParams
  useMemory?: boolean
  documentIds?: string[] | null
  docScopes?: string[]
  projectId?: string | null
  folderId?: string | null
  regenerateOf?: string | null
  now?: string
  promptOverride?: string | null
}

export interface ChatOutcome {
  text: string
  promptTokens: number | null
  completionTokens: number | null
  durationMs: number
  tokensPerSecond: number | null
  firstTokenMs?: number | null
  retries?: number
  stopped: boolean
}

export interface Memory {
  id: string
  scope: string
  kind: 'fact' | 'preference' | 'project' | 'instruction'
  content: string
  source: 'user' | 'suggested'
  status: 'active' | 'pending'
  pinned: boolean
  enabled: boolean
  createdAt: number
  updatedAt: number
  lastUsedAt: number | null
}

export interface SendResult {
  conversationId: string
  userMessage: Message | null
  assistantMessage: Message
  sources: Source[]
  outcome: ChatOutcome
  suggestedMemories: Memory[]
}

export interface CompareResult {
  index: number
  providerId: string
  model: string
  outcome: ChatOutcome | null
  error: string | null
}

// --------------------------------------------------------------- documents
export interface DocumentRecord {
  id: string
  scope: string
  title: string
  kind: string
  sourcePath: string | null
  sha256: string
  bytes: number
  chunkCount: number
  createdAt: number
  updatedAt: number
}

export interface IngestResult {
  path: string
  document: DocumentRecord | null
  error: string | null
}

export interface FolderReport {
  indexed: DocumentRecord[]
  failed: [string, string][]
  skipped: number
  truncated: boolean
}

export interface ReindexReport {
  updated: number
  unchanged: number
  missing: string[]
  failed: [string, string][]
}

export interface RagSettings {
  chunkSize: number
  chunkOverlap: number
  topK: number
  minScore: number
  maxFileMb: number
  ignoredDirs: string[]
}

export interface Skill {
  name: string
  description: string
  enabled: boolean
  userInvocable: boolean
  modelInvocable: boolean
  body: string
}

export interface Hit {
  chunkId: number
  documentId: string
  documentTitle: string
  page: number | null
  heading: string | null
  text: string
  score: number
  citation: number
}

// --------------------------------------------------------------------- MCP
export interface McpServerStatus {
  name: string
  transport: string
  state: 'stopped' | 'starting' | 'connected' | 'error'
  message?: string
  toolCount: number
  lastError: string | null
  stderrTail: string[]
}

export type ToolPolicy = 'ask' | 'allow' | 'deny'

export interface McpTool {
  server: string
  name: string
  qualifiedName: string
  description: string
  inputSchema: Record<string, unknown>
  enabled: boolean
  risk: 'low' | 'high'
  policy: ToolPolicy
}

export interface ToolLogEntry {
  id: number
  ts: number
  server: string
  tool: string
  argsPreview: string
  decision: string
  ok: boolean
  durationMs: number
  resultPreview: string
}

export interface ApprovalRequest {
  server: string
  tool: string
  qualifiedName: string
  description: string
  args: unknown
  risk: 'low' | 'high'
}

export interface DiffLine {
  kind: 'same' | 'add' | 'del' | 'skip'
  text: string
  oldNo: number | null
  newNo: number | null
}

export type ApprovalDecision = 'allow_once' | 'allow_always' | 'deny' | 'timeout'

const cmd = <T>(name: string, args?: Record<string, unknown>) => invoke<T>(name, args)

export const api = {
  // providers
  providers: () => cmd<{ providers: ProviderView[]; secretBackend: 'keychain' | 'file' | 'memory' }>('providers_list'),
  providerPresets: () => cmd<ProviderView[]>('provider_presets'),
  providerSave: (input: ProviderInput) => cmd<void>('provider_save', { input }),
  providerDelete: (id: string) => cmd<void>('provider_delete', { id }),
  providerTest: (input: ProviderInput) => cmd<ConnectionStatus>('provider_test', { input }),
  providerModels: (id: string) => cmd<ProviderModels>('provider_models', { id }),
  modelsAll: () => cmd<ProviderModels[]>('models_all'),
  // chat
  chatSend: (args: SendArgs) => cmd<SendResult>('chat_send', { args }),
  chatRaw: (requestId: string, providerId: string, model: string, messages: { role: string; content: string }[], params?: GenParams) =>
    cmd<ChatOutcome>('chat_raw', { requestId, providerId, model, messages, params }),
  chatCancel: (requestId: string) => cmd<void>('chat_cancel', { requestId }),
  chatCompare: (requestId: string, promptText: string, targets: { providerId: string; model: string }[], params?: GenParams, system?: string) =>
    cmd<CompareResult[]>('chat_compare', { requestId, promptText, targets, params, system }),
  convCompact: (conversationId: string, providerId: string, model: string) => cmd<string>('conv_compact', { conversationId, providerId, model }),
  convClearSummary: (conversationId: string) => cmd<void>('conv_clear_summary', { conversationId }),
  // conversations
  convList: (filter?: { folderId?: string; projectId?: string; archived?: boolean; pinnedOnly?: boolean }) => cmd<Conversation[]>('conv_list', { filter }),
  convCreate: (title?: string, folderId?: string | null, projectId?: string | null, personaId?: string | null) =>
    cmd<Conversation>('conv_create', { title, folderId, projectId, personaId }),
  convGet: (id: string) => cmd<Conversation>('conv_get', { id }),
  convPath: (id: string) => cmd<PathItem[]>('conv_path', { id }),
  convRename: (id: string, title: string) => cmd<void>('conv_rename', { id, title }),
  convDelete: (id: string) => cmd<void>('conv_delete', { id }),
  convDeleteAll: () => cmd<number>('conv_delete_all'),
  convSetFlags: (id: string, pinned?: boolean, archived?: boolean) => cmd<void>('conv_set_flags', { id, pinned, archived }),
  convMove: (id: string, folderId: string | null) => cmd<void>('conv_move', { id, folderId }),
  convSetPersona: (id: string, personaId: string | null) => cmd<void>('conv_set_persona', { id, personaId }),
  convSearch: (query: string, limit?: number) => cmd<SearchResult[]>('conv_search', { query, limit }),
  convFork: (id: string, messageId: string) => cmd<Conversation>('conv_fork', { id, messageId }),
  convSwitchBranch: (messageId: string) => cmd<void>('conv_switch_branch', { messageId }),
  convExport: (id: string, format: 'markdown' | 'json') => cmd<string>('conv_export', { id, format }),
  convImportJson: (jsonText: string) => cmd<Conversation>('conv_import_json', { jsonText }),
  convImportLegacy: (conversations: unknown) => cmd<number>('conv_import_legacy', { conversations }),
  messageUpdate: (id: string, content: string) => cmd<void>('message_update', { id, content }),
  messageAppendNote: (conversationId: string, content: string) => cmd<Message>('message_append_note', { conversationId, content }),
  messageDelete: (id: string) => cmd<void>('message_delete', { id }),
  folderList: () => cmd<Folder[]>('folder_list'),
  folderCreate: (name: string, parentId?: string | null) => cmd<Folder>('folder_create', { name, parentId }),
  folderRename: (id: string, name: string) => cmd<void>('folder_rename', { id, name }),
  folderDelete: (id: string) => cmd<void>('folder_delete', { id }),
  // personas & settings
  personaList: () => cmd<Persona[]>('persona_list'),
  personaSave: (persona: PersonaInput) => cmd<Persona>('persona_save', { persona }),
  personaDelete: (id: string) => cmd<void>('persona_delete', { id }),
  settingGet: <T = unknown>(key: string) => cmd<T | null>('setting_get', { key }),
  settingSet: (key: string, value: unknown) => cmd<void>('setting_set', { key, value }),
  // memory
  memoryList: (filter?: { scope?: string; status?: string; text?: string }) => cmd<Memory[]>('memory_list', { filter }),
  memoryCreate: (content: string, kind?: string, scope?: string) => cmd<Memory>('memory_create', { content, kind, scope }),
  memoryUpdate: (id: string, content?: string, kind?: string) => cmd<Memory>('memory_update', { id, content, kind }),
  memoryDelete: (id: string) => cmd<void>('memory_delete', { id }),
  memoryDeleteAll: (scope?: string) => cmd<number>('memory_delete_all', { scope }),
  memoryApprove: (id: string) => cmd<Memory>('memory_approve', { id }),
  memoryReject: (id: string) => cmd<void>('memory_reject', { id }),
  memorySetEnabled: (id: string, enabled: boolean) => cmd<Memory>('memory_set_enabled', { id, enabled }),
  memorySetPinned: (id: string, pinned: boolean) => cmd<Memory>('memory_set_pinned', { id, pinned }),
  memoryExport: () => cmd<string>('memory_export'),
  memoryImport: (jsonText: string) => cmd<number>('memory_import', { jsonText }),
  // documents
  docIngest: (paths: string[], scope: string) => cmd<IngestResult[]>('doc_ingest', { paths, scope }),
  skillList: () => cmd<{ skills: Skill[]; problems: [string, string][]; dir: string }>('skill_list'),
  skillSave: (skill: Skill) => cmd<void>('skill_save', { skill }),
  skillDelete: (name: string) => cmd<void>('skill_delete', { name }),
  skillSetEnabled: (name: string, enabled: boolean) => cmd<void>('skill_set_enabled', { name, enabled }),
  agentUseSkill: (name: string) => cmd<string>('agent_use_skill', { name }),
  docIngestFolder: (path: string, scope: string) => cmd<FolderReport>('doc_ingest_folder', { path, scope }),
  docReindex: (id?: string) => cmd<ReindexReport>('doc_reindex', { id }),
  ragSettingsGet: () => cmd<RagSettings>('rag_settings_get'),
  ragSettingsSet: (settings: RagSettings) => cmd<RagSettings>('rag_settings_set', { settings }),
  docIngestText: (title: string, text: string, scope: string) => cmd<DocumentRecord>('doc_ingest_text', { title, text, scope }),
  docList: (scopes?: string[]) => cmd<DocumentRecord[]>('doc_list', { scopes }),
  docDelete: (id: string) => cmd<void>('doc_delete', { id }),
  docSearch: (args: { text: string; scopes?: string[]; documentIds?: string[]; topK?: number }) => cmd<Hit[]>('doc_search', { args }),
  docSummarize: (documentId: string, providerId: string, model: string) => cmd<string>('doc_summarize', { documentId, providerId, model }),
  embeddingsSync: () => cmd<number>('embeddings_sync'),
  // MCP & tools
  mcpGetConfig: () => cmd<string>('mcp_get_config'),
  mcpSetConfig: (jsonText: string) => cmd<void>('mcp_set_config', { jsonText }),
  mcpStatus: () => cmd<McpServerStatus[]>('mcp_status'),
  mcpStart: (name: string) => cmd<void>('mcp_start', { name }),
  mcpStop: (name: string) => cmd<void>('mcp_stop', { name }),
  mcpRestart: (name: string) => cmd<void>('mcp_restart', { name }),
  mcpTools: () => cmd<McpTool[]>('mcp_tools'),
  mcpSetPolicy: (server: string, tool: string, policy: ToolPolicy | null) => cmd<void>('mcp_set_policy', { server, tool, policy }),
  mcpSetToolEnabled: (server: string, tool: string, enabled: boolean) => cmd<void>('mcp_set_tool_enabled', { server, tool, enabled }),
  mcpLog: () => cmd<ToolLogEntry[]>('mcp_log'),
  mcpCall: (qualifiedName: string, args: unknown) => cmd<{ text: string; isError: boolean; denied: boolean }>('mcp_call', { qualifiedName, args }),
  toolApprovalRespond: (id: string, decision: ApprovalDecision) => cmd<boolean>('tool_approval_respond', { id, decision }),
  /** Asks the user. On "allow" the backend returns a single-use ticket bound to this tool, these arguments and this run. */
  agentRequestApproval: (tool: string, description: string, args: unknown, highRisk: boolean, runId?: string) =>
    cmd<{ decision: ApprovalDecision; ticket: string | null }>('agent_request_approval', { tool, description, args, highRisk, runId }),
  agentWebFetch: (url: string, ticket: string, runId?: string) =>
    cmd<{ url: string; status: number; truncated: boolean; text: string }>('agent_web_fetch', { url, ticket, runId }),
  agentProposeWrite: (dir: string, rel: string, content: string, runId?: string) =>
    cmd<{ proposal: string; path: string; bytes: number; diff: DiffLine[] }>('agent_propose_write', { dir, rel, content, runId }),
  agentApplyWrite: (proposal: string, runId?: string) => cmd<{ path: string; bytes: number; verified: boolean }>('agent_apply_write', { proposal, runId }),
  agentRejectWrite: (proposal: string, path?: string) => cmd<boolean>('agent_reject_write', { proposal, path }),
  agentEndRun: (runId: string) => cmd<number>('agent_end_run', { runId }),
  agentDataProfile: (text: string, kind: 'csv' | 'json') => cmd<string>('agent_data_profile', { text, kind }),
  agentMemoryPropose: (content: string, scope?: string) => cmd<Memory>('agent_memory_propose', { content, scope }),
}
