/** Reads the model's event stream and reports the text so far. Accepts both Workers AI shapes. */
export async function readReply(body: ReadableStream<Uint8Array>, onText: (text: string) => void) {
  const reader = body.getReader()
  const decoder = new TextDecoder()
  let buffer = ''
  let text = ''
  for (;;) {
    const { value, done } = await reader.read()
    if (done) return text
    buffer += decoder.decode(value, { stream: true })
    const lines = buffer.split('\n')
    buffer = lines.pop()!
    for (const line of lines) {
      if (!line.startsWith('data:') || line.includes('[DONE]')) continue
      try {
        const data = JSON.parse(line.slice(5))
        text += data.choices?.[0]?.delta?.content ?? data.response ?? ''
        onText(text)
      } catch {
        /* ignore a malformed event */
      }
    }
  }
}

/** The newest turns that fit the server's limits (20 messages, 24,000 characters). */
export function recent<T extends { content: string }>(messages: T[]): T[] {
  const out: T[] = []
  let size = 0
  for (let i = messages.length - 1; i >= 0 && out.length < 20; i--) {
    size += messages[i].content.length
    if (size > 24_000 && out.length) break
    out.unshift(messages[i])
  }
  return out
}

/** '@cf/zai-org/glm-4.7-flash' is shown as 'glm-4.7-flash'. */
export const shortName = (model: string) => model.split('/').pop()!
