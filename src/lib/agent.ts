// Agent Mode: a bounded, approval-gated loop that lets the local model work inside ONE project
// folder. The model may only use the five tools below. It cannot run commands, reach the network
// or leave the folder, and every change to a file needs the user's approval first.

export const MAX_STEPS = 10
export const MAX_WRITES = 8
export const MAX_OBSERVATION_CHARS = 5000
export const MAX_WRITE_CHARS = 200_000
export const MAX_INVALID_IN_A_ROW = 2

export type AgentAction =
  | { tool: 'list_dir'; path: string }
  | { tool: 'read_file'; path: string }
  | { tool: 'write_file'; path: string; content: string }
  | { tool: 'finish'; summary: string }

export type ParseResult = { ok: true; action: AgentAction } | { ok: false; error: string }

export function pathProblem(path: string): string | null {
  const p = path.trim().replace(/\\/g, '/')
  if (p.length > 200) return 'path is too long'
  if (p.startsWith('/') || p.includes(':')) return 'use a path relative to the project folder'
  if (p.split('/').some((part) => part === '..')) return 'paths cannot contain ..'
  if (/[<>"|?*\0]/.test(p)) return 'path contains characters that are not allowed'
  return null
}

function firstJsonObject(text: string): string | null {
  const start = text.indexOf('{')
  if (start < 0) return null
  let depth = 0
  let inString = false
  let escaped = false
  for (let i = start; i < text.length; i++) {
    const c = text[i]
    if (inString) {
      if (escaped) escaped = false
      else if (c === '\\') escaped = true
      else if (c === '"') inString = false
      continue
    }
    if (c === '"') inString = true
    else if (c === '{') depth++
    else if (c === '}' && --depth === 0) return text.slice(start, i + 1)
  }
  return null
}

/** Reads the single action out of a model reply (fenced block preferred, bare JSON accepted). */
export function parseAction(reply: string): ParseResult {
  const fenced = /```(?:action|json)?\s*\n([\s\S]*?)```/i.exec(reply)
  const candidate = firstJsonObject(fenced ? fenced[1] : reply)
  if (!candidate) return { ok: false, error: 'No action found. Reply with one ```action block containing JSON.' }
  let data: unknown
  try {
    data = JSON.parse(candidate)
  } catch {
    return { ok: false, error: 'The action is not valid JSON.' }
  }
  if (!data || typeof data !== 'object') return { ok: false, error: 'The action must be a JSON object.' }
  const obj = data as Record<string, unknown>
  const str = (key: string) => (typeof obj[key] === 'string' ? (obj[key] as string) : null)
  switch (obj.tool) {
    case 'list_dir':
    case 'read_file': {
      const path = str('path') ?? (obj.tool === 'list_dir' ? '' : null)
      if (path === null) return { ok: false, error: `${obj.tool} needs a "path".` }
      const problem = pathProblem(path)
      if (problem) return { ok: false, error: `Bad path: ${problem}.` }
      return { ok: true, action: { tool: obj.tool, path: path.trim().replace(/\\/g, '/') } }
    }
    case 'write_file': {
      const path = str('path')
      const content = str('content')
      if (!path || content === null) return { ok: false, error: 'write_file needs "path" and "content".' }
      const problem = pathProblem(path)
      if (problem) return { ok: false, error: `Bad path: ${problem}.` }
      if (content.length > MAX_WRITE_CHARS) return { ok: false, error: 'That file is too large to write.' }
      return { ok: true, action: { tool: 'write_file', path: path.trim().replace(/\\/g, '/'), content } }
    }
    case 'finish':
      return { ok: true, action: { tool: 'finish', summary: str('summary') ?? 'Done.' } }
    default:
      return { ok: false, error: 'Unknown tool. Use list_dir, read_file, write_file or finish.' }
  }
}

export function needsApproval(action: AgentAction): boolean {
  return action.tool === 'write_file'
}

export function describeAction(action: AgentAction): string {
  switch (action.tool) {
    case 'list_dir':
      return `List folder "${action.path || '.'}"`
    case 'read_file':
      return `Read ${action.path}`
    case 'write_file':
      return `Write ${action.path} (${action.content.length} characters)`
    case 'finish':
      return 'Finish'
  }
}

export function truncateObservation(text: string, max = MAX_OBSERVATION_CHARS): string {
  if (text.length <= max) return text
  return `${text.slice(0, max)}\n... (${text.length - max} more characters not shown)`
}

export interface AgentStep {
  action: AgentAction
  /** What the tool returned (or why it was refused). */
  result: string
}

/** Same action repeated three times in a row means the model is stuck. */
export function isStuck(steps: AgentStep[]): boolean {
  if (steps.length < 3) return false
  const last = steps.slice(-3).map((s) => JSON.stringify(s.action))
  return last[0] === last[1] && last[1] === last[2]
}

const INSTRUCTIONS = `You are a careful coding agent working inside ONE project folder on the user's computer.
Do the GOAL one step at a time. In every reply give exactly ONE tool call as a fenced block, and nothing else:

\`\`\`action
{"tool": "read_file", "path": "src/app.py"}
\`\`\`

Tools:
- list_dir: {"tool":"list_dir","path":""}  (path "" is the project root)
- read_file: {"tool":"read_file","path":"relative/path"}
- write_file: {"tool":"write_file","path":"relative/path","content":"the COMPLETE new file"}  (the user must approve it)
- finish: {"tool":"finish","summary":"what you did"}

Rules: paths are relative to the project folder. Read a file before you change it. write_file replaces the whole file, so include all of it. You cannot run commands. Make the smallest change that reaches the goal, then finish.`

export function buildAgentPrompt(goal: string, steps: AgentStep[], note?: string): string {
  const history = steps
    .map((s, i) => `Step ${i + 1}: ${describeAction(s.action)}\nResult: ${truncateObservation(s.result, 1500)}`)
    .join('\n\n')
  // The newest result is shown in full, because the model usually needs it for the next step.
  const latest = steps.length ? `\nLatest result in full:\n${truncateObservation(steps[steps.length - 1].result)}\n` : ''
  return [
    INSTRUCTIONS,
    `GOAL: ${goal.trim()}`,
    history ? `What has happened so far:\n${history}` : 'Nothing has been done yet. Start by looking at the project.',
    latest,
    note ? `Note: ${note}` : '',
    'Your next tool call:',
  ]
    .filter(Boolean)
    .join('\n\n')
}

export type AgentStatus = 'idle' | 'running' | 'waiting' | 'finished' | 'stopped' | 'failed'

export interface AgentRunRecord {
  id: string
  goal: string
  project: string
  startedAt: number
  status: AgentStatus
  summary: string
  /** Short lines such as "Read app.py" or "Wrote index.html (approved)". */
  log: string[]
}
