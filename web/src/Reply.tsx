/** A model reply with code blocks and basic Markdown. Built from data, never from raw HTML. */
import { useState } from 'react'
import { parseMarkdown, type Inline } from '../../src/lib/markdown'
import { parseMessageParts } from '../../src/lib/messageParts'

const inline = (nodes: Inline[]): React.ReactNode =>
  nodes.map((n, i) => {
    if (n.type === 'code') return <code key={i}>{n.text}</code>
    if (n.type === 'strong') return <strong key={i}>{inline(n.children)}</strong>
    if (n.type === 'em') return <em key={i}>{inline(n.children)}</em>
    if (n.type === 'link') return <a key={i} href={n.href} target="_blank" rel="noreferrer noopener">{n.text}</a>
    return n.text
  })

function Code({ code }: { code: string }) {
  const [copied, setCopied] = useState(false)
  return (
    <div className="code">
      <button onClick={() => void navigator.clipboard.writeText(code).then(() => setCopied(true))}>{copied ? 'Copied' : 'Copy'}</button>
      <pre><code>{code}</code></pre>
    </div>
  )
}

export function Reply({ text }: { text: string }) {
  return parseMessageParts(text).map((part, i) =>
    part.type === 'code' ? (
      <Code key={i} code={part.code} />
    ) : (
      parseMarkdown(part.text).map((b, j) => {
        const key = `${i}-${j}`
        if (b.type === 'heading') return <h4 key={key}>{inline(b.children)}</h4>
        if (b.type === 'list') {
          const List = b.ordered ? 'ol' : 'ul'
          return <List key={key}>{b.items.map((item, k) => <li key={k}>{inline(item)}</li>)}</List>
        }
        if (b.type === 'quote') return <blockquote key={key}>{inline(b.children)}</blockquote>
        if (b.type === 'rule') return <hr key={key} />
        return <p key={key}>{inline(b.children)}</p>
      })
    ),
  )
}
