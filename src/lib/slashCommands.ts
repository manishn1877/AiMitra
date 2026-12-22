// Slash commands: short prompt templates for common coding requests, so small local models get
// a clear, complete instruction without the user having to type it every time.

export interface SlashCommand {
  name: string
  hint: string
  /** Builds the full prompt. `arg` is whatever the user typed after the command. */
  build: (arg: string) => string
}

const withArg = (base: string, arg: string, label: string) => (arg ? `${base}\n\n${label}:\n${arg}` : base)

export const SLASH_COMMANDS: SlashCommand[] = [
  {
    name: 'explain',
    hint: 'Explain the code step by step',
    build: (arg) =>
      withArg(
        'Explain the code in your last reply (or the code below) step by step, in plain language for a beginner. Keep it short.',
        arg,
        'Code or question',
      ),
  },
  {
    name: 'fix',
    hint: 'Find and fix the bug',
    build: (arg) =>
      withArg(
        'Find the bug in the code above. Say in one or two sentences what was wrong, then give the complete corrected code.',
        arg,
        'Error message or details',
      ),
  },
  {
    name: 'tests',
    hint: 'Write unit tests',
    build: (arg) =>
      withArg(
        'Write unit tests for the code above. Use the standard test framework for the language, cover normal cases and edge cases, and give the complete test file.',
        arg,
        'Focus on',
      ),
  },
  {
    name: 'refactor',
    hint: 'Clean up without changing behaviour',
    build: (arg) =>
      withArg(
        'Refactor the code above to make it clearer and simpler without changing what it does. Give the complete result and list the changes briefly.',
        arg,
        'Goals',
      ),
  },
  {
    name: 'docs',
    hint: 'Add comments and docs',
    build: (arg) =>
      withArg(
        'Add helpful comments and documentation to the code above. Do not change the logic. Give the complete result.',
        arg,
        'Style',
      ),
  },
  {
    name: 'optimize',
    hint: 'Make it faster or lighter',
    build: (arg) =>
      withArg(
        'Make the code above faster and lighter without changing what it does. Give the complete result, then explain each change in one line.',
        arg,
        'Focus on',
      ),
  },
  {
    name: 'commit',
    hint: 'Write a Conventional Commit message',
    build: (arg) =>
      withArg(
        'Write a Conventional Commit message (type(scope): summary, then a short body) for the change described below. Reply with the message only.',
        arg,
        'Change',
      ),
  },
  {
    name: 'review',
    hint: 'Review for bugs, security and style',
    build: (arg) =>
      withArg(
        'Review the code above. List problems in order of importance: bugs, security issues, then style. Give a short fix for each.',
        arg,
        'Pay special attention to',
      ),
  },
  {
    name: 'convert',
    hint: 'Convert to another language: /convert rust',
    build: (arg) =>
      arg
        ? `Convert the code above to ${arg}. Keep the behaviour the same, use idiomatic ${arg}, and give the complete result.`
        : 'Which language should I convert the code above to? Reply with the language name.',
  },
  {
    name: 'project',
    hint: 'Create a multi-file project: /project todo web app',
    build: (arg) =>
      `Create a small multi-file project${arg ? `: ${arg}` : ''}. Put every file in its own code block and start each block with a comment line naming the file (for example // index.html or # app.py). Keep it simple and runnable.`,
  },
]

/** Expands "/fix the loop never ends" into a full prompt, or null when the text is not a command. */
export function expandSlash(input: string): string | null {
  const m = /^\/([a-z]+)(?:\s+([\s\S]*))?$/i.exec(input.trim())
  if (!m) return null
  const command = SLASH_COMMANDS.find((c) => c.name === m[1].toLowerCase())
  return command ? command.build((m[2] ?? '').trim()) : null
}

/** Commands to suggest while the user is typing a command name. */
export function suggestSlash(input: string): SlashCommand[] {
  const m = /^\/([a-z]*)$/i.exec(input)
  if (!m) return []
  const prefix = m[1].toLowerCase()
  return SLASH_COMMANDS.filter((c) => c.name.startsWith(prefix))
}
