// Friendly things to try on an empty chat, and small tips. Rotated by day so the welcome screen
// does not look the same every time.

export const STARTER_PROMPTS: string[] = [
  'Write a Python function that checks if a number is prime',
  'Explain how React useEffect cleanup works, with a tiny example',
  '/project a to-do list web app with HTML, CSS and JavaScript',
  'Create a simple REST API in Go',
  'Show me how to read a CSV file in Python and find the average of a column',
  'What is the difference between let, const and var in JavaScript?',
  '/project a command-line number guessing game in Python',
  'Write a SQL query to find the top 5 customers by total orders',
  'Explain what a closure is, like I am a beginner',
  'Write a bash script that renames all .txt files in a folder',
  'Make a landing page for a bakery with HTML and CSS',
  'Help me understand recursion with a factorial example',
]

export const TIPS: string[] = [
  'Everything runs on your computer. Your code and chats never leave it.',
  'Type / in the message box to see shortcuts like /fix, /explain and /tests.',
  'Press Ctrl + / to see all keyboard shortcuts.',
  'Use the Workspace tab to edit files and restore snapshots if something breaks.',
  'In the Agent tab, every change the AI proposes waits for your approval.',
  'Small models do best with small, clear questions. Ask for one thing at a time.',
  'Pasted an error message? Type /fix and paste it after the command.',
  'You can attach a code file with the paperclip and ask questions about it.',
]

/** `count` starter prompts, rotating through the list as `day` increases. */
export function pickStarters(day: number, count = 4): string[] {
  const n = STARTER_PROMPTS.length
  const start = ((Math.floor(day) * count) % n + n) % n
  return Array.from({ length: Math.min(count, n) }, (_, i) => STARTER_PROMPTS[(start + i) % n])
}

export function pickTip(day: number): string {
  const n = TIPS.length
  return TIPS[((Math.floor(day) % n) + n) % n]
}

/** Whole days since 1970, so everyone sees the same suggestions on the same date. */
export function dayNumber(now: number = Date.now()): number {
  return Math.floor(now / 86_400_000)
}
