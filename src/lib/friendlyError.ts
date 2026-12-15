// Turns technical failure text into a short, kind explanation with a next step. The original
// message is always kept so it can be shown under "Details" and pasted into a bug report.

export interface FriendlyError {
  title: string
  hint: string
  raw: string
}

interface Rule {
  test: RegExp
  title: string
  hint: string
}

const RULES: Rule[] = [
  {
    test: /already being generated/i,
    title: 'One reply at a time',
    hint: 'AiMitra is still answering. Press Stop, or wait for it to finish.',
  },
  {
    test: /no model|not loaded|load a model|model is not/i,
    title: 'No model is ready yet',
    hint: 'Open the Models page, download a model (the small Qwen Coder is a good start) and it will switch on by itself.',
  },
  {
    test: /exceeds the available context|context (length|size|window)|too many tokens|n_ctx/i,
    title: 'This chat has grown too long for the model',
    hint: 'Start a new chat, or raise the context length in Settings if your computer has enough memory.',
  },
  {
    test: /out of memory|not enough memory|cannot allocate|alloc|bad_alloc|os error 1455|paging file/i,
    title: 'The computer ran out of memory',
    hint: 'Close other programs, or pick a smaller model. Lowering the context length in Settings also helps.',
  },
  {
    test: /address already in use|os error 10048|only one usage of each socket|port .* in use/i,
    title: 'That port is already taken',
    hint: 'Another program is using it. Change the port in Settings, or close the other program.',
  },
  {
    test: /connection refused|error sending request|tcp connect|connection (was )?reset|actively refused|os error 10061|broken pipe/i,
    title: 'The model engine is not responding',
    hint: 'It may still be starting, or it stopped. Wait a few seconds and try again; if it keeps happening, pick the model again from the list under the message box.',
  },
  {
    test: /timed? ?out|deadline/i,
    title: 'That took too long',
    hint: 'Small computers can be slow with big models. Try a smaller model or a shorter question.',
  },
  {
    test: /http 503|loading model|service unavailable/i,
    title: 'The model is still loading',
    hint: 'Give it a moment, the first reply after loading is the slowest.',
  },
  {
    test: /llama-server|engine .*(not found|missing)|could not find the engine/i,
    title: 'The model engine is missing',
    hint: 'Use the "Install engine" button at the top of the window; it is a one-time download.',
  },
  {
    test: /no space left|disk full|os error 112/i,
    title: 'The disk is full',
    hint: 'Free some space (models are 1-3 GB each), then try again.',
  },
  {
    test: /checksum|sha-?256|not a valid gguf|corrupt/i,
    title: 'The downloaded file did not check out',
    hint: 'AiMitra removed it to be safe. Download the model again.',
  },
  {
    test: /network|dns|could not resolve|offline|certificate|proxy/i,
    title: 'Could not reach the internet',
    hint: 'Check your connection (and any proxy or firewall). Downloads continue from where they stopped.',
  },
]

export function friendlyError(raw: string): FriendlyError {
  const text = (raw ?? '').toString().trim()
  for (const rule of RULES) {
    if (rule.test.test(text)) return { title: rule.title, hint: rule.hint, raw: text }
  }
  return {
    title: 'Something went wrong',
    hint: 'Try again. If it keeps happening, open an issue on GitHub and paste the details below (never include private code or keys).',
    raw: text,
  }
}
