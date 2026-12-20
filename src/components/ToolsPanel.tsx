import { useCallback, useEffect, useState } from 'react'
import { Play, RefreshCw, ScrollText, Square } from 'lucide-react'
import { api, type McpServerStatus, type McpTool, type ToolLogEntry, type ToolPolicy } from '../lib/api'
import { Card, Empty, ErrorLine, Page, msg } from './ui'

const EXAMPLE = `{
  "mcpServers": {
    "filesystem": {
      "command": "npx",
      "args": ["-y", "@modelcontextprotocol/server-filesystem", "/path/to/folder"]
    },
    "remote-example": {
      "url": "https://example.com/mcp",
      "headers": { "Authorization": "Bearer YOUR_TOKEN" }
    }
  }
}`

const dot: Record<string, string> = { connected: 'bg-green-500', starting: 'bg-amber-400', error: 'bg-red-500', stopped: 'bg-slate-400' }

export function ToolsPanel() {
  const [tab, setTab] = useState<'servers' | 'tools' | 'log' | 'config'>('servers')
  const [servers, setServers] = useState<McpServerStatus[]>([])
  const [tools, setTools] = useState<McpTool[]>([])
  const [log, setLog] = useState<ToolLogEntry[]>([])
  const [config, setConfig] = useState('')
  const [dirty, setDirty] = useState(false)
  const [error, setError] = useState('')

  const load = useCallback(async () => {
    try {
      const [s, t, l] = await Promise.all([api.mcpStatus(), api.mcpTools(), api.mcpLog()])
      setServers(s); setTools(t); setLog(l)
    } catch (e) {
      setError(msg(e))
    }
  }, [])

  useEffect(() => {
    void load()
    api.mcpGetConfig().then(setConfig).catch((e) => setError(msg(e)))
    const t = setInterval(() => void load(), 3000)
    return () => clearInterval(t)
  }, [load])

  const act = async (f: () => Promise<unknown>) => {
    setError('')
    try { await f() } catch (e) { setError(msg(e)) }
    await load()
  }

  const tabs = [['servers', 'Servers'], ['tools', `Tools (${tools.length})`], ['log', 'Activity'], ['config', 'Configuration']] as const

  return (
    <Page title="Tools" subtitle="Connect Model Context Protocol (MCP) servers so agents can use external tools. Every tool call can be approved, allowed or denied, and each one is logged." wide>
      <ErrorLine>{error}</ErrorLine>
      <div className="flex gap-1 rounded-xl bg-slate-100 p-1 dark:bg-slate-800" role="tablist">
        {tabs.map(([id, label]) => (
          <button key={id} type="button" role="tab" aria-selected={tab === id} onClick={() => setTab(id)} className={`flex-1 rounded-lg px-3 py-1.5 text-sm font-medium transition ${tab === id ? 'bg-white shadow-sm dark:bg-slate-700' : 'text-slate-500'}`}>{label}</button>
        ))}
      </div>

      {tab === 'servers' && (servers.length === 0 ? <Empty>No tool servers configured. Open “Configuration” to add one.</Empty> : servers.map((s) => (
        <Card key={s.name}>
          <div className="flex items-center gap-3">
            <span className={`h-2.5 w-2.5 rounded-full ${dot[s.state] ?? dot.stopped}`} aria-hidden />
            <div className="min-w-0 flex-1">
              <p className="font-medium">{s.name} <span className="text-xs font-normal text-slate-500">{s.transport}</span></p>
              <p className="text-xs text-slate-500">{s.state}{s.state === 'connected' ? ` · ${s.toolCount} tools` : ''}</p>
            </div>
            {s.state === 'connected' || s.state === 'starting' ? (
              <button type="button" className="btn-secondary flex items-center gap-1.5 px-3 py-1 text-sm" onClick={() => void act(() => api.mcpStop(s.name))}><Square className="h-3.5 w-3.5" /> Stop</button>
            ) : (
              <button type="button" className="btn-secondary flex items-center gap-1.5 px-3 py-1 text-sm" onClick={() => void act(() => api.mcpStart(s.name))}><Play className="h-3.5 w-3.5" /> Start</button>
            )}
            <button type="button" className="btn-ghost p-2" onClick={() => void act(() => api.mcpRestart(s.name))} aria-label={`Restart ${s.name}`}><RefreshCw className="h-4 w-4" /></button>
          </div>
          {(s.state === 'error' || s.lastError) && <p className="mt-2 text-sm text-red-600">{s.message ?? s.lastError}</p>}
          {s.stderrTail.length > 0 && <pre className="mt-2 max-h-24 overflow-auto rounded-lg bg-slate-100 p-2 text-[11px] dark:bg-slate-800">{s.stderrTail.join('\n')}</pre>}
        </Card>
      )))}

      {tab === 'tools' && (tools.length === 0 ? <Empty>No tools available. Start a server first.</Empty> : (
        <ul className="space-y-2">
          {tools.map((t) => (
            <li key={t.qualifiedName} className="flex items-center gap-3 rounded-xl border border-slate-200 bg-white p-3 text-sm dark:border-slate-700 dark:bg-slate-900">
              <input type="checkbox" className="accent-brand-600" checked={t.enabled} onChange={(e) => void act(() => api.mcpSetToolEnabled(t.server, t.name, e.target.checked))} aria-label={`Enable ${t.name}`} />
              <div className="min-w-0 flex-1">
                <p className="font-medium">{t.name} <span className="text-xs font-normal text-slate-500">{t.server}</span> {t.risk === 'high' && <span className="badge-warning">can change things</span>}</p>
                <p className="line-clamp-2 text-xs text-slate-500">{t.description}</p>
              </div>
              <select className="rounded-lg border border-slate-300 bg-white px-2 py-1 text-sm dark:border-slate-600 dark:bg-slate-800" value={t.policy} onChange={(e) => void act(() => api.mcpSetPolicy(t.server, t.name, e.target.value as ToolPolicy))} aria-label={`Policy for ${t.name}`}>
                <option value="ask">Ask each time</option>
                <option value="allow">Always allow</option>
                <option value="deny">Never allow</option>
              </select>
            </li>
          ))}
        </ul>
      ))}

      {tab === 'log' && (log.length === 0 ? <Empty><ScrollText className="mx-auto mb-2 h-5 w-5" />No tool calls yet.</Empty> : (
        <div className="overflow-x-auto rounded-xl border border-slate-200 dark:border-slate-700">
          <table className="w-full text-left text-xs">
            <thead className="bg-slate-50 dark:bg-slate-800"><tr><th className="p-2">Time</th><th className="p-2">Tool</th><th className="p-2">Decision</th><th className="p-2">Result</th></tr></thead>
            <tbody>
              {[...log].reverse().map((l) => (
                <tr key={l.id} className="border-t border-slate-200 align-top dark:border-slate-700">
                  <td className="whitespace-nowrap p-2">{new Date(l.ts).toLocaleTimeString()}</td>
                  <td className="p-2"><b>{l.server}</b> · {l.tool}<div className="max-w-xs truncate text-slate-500">{l.argsPreview}</div></td>
                  <td className="p-2">{l.decision.replace('_', ' ')}</td>
                  <td className={`p-2 ${l.ok ? '' : 'text-red-600'}`}>{l.ok ? 'ok' : 'failed'} · {l.durationMs} ms<div className="max-w-xs truncate text-slate-500">{l.resultPreview}</div></td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      ))}

      {tab === 'config' && (
        <Card className="space-y-3">
          <p className="text-sm text-slate-600 dark:text-slate-400">Same format as other MCP clients. Servers that run commands start programs on this computer, so only add servers you trust. Secrets in the log are masked.</p>
          <textarea className="h-72 w-full rounded-lg border border-slate-300 bg-slate-50 p-3 font-mono text-xs outline-none focus:border-brand-500 dark:border-slate-600 dark:bg-slate-800" spellCheck={false} value={config} onChange={(e) => { setConfig(e.target.value); setDirty(true) }} placeholder={EXAMPLE} aria-label="MCP configuration JSON" />
          <div className="flex justify-between">
            <button type="button" className="btn-ghost px-3 py-1.5 text-sm" onClick={() => { setConfig(EXAMPLE); setDirty(true) }}>Insert example</button>
            <button type="button" className="btn-primary px-4 py-1.5 text-sm" disabled={!dirty} onClick={() => void act(async () => { await api.mcpSetConfig(config); setDirty(false) })}>Save and apply</button>
          </div>
        </Card>
      )}
    </Page>
  )
}
