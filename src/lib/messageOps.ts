/** The messages that come before `messageId` (all of them if the id is not found). */
export function messagesBefore<T extends { id: string }>(messages: T[], messageId: string): T[] {
  const index = messages.findIndex((m) => m.id === messageId)
  return index < 0 ? messages : messages.slice(0, index)
}
