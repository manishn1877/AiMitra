import { parseMessageParts } from './messageParts'

export interface ProjectFile {
  path: string
  content: string
  language: string
}

const DEFAULT_NAMES: Record<string, string> = {
  html: 'index.html',
  css: 'style.css',
  javascript: 'script.js',
  js: 'script.js',
  python: 'main.py',
  py: 'main.py',
  java: 'Main.java',
  go: 'main.go',
  c: 'main.c',
  cpp: 'main.cpp',
}

/**
 * The files of a reply. Blocks with a file name are always files. Blocks without one get a default
 * name (index.html, main.py ...) only when the reply has several code blocks. A single anonymous
 * block is just a snippet, not a project.
 */
export function collectProjectFiles(content: string, options: { live?: boolean } = {}): ProjectFile[] {
  // While a reply is still streaming, unfinished blocks count too so the preview can grow.
  const blocks = parseMessageParts(content).flatMap((p) =>
    p.type === 'code' && (p.closed || options.live) && p.code.trim() ? [p] : [],
  )
  const named = blocks.filter((b) => b.filename).length
  if (!options.live && blocks.length < 2 && named === 0) return []

  const files = new Map<string, ProjectFile>()
  for (const block of blocks) {
    const path = block.filename ?? DEFAULT_NAMES[block.language]
    if (!path) continue
    files.set(path, { path, content: block.code, language: block.language })
  }
  return [...files.values()]
}

/** Which file to run first: a typical entry point, else the first file that can be run. */
export function defaultEntry(files: ProjectFile[]): string | null {
  const runnable = /\.(py|js|mjs|java|go|c|cpp|cc|ps1|html?)$/i
  const preferred = ['index.html', 'main.py', 'app.py', 'Main.java', 'main.go', 'main.c', 'main.cpp', 'index.js', 'main.js']
  for (const name of preferred) {
    if (files.some((f) => f.path === name)) return name
  }
  return files.find((f) => runnable.test(f.path))?.path ?? null
}

/** Name for the project folder, from the first words of the question. */
export function projectName(title: string): string {
  return title.replace(/[^a-z0-9]+/gi, '-').replace(/^-+|-+$/g, '').slice(0, 30) || 'project'
}

/**
 * One self-contained page for the live preview: local style.css and script.js files are put
 * inline so the preview needs no server.
 */
export function buildPreviewHtml(files: ProjectFile[]): string | null {
  const page = files.find((f) => f.path === 'index.html') ?? files.find((f) => /\.html?$/i.test(f.path))
  if (!page) return null
  const byName = (ref: string) => files.find((f) => f.path === ref.replace(/^\.\//, ''))

  let html = page.content
  html = html.replace(/<link[^>]*href=["']([^"']+)["'][^>]*>/gi, (tag, href: string) => {
    const css = byName(href)
    return css && /\.css$/i.test(css.path) ? `<style>\n${css.content}\n</style>` : tag
  })
  html = html.replace(/<script([^>]*)src=["']([^"']+)["']([^>]*)>\s*<\/script>/gi, (tag, _a: string, src: string) => {
    const js = byName(src)
    return js ? `<script>\n${js.content.replace(/<\/script/gi, '<\\/script')}\n</script>` : tag
  })

  // Files the page did not reference are still added, so a missing <link> does not hide the styling.
  const extraCss = files.filter((f) => /\.css$/i.test(f.path) && !html.includes(f.content))
  const extraJs = files.filter((f) => /\.js$/i.test(f.path) && !html.includes(f.content))
  const extras =
    extraCss.map((f) => `<style>\n${f.content}\n</style>`).join('\n') +
    extraJs.map((f) => `<script>\n${f.content.replace(/<\/script/gi, '<\\/script')}\n</script>`).join('\n')
  if (extras) {
    html = /<\/body>/i.test(html) ? html.replace(/<\/body>/i, `${extras}\n</body>`) : html + extras
  }
  return html
}
