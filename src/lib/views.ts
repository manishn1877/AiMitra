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

/** Sidebar destinations. Every view belongs to exactly one; the first is where the item leads. */
export const NAV_GROUPS: { label: string; views: View[] }[] = [
  { label: 'Chat', views: ['chat'] },
  { label: 'Workspace', views: ['workspace', 'agent'] },
  { label: 'Library', views: ['knowledge', 'memory', 'personalize'] },
  { label: 'Tools', views: ['tools', 'compare'] },
  { label: 'Settings', views: ['settings', 'models', 'connections'] },
]

export const groupOf = (view: View) => NAV_GROUPS.find((g) => g.views.includes(view))!
