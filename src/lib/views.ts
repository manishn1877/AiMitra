export type View =
  | 'chat' | 'knowledge' | 'memory' | 'compare' | 'agent' | 'tools'
  | 'workspace' | 'models' | 'connections' | 'personalize' | 'settings'

export const VIEW_LIST: { id: View; label: string; group: 'work' | 'setup' }[] = [
  { id: 'chat', label: 'Chat', group: 'work' },
  { id: 'knowledge', label: 'Knowledge', group: 'work' },
  { id: 'memory', label: 'Memory', group: 'work' },
  { id: 'agent', label: 'Agents', group: 'work' },
  { id: 'compare', label: 'Compare models', group: 'work' },
  { id: 'workspace', label: 'Workspace', group: 'work' },
  { id: 'connections', label: 'Connections', group: 'setup' },
  { id: 'tools', label: 'Tools (MCP)', group: 'setup' },
  { id: 'models', label: 'Local models', group: 'setup' },
  { id: 'personalize', label: 'Personalise', group: 'setup' },
  { id: 'settings', label: 'Settings', group: 'setup' },
]
