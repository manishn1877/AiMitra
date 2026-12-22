// Tiny regex-based syntax highlighter. Good enough for chat snippets; no
// dependencies. Returns tokens so the UI can render spans without raw HTML.

export type TokenKind = 'plain' | 'comment' | 'string' | 'number' | 'keyword'
export interface Token {
  kind: TokenKind
  text: string
}

const KEYWORDS: Record<string, string[]> = {
  js: 'const let var function return if else for while do switch case break continue new class extends import export from default async await try catch finally throw typeof instanceof this null undefined true false of in'.split(' '),
  py: 'def class return if elif else for while import from as with try except finally raise lambda pass break continue and or not in is None True False yield async await global nonlocal'.split(' '),
  java: 'public private protected static final void class interface extends implements new return if else for while do switch case break continue try catch finally throw throws import package int long double float boolean char byte short null true false this super'.split(' '),
  c: 'int long double float char void short unsigned signed struct enum union typedef static const return if else for while do switch case break continue sizeof NULL true false include define class namespace using public private new delete template typename auto bool'.split(' '),
  rust: 'fn let mut const struct enum impl trait pub use mod crate self Self match if else for while loop return break continue as in ref move async await dyn where true false type static unsafe'.split(' '),
  go: 'func var const type struct interface package import return if else for range switch case default break continue go defer chan map select nil true false'.split(' '),
  sh: 'if then else elif fi for while do done case esac function return echo export local in cd'.split(' '),
  php: 'function class interface trait extends implements namespace use public private protected static final abstract new return if else elseif for foreach while do switch case break continue try catch finally throw echo print require include isset unset array null true false as fn match'.split(' '),
  ruby: 'def end class module if elsif else unless case when while until for in do begin rescue ensure raise return yield self super nil true false and or not then require include extend attr_reader attr_writer attr_accessor lambda proc puts'.split(' '),
  swift: 'func let var class struct enum protocol extension import return if else guard switch case default for in while repeat break continue defer do try catch throw throws init self super nil true false static public private internal fileprivate open override final async await some any where as is'.split(' '),
  kotlin: 'fun val var class object interface data sealed enum import package return if else when for while do break continue try catch finally throw null true false is as in this super override open abstract private public protected internal companion init suspend by lateinit const typealias'.split(' '),
  sql: 'select from where insert into values update set delete create table drop alter join left right inner outer on group by order having limit and or not null as distinct'.split(' '),
}

const ALIASES: Record<string, string> = {
  js: 'js', mjs: 'js', javascript: 'js', jsx: 'js', ts: 'js', typescript: 'js', tsx: 'js', node: 'js',
  py: 'py', python: 'py', python3: 'py',
  java: 'java', cs: 'java', csharp: 'java',
  c: 'c', cpp: 'c', 'c++': 'c', h: 'c',
  rust: 'rust', rs: 'rust',
  go: 'go', golang: 'go',
  bash: 'sh', sh: 'sh', shell: 'sh', zsh: 'sh',
  sql: 'sql',
  php: 'php', phtml: 'php',
  ruby: 'ruby', rb: 'ruby',
  swift: 'swift',
  kotlin: 'kotlin', kt: 'kotlin', kts: 'kotlin',
}

export function languageFamily(language: string): string | null {
  return ALIASES[language.trim().toLowerCase()] ?? null
}

export function highlight(code: string, language: string): Token[] {
  const fam = languageFamily(language)
  if (!fam || code.length > 20000) return [{ kind: 'plain', text: code }]
  const kw = new Set(KEYWORDS[fam])
  const hash = fam === 'py' || fam === 'sh' || fam === 'ruby'
  const comment = hash ? '#[^\\n]*' : fam === 'php' ? '#[^\\n]*|//[^\\n]*|/\\*[\\s\\S]*?\\*/' : fam === 'sql' ? '--[^\\n]*' : '//[^\\n]*|/\\*[\\s\\S]*?\\*/'
  const re = new RegExp(
    `(${comment})|("(?:[^"\\\\\\n]|\\\\.)*"|'(?:[^'\\\\\\n]|\\\\.)*'|\`(?:[^\`\\\\]|\\\\.)*\`)|(\\b\\d+(?:\\.\\d+)?\\b)|(\\b[A-Za-z_][A-Za-z0-9_]*\\b)`,
    fam === 'sql' ? 'gi' : 'g',
  )
  const tokens: Token[] = []
  let last = 0
  const push = (kind: TokenKind, text: string) => {
    if (!text) return
    const prev = tokens[tokens.length - 1]
    if (prev && prev.kind === kind) prev.text += text
    else tokens.push({ kind, text })
  }
  for (const m of code.matchAll(re)) {
    const idx = m.index ?? 0
    push('plain', code.slice(last, idx))
    if (m[1]) push('comment', m[1])
    else if (m[2]) push('string', m[2])
    else if (m[3]) push('number', m[3])
    else push(kw.has(fam === 'sql' ? m[4].toLowerCase() : m[4]) ? 'keyword' : 'plain', m[4])
    last = idx + m[0].length
  }
  push('plain', code.slice(last))
  return tokens
}
