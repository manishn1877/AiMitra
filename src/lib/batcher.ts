// Collects many small pieces of text (streamed tokens) and hands them over in one go, at most
// once per interval. Updating the screen for every single token makes slow computers busy
// re-drawing instead of generating, so the UI refreshes about 15 times a second instead.

export interface Scheduler {
  set: (fn: () => void, ms: number) => unknown
  clear: (handle: unknown) => void
}

const realScheduler: Scheduler = {
  set: (fn, ms) => setTimeout(fn, ms),
  clear: (handle) => clearTimeout(handle as ReturnType<typeof setTimeout>),
}

export function createBatcher(onFlush: (text: string) => void, ms = 66, scheduler: Scheduler = realScheduler) {
  let buffer = ''
  let handle: unknown = null

  const flush = () => {
    if (handle !== null) {
      scheduler.clear(handle)
      handle = null
    }
    if (buffer) {
      const text = buffer
      buffer = ''
      onFlush(text)
    }
  }

  return {
    push(text: string) {
      buffer += text
      if (handle === null) handle = scheduler.set(flush, ms)
    },
    /** Delivers anything still waiting (call when the reply ends). */
    flush,
    /** Drops anything still waiting. */
    cancel() {
      if (handle !== null) scheduler.clear(handle)
      handle = null
      buffer = ''
    },
  }
}
