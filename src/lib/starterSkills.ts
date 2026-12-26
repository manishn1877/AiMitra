// The skills in /skills, bundled into both the desktop and the web app.
const files = import.meta.glob('../../skills/*/SKILL.md', { query: '?raw', import: 'default', eager: true }) as Record<string, string>

export const STARTER_SKILLS = Object.values(files).map((text) => {
  const [, front, body] = /^---\n([\s\S]*?)\n---\n([\s\S]*)$/.exec(text.replace(/\r\n/g, '\n'))!
  const field = (name: string) => new RegExp(`^${name}: (.+)$`, 'm').exec(front)![1]
  return { name: field('name'), description: field('description'), body: body.trim() }
})
