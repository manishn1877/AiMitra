// Agent presets: each one is a role, a tool allow-list and guidance for the model. All agents
// share one loop (see AgentPanel) and one safety model: file changes need a diff approval, web
// access and external tools need an approval card, memories are only suggestions.

import { BASE_TOOLS, type PromptOptions, type ToolName } from './agent'

export interface AgentPreset {
  id: string
  label: string
  description: string
  placeholder: string
  tools: readonly ToolName[]
  /** The task needs a project folder to read from / write to. */
  needsProject: boolean
  role: string
  guidance: string
}

const R = 'read_file' as const
export const AGENT_PRESETS: AgentPreset[] = [
  {
    id: 'research', label: 'Research', needsProject: false,
    description: 'Gathers facts from public web pages and your documents, then writes a cited summary.',
    placeholder: 'e.g. “Summarise the main differences between SQLite WAL and rollback journal modes”',
    tools: ['web_fetch', 'doc_search', 'use_skill', 'finish'],
    role: 'You are a careful research assistant.',
    guidance: 'Fetch only pages you need (at most 4). In the final summary list the URLs you used and say what you could not verify. Do not invent sources.',
  },
  {
    id: 'coding', label: 'Coding', needsProject: true,
    description: 'Reads a project and makes small, reviewed changes. Every edit shows a diff first.',
    placeholder: 'e.g. “Add input validation to the signup form”',
    tools: [...BASE_TOOLS.filter((t) => t !== 'finish'), 'use_skill', 'finish'],
    role: 'You are a careful coding agent working inside ONE project folder.',
    guidance: 'Make the smallest change that reaches the goal, then finish.',
  },
  {
    id: 'files', label: 'File analysis', needsProject: true,
    description: 'Explores a folder and answers questions about its files. Read-only.',
    placeholder: 'e.g. “Which files handle authentication and how do they fit together?”',
    tools: ['list_dir', R, 'finish'],
    role: 'You are a code and file analyst. You only read; you never change files.',
    guidance: 'Name the files and line ranges your answer relies on.',
  },
  {
    id: 'documents', label: 'Documents', needsProject: false,
    description: 'Answers from your indexed documents and drafts a write-up that cites them.',
    placeholder: 'e.g. “Compare what the two contracts say about termination”',
    tools: ['doc_search', 'use_skill', 'finish'],
    role: 'You are a document analyst. Work only from the user\'s indexed documents.',
    guidance: 'Search several times with different wording. Cite sources as [n]. If the documents do not cover something, say so.',
  },
  {
    id: 'planning', label: 'Planning', needsProject: false,
    description: 'Turns a goal into a concrete plan, using your documents and project for context.',
    placeholder: 'e.g. “Plan a two-week migration from REST to GraphQL for this project”',
    tools: ['list_dir', R, 'doc_search', 'use_skill', 'remember', 'finish'],
    role: 'You are a pragmatic planner.',
    guidance: 'Check the real project/documents first. Finish with a numbered plan: steps, owners if known, risks and what to decide first.',
  },
  {
    id: 'data', label: 'Data analysis', needsProject: true,
    description: 'Profiles CSV/JSON files in a project and explains what the data shows.',
    placeholder: 'e.g. “What stands out in sales.csv?”',
    tools: ['list_dir', 'data_profile', R, 'use_skill', 'finish'],
    role: 'You are a careful data analyst.',
    guidance: 'Use data_profile for statistics; never compute numbers in your head. Report counts and ranges exactly as the tool gives them and mention missing values.',
  },
  {
    id: 'tools', label: 'With external tools', needsProject: false,
    description: 'Uses the MCP tools you connected. You approve each call unless you allowed it.',
    placeholder: 'e.g. “List the open issues assigned to me”',
    tools: ['mcp_call', 'doc_search', 'use_skill', 'finish'],
    role: 'You are an assistant that gets things done with the external tools provided.',
    guidance: 'Use the exact tool names. If a tool is denied, do not retry it; explain what you could not do.',
  },
]

export function presetById(id: string): AgentPreset {
  return AGENT_PRESETS.find((p) => p.id === id) ?? AGENT_PRESETS[1]
}

export function promptOptionsFor(p: AgentPreset, mcpTools?: PromptOptions['mcpTools'], skills?: PromptOptions['skills']): PromptOptions {
  return { tools: p.tools, role: p.role, guidance: p.guidance, mcpTools, skills }
}

/** The tools a preset may use, minus those that cannot work in the current setup. */
export function usableTools(p: AgentPreset, hasMcpTools: boolean, hasSkills = false): ToolName[] {
  return p.tools.filter((t) => (t !== 'mcp_call' || hasMcpTools) && (t !== 'use_skill' || hasSkills))
}
