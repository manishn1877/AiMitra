import type { Conversation } from './chatStore'

export interface AttachedFile {
  name: string
  content: string
  truncated: boolean
  sizeBytes: number
}

/** A code fence that is longer than any run of backticks inside `content`. */
export function fenceFor(content: string): string {
  const longest = (content.match(/`+/g) ?? []).reduce((max, run) => Math.max(max, run.length), 0)
  return '`'.repeat(Math.max(3, longest + 1))
}

/**
 * The question comes first and the files after it, so if the backend has to cut an oversized
 * message to fit the model's context window, the question survives.
 */
export function buildPrompt(question: string, files: AttachedFile[]): string {
  const parts = [question.trim()]
  for (const file of files) {
    const fence = fenceFor(file.content)
    const note = file.truncated ? ' (shortened)' : ''
    parts.push(`Attached file \`${file.name}\`${note}:\n${fence}\n${file.content}\n${fence}`)
  }
  return parts.join('\n\n')
}

export function filterConversations(conversations: Conversation[], query: string): Conversation[] {
  const needle = query.trim().toLowerCase()
  if (!needle) return conversations
  return conversations.filter(
    (c) =>
      c.title.toLowerCase().includes(needle) ||
      c.messages.some((m) => m.content.toLowerCase().includes(needle)),
  )
}

export function conversationToMarkdown(conversation: Conversation): string {
  const lines = [`# ${conversation.title}`, '']
  for (const message of conversation.messages) {
    const who = message.role === 'user' ? 'You' : 'AiMitra'
    lines.push(`## ${who}`, '', message.content, '')
  }
  return lines.join('\n')
}

export function safeFileName(title: string): string {
  const cleaned = title.replace(/[^a-z0-9]+/gi, '-').replace(/^-+|-+$/g, '').toLowerCase()
  return `${cleaned.slice(0, 60) || 'chat'}.md`
}

export type RamFit = 'good' | 'tight' | 'too-big' | 'unknown'

/** Whether a model's RAM need fits the computer's total RAM, leaving room for Windows itself. */
export function ramFit(totalRamGB: number, requiredGB: number): RamFit {
  if (!totalRamGB || totalRamGB <= 0) return 'unknown'
  if (requiredGB <= totalRamGB * 0.6) return 'good'
  if (requiredGB <= totalRamGB * 0.85) return 'tight'
  return 'too-big'
}

export interface RunOutput {
  stdout: string
  stderr: string
  exit_code: number | null
  timed_out: boolean
}

/** Turns a run result into a chat message the user (and the model) can read. */
export function formatRunOutput(language: string, result: RunOutput): string {
  const parts: string[] = []
  if (result.stdout.trim()) parts.push(result.stdout.trimEnd())
  if (result.stderr.trim()) parts.push(result.stderr.trimEnd())
  const body = parts.join('\n') || '(no output)'
  const status = result.timed_out
    ? 'stopped after the time limit'
    : `exit code ${result.exit_code ?? 'unknown'}`
  const fence = fenceFor(body)
  return `**Output** (${language}, ${status})\n${fence}text\n${body}\n${fence}`
}

/** True when the program waits for typed input, which only works in a real terminal window. */
export function needsKeyboard(language: string, code: string): boolean {
  const lang = language.trim().toLowerCase()
  if (lang === 'python' || lang === 'py' || lang === 'python3') return /(^|[^\w.])input\s*\(/.test(code)
  return /\breadline\b|\bprompt\s*\(|process\.stdin/.test(code)
}

/**
 * What the model receives for a question about a selected project: the question first (so it
 * survives if the backend has to shorten the message), then the project code.
 */
export function withProjectContext(prompt: string, context: string | null | undefined): string {
  if (!context || !context.trim()) return prompt
  return `${prompt}\n\n---\nContext from the user's project folder. Answer from these files. Name the file and line numbers you rely on. If the answer is not in them, say so instead of guessing.\n${context.trim()}`
}

/** A line listing the files that were searched, added under the reply as evidence. */
export function referencesFooter(references: string[]): string {
  if (references.length === 0) return ''
  return `\n\n**Searched project files:** ${references.map((r) => `\`${r}\``).join(', ')}`
}
