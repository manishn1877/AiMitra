import { useState, useEffect, useRef } from 'react'
import { MessageSquare, Settings, ChevronLeft, ChevronRight, Menu, Download, FolderCode, Bot, BookOpen, Brain, Columns2, Plug, Wrench, Sparkles, Search } from 'lucide-react'
import { cn } from './lib/utils'
import { MODEL_REGISTRY } from './lib/models'
import { invoke } from '@tauri-apps/api/core'
import { ChatView } from './components/ChatView'
import { Sidebar } from './components/Sidebar'
import { CommandPalette } from './components/CommandPalette'
import { ApprovalHost } from './components/ApprovalHost'
import { ConnectionsPanel } from './components/ConnectionsPanel'
import { MemoryPanel } from './components/MemoryPanel'
import { KnowledgePanel } from './components/KnowledgePanel'
import { ToolsPanel } from './components/ToolsPanel'
import { ComparePanel } from './components/ComparePanel'
import { PersonasPanel } from './components/PersonasPanel'
import { useConvStore } from './lib/convStore'
import { useModelStore } from './lib/modelStore'
import { NAV_GROUPS, VIEW_LIST, groupOf, type View } from './lib/views'
import { LotusLoader } from './components/LotusLoader'
import { ErrorBoundary } from './components/ErrorBoundary'
import { ModelSelector } from './components/ModelSelector'
import { SettingsPanel } from './components/SettingsPanel'
import { StatusBar } from './components/StatusBar'
import { ShortcutsHelp } from './components/ShortcutsHelp'
import { matchShortcut } from './lib/shortcuts'
import pkg from '../package.json'
import { AgentPanel } from './components/AgentPanel'
import { WorkspacePanel } from './components/WorkspacePanel'
import { EngineBanner, type EngineProgress, type EngineState } from './components/EngineBanner'

const VIEW_ICONS: Record<View, typeof Settings> = {
  chat: MessageSquare, knowledge: BookOpen, memory: Brain, agent: Bot, compare: Columns2, workspace: FolderCode,
  connections: Plug, tools: Wrench, models: Download, personalize: Sparkles, settings: Settings,
}

export function App() {
  const [view, setView] = useState<View>('chat')
  const [sidebarOpen, setSidebarOpen] = useState(true)
  const [starting, setStarting] = useState(true)
  const [drawerOpen, setDrawerOpen] = useState(false)
  const [narrow, setNarrow] = useState(() => window.matchMedia('(max-width: 767px)').matches)
  const [currentModel, setCurrentModel] = useState('')
  const loadingModelRef = useRef<string | null>(null)
  const [loadingModel, setLoadingModel] = useState<string | null>(null)
  const [totalRamGB, setTotalRamGB] = useState(0)
  const [engine, setEngine] = useState<EngineState | null>(null)
  const [engineInstalling, setEngineInstalling] = useState(false)
  const [engineProgress, setEngineProgress] = useState<EngineProgress | null>(null)
  const [engineError, setEngineError] = useState<string | null>(null)
  const engineInstallingRef = useRef(false)
  const [downloadedModels, setDownloadedModels] = useState<string[]>([])
  const [downloadingModel, setDownloadingModel] = useState<string | null>(null)
  const [downloadProgress, setDownloadProgress] = useState(0)
  const [theme, setTheme] = useState<'light' | 'dark' | 'system'>('dark')
  const [helpOpen, setHelpOpen] = useState(false)
  const [paletteOpen, setPaletteOpen] = useState(false)
  const refreshAllModels = useModelStore((st) => st.refresh)

  // Load initial state
  useEffect(() => {
    // Keep the lotus up long enough to be seen, and until the saved settings are applied.
    const shortest = new Promise((done) => setTimeout(done, 1200))
    void Promise.all([loadInitialState(), shortest]).then(() => setStarting(false))
    setupEventListeners()
    void useConvStore.getState().init()
    void refreshAllModels()
  }, [])

  useEffect(() => {
    const query = window.matchMedia('(max-width: 767px)')
    const update = () => setNarrow(query.matches)
    query.addEventListener('change', update)
    return () => query.removeEventListener('change', update)
  }, [])

  useEffect(() => setDrawerOpen(false), [view])

  useEffect(() => {
    if (!drawerOpen) return
    const close = (e: KeyboardEvent) => e.key === 'Escape' && setDrawerOpen(false)
    window.addEventListener('keydown', close)
    return () => window.removeEventListener('keydown', close)
  }, [drawerOpen])

  // The loaded on-device model changes what the model list contains.
  useEffect(() => {
    void refreshAllModels()
  }, [currentModel, refreshAllModels])

  const loadInitialState = async () => {
    try {
      const [models, settings] = await Promise.all([
        invoke<string[]>('list_downloaded_models'),
        invoke<{ model: string; theme: string }>('get_settings'),
      ])
      setDownloadedModels(models)
      invoke<EngineState>('check_engine')
        .then(setEngine)
        .catch(() => setEngine(null))
      invoke<{ ramGb: number }>('get_system_info')
        .then((info) => setTotalRamGB(info.ramGb ?? 0))
        .catch(() => setTotalRamGB(0))
      // A saved preference does not mean llama-server is running; ask the backend.
      setCurrentModel((await invoke<string | null>('get_active_model')) ?? '')
      setTheme(settings.theme as 'light' | 'dark' | 'system')
      const systemTheme = window.matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light'
      applyTheme(settings.theme as 'light' | 'dark' | 'system', systemTheme)
    } catch (err) {
      console.error('Failed to load initial state:', err)
    }
  }

  const setupEventListeners = () => {
    // Listen for download progress events
    const setup = async () => {
      const { listen } = await import('@tauri-apps/api/event')
      const unlistenStarted = await listen('model:download_started', (event) => {
        const { modelId } = event.payload as { modelId: string }
        setDownloadingModel(modelId)
        setDownloadProgress(0)
      })
      const unlistenProgress = await listen('model:download_progress', (event) => {
        const { modelId, progress } = event.payload as { modelId: string; progress: number }
        setDownloadingModel(modelId)
        setDownloadProgress(progress)
        if (progress >= 100) {
          setTimeout(() => {
            setDownloadingModel(null)
            setDownloadProgress(0)
            refreshDownloadedModels()
          }, 1000)
        }
      })
      const unlistenError = await listen('model:download_error', (event) => {
        const { modelId, error } = event.payload as { modelId: string; error: string }
        setDownloadingModel(null)
        setDownloadProgress(0)
        window.alert(`Could not download ${modelId}: ${error}`)
      })
      const unlistenComplete = await listen('model:download_complete', (event) => {
        const { modelId, success } = event.payload as { modelId: string; success: boolean }
        if (success) {
          // Downloaded does not mean loaded, so activate it right away. If a reply is being
          // generated or another model is loading, the user can pick it from the list instead.
          refreshDownloadedModels()
          void handleModelChange(modelId, { automatic: true })
        }
      })
      // The backend unloads the model on idle, on minimize, or if llama-server dies.
      const unlistenUnloaded = await listen('model:unloaded', () => {
        setCurrentModel('')
      })
      const unlistenEngine = await listen('engine:progress', (event) => {
        setEngineProgress(event.payload as EngineProgress)
      })
      return () => {
        unlistenEngine()
        unlistenUnloaded()
        unlistenStarted()
        unlistenProgress()
        unlistenError()
        unlistenComplete()
      }
    }
    setup()
  }

  const applyTheme = (themeSetting: 'light' | 'dark' | 'system', systemTheme: 'light' | 'dark') => {
    const effectiveTheme = themeSetting === 'system' ? systemTheme : themeSetting
    document.documentElement.classList.toggle('dark', effectiveTheme === 'dark')
    document.documentElement.style.background = ''
  }

  // Keep the selected theme synchronized with Settings and the operating system.
  useEffect(() => {
    const media = window.matchMedia('(prefers-color-scheme: dark)')
    const syncSystemTheme = () => applyTheme(theme, media.matches ? 'dark' : 'light')
    const onThemePreferenceChange = (event: Event) => {
      const preference = (event as CustomEvent<'light' | 'dark' | 'system'>).detail
      if (preference) setTheme(preference)
    }

    syncSystemTheme()
    media.addEventListener('change', syncSystemTheme)
    window.addEventListener('aimitra:theme-change', onThemePreferenceChange)
    return () => {
      media.removeEventListener('change', syncSystemTheme)
      window.removeEventListener('aimitra:theme-change', onThemePreferenceChange)
    }
  }, [theme])

  // Keyboard shortcuts (Ctrl/Cmd + 1-5, N, B, /).
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const action = matchShortcut(event)
      if (!action) return
      event.preventDefault()
      if (action.type === 'view') setView(action.view)
      else if (action.type === 'palette') setPaletteOpen((open) => !open)
      else if (action.type === 'new-chat') {
        void useConvStore.getState().select(null)
        setView('chat')
      } else if (action.type === 'focus-composer') {
        setView('chat')
        // The chat page may need a moment to appear before it can take focus.
        setTimeout(() => window.dispatchEvent(new Event('aimitra:focus-composer')), 50)
      } else if (action.type === 'toggle-sidebar') setSidebarOpen((open) => !open)
      else setHelpOpen((open) => !open)
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [])

  const refreshDownloadedModels = async () => {
    try {
      const models = await invoke<string[]>('list_downloaded_models')
      setDownloadedModels(models)
    } catch (err) {
      console.error('Failed to refresh models:', err)
    }
  }

  /** Makes sure llama-server exists, downloading it first when needed. */
  const ensureEngine = async (): Promise<boolean> => {
    if (engineInstallingRef.current) return false
    const status = await invoke<EngineState>('check_engine')
    setEngine(status)
    if (status.installed) return true
    if (!status.canAutoInstall) {
      setEngineError('Install llama-server with your package manager, then restart AiMitra.')
      return false
    }
    engineInstallingRef.current = true
    setEngineInstalling(true)
    setEngineError(null)
    setEngineProgress({ stage: 'looking', progress: 0 })
    try {
      await invoke('install_engine')
      setEngine({ ...status, installed: true })
      return true
    } catch (err) {
      setEngineError(String(err))
      return false
    } finally {
      engineInstallingRef.current = false
      setEngineInstalling(false)
      setEngineProgress(null)
    }
  }

  const handleInstallEngine = () => {
    void ensureEngine()
  }

  /** Installs the engine from a file or folder the user already has (works without internet). */
  const handleInstallEngineFromFile = async (kind: 'file' | 'folder') => {
    if (engineInstallingRef.current) return
    try {
      const { open: openDialog } = await import('@tauri-apps/plugin-dialog')
      const picked = await openDialog(
        kind === 'file'
          ? { multiple: false, directory: false, filters: [{ name: 'llama.cpp engine', extensions: ['zip', 'exe'] }] }
          : { multiple: false, directory: true },
      )
      if (typeof picked !== 'string') return
      engineInstallingRef.current = true
      setEngineInstalling(true)
      setEngineError(null)
      setEngineProgress({ stage: 'extracting', progress: 50 })
      await invoke('install_engine_from_file', { path: picked })
      setEngine(await invoke<EngineState>('check_engine'))
    } catch (err) {
      setEngineError(String(err))
    } finally {
      engineInstallingRef.current = false
      setEngineInstalling(false)
      setEngineProgress(null)
    }
  }

  const handleModelChange = async (modelId: string, options?: { automatic?: boolean }) => {
    if (loadingModelRef.current) return
    loadingModelRef.current = modelId
    // load_model unloads the previous model before starting the new one.
    setLoadingModel(modelId)
    setCurrentModel('')
    try {
      if (!(await ensureEngine())) {
        throw new Error('The AI engine is not installed. Press "Install engine" and try again.')
      }
      await invoke('load_model', { modelId })
      setCurrentModel(modelId)

      // save_settings requires the complete Settings object.
      const settings = await invoke<Record<string, unknown>>('get_settings')
      await invoke('save_settings', { settings: { ...settings, model: modelId } })
    } catch (err) {
      console.error('Failed to load model:', err)
      // The previous model may still be running if the load was refused up front.
      try {
        setCurrentModel((await invoke<string | null>('get_active_model')) ?? '')
      } catch {
        setCurrentModel('')
      }
      const prefix = options?.automatic
        ? 'The download finished, but the model could not start'
        : 'Could not activate this model'
      window.alert(`${prefix}: ${String(err)}`)
    } finally {
      loadingModelRef.current = null
      setLoadingModel(null)
    }
  }

  const handleModelDelete = async (modelId: string) => {
    if (!confirm(`Delete ${MODEL_REGISTRY.find(m => m.id === modelId)?.name || modelId}?`)) return
    try {
      await invoke('delete_model', { modelId })
      setDownloadedModels(prev => prev.filter(m => m !== modelId))
      if (currentModel === modelId) {
        setCurrentModel('')
        await invoke('unload_model')
      }
    } catch (err) {
      console.error('Failed to delete model:', err)
    }
  }

  const expanded = narrow || sidebarOpen

  return (
    <div className="flex h-screen bg-surface-light dark:bg-surface-dark overflow-hidden">
      {starting && (
        <div className="fixed inset-0 z-50 flex flex-col items-center justify-center gap-4 bg-slate-900" role="status">
          <LotusLoader size={112} />
          <p className="text-lg font-semibold text-slate-100">AiMitra</p>
        </div>
      )}
      {/* Sidebar */}
      {narrow && drawerOpen && <div className="fixed inset-0 z-30 bg-black/40" onClick={() => setDrawerOpen(false)} aria-hidden="true" />}
      <aside
        inert={narrow && !drawerOpen ? true : undefined}
        className={cn(
          'flex flex-col border-r border-slate-200 dark:border-slate-700 bg-white/50 dark:bg-slate-900/50 backdrop-blur-sm transition-all duration-300',
          narrow
            ? cn('fixed inset-y-0 left-0 z-40 w-72 max-w-[85vw] bg-white dark:bg-slate-900', !drawerOpen && '-translate-x-full')
            : sidebarOpen ? 'w-64' : 'w-16'
        )}
      >
        {/* Header */}
        <div className="flex items-center justify-between h-16 px-4 border-b border-slate-200 dark:border-slate-700">
          {expanded && (
            <div className="flex items-center gap-2">
              <LotusLoader size={32} animate={false} />
              <span className="font-semibold text-slate-900 dark:text-slate-100">AiMitra</span>
            </div>
          )}
          <button
            onClick={() => (narrow ? setDrawerOpen(false) : setSidebarOpen(!sidebarOpen))}
            className="btn-ghost p-2"
            aria-label={narrow ? 'Close menu' : sidebarOpen ? 'Collapse sidebar' : 'Expand sidebar'}
          >
            {expanded ? <ChevronLeft className="w-5 h-5" /> : <ChevronRight className="w-5 h-5" />}
          </button>
        </div>

        {/* Navigation */}
        <nav className="flex min-h-0 flex-1 flex-col px-2 py-3" role="navigation" aria-label="Main navigation">
          {expanded && (
            <button type="button" onClick={() => setPaletteOpen(true)} className="mb-2 flex w-full items-center gap-2 rounded-lg border border-slate-200 px-3 py-1.5 text-left text-xs text-slate-500 transition hover:border-brand-400 dark:border-slate-700">
              <Search className="h-3.5 w-3.5" /> Jump to… <kbd className="ml-auto rounded bg-slate-100 px-1.5 py-0.5 text-[10px] dark:bg-slate-800">Ctrl K</kbd>
            </button>
          )}
          <div className="space-y-0.5 flex-shrink-0">
            {NAV_GROUPS.map((group) => {
              const target = group.views[0]
              const Icon = VIEW_ICONS[target]
              const active = group.views.includes(view)
              return (
                <button
                  key={group.label}
                  type="button"
                  onClick={() => { setView(target); setDrawerOpen(false) }}
                  className={cn(
                    'flex w-full items-center gap-3 rounded-lg px-3 py-2 text-sm transition-colors',
                    active
                      ? 'bg-brand-50 font-medium text-brand-700 dark:bg-brand-900/30 dark:text-brand-300'
                      : 'text-slate-600 hover:bg-slate-100 hover:text-slate-900 dark:text-slate-400 dark:hover:bg-slate-800 dark:hover:text-slate-100',
                  )}
                  title={expanded ? undefined : group.label}
                  aria-label={group.label}
                  aria-current={active ? 'page' : undefined}
                >
                  <Icon className="h-[18px] w-[18px] flex-shrink-0" aria-hidden="true" />
                  {expanded && <span>{group.label}</span>}
                </button>
              )
            })}
          </div>
          {expanded && <div className="min-h-0 flex-1 overflow-y-auto"><Sidebar onOpen={() => { setView('chat'); setDrawerOpen(false) }} /></div>}
        </nav>

        {expanded && (
          <div className="p-4 border-t border-slate-200 dark:border-slate-700">
            <p className="text-xs text-slate-500 dark:text-slate-400 text-center">
              v{pkg.version} • Private AI workspace
            </p>
          </div>
        )}
      </aside>

      {/* Main Content */}
      <main className="flex-1 flex flex-col overflow-hidden">
        <EngineBanner
          engine={engine}
          progress={engineProgress}
          installing={engineInstalling}
          error={engineError}
          onInstall={handleInstallEngine}
          onInstallFromFile={(kind) => void handleInstallEngineFromFile(kind)}
        />
        {narrow && (
          <div className="flex h-12 flex-shrink-0 items-center gap-2 border-b border-slate-200 px-2 dark:border-slate-700">
            <button type="button" className="btn-ghost p-2" onClick={() => setDrawerOpen(true)} aria-label="Open menu" aria-expanded={drawerOpen}><Menu className="h-5 w-5" /></button>
            <span className="font-semibold text-slate-900 dark:text-slate-100">{groupOf(view).label}</span>
          </div>
        )}
        {groupOf(view).views.length > 1 && (
          <nav aria-label={`${groupOf(view).label} pages`} className="flex flex-shrink-0 gap-1 overflow-x-auto border-b border-slate-200 px-3 py-2 dark:border-slate-700">
            {groupOf(view).views.map((id) => (
              <button
                key={id}
                type="button"
                onClick={() => setView(id)}
                aria-current={view === id ? 'page' : undefined}
                className={cn('whitespace-nowrap rounded-lg px-3 py-1 text-sm', view === id ? 'bg-slate-100 font-medium text-slate-900 dark:bg-slate-800 dark:text-slate-100' : 'text-slate-500 hover:text-slate-900 dark:hover:text-slate-100')}
              >
                {VIEW_LIST.find((v) => v.id === id)!.label}
              </button>
            ))}
          </nav>
        )}
        <div className="flex-1 flex flex-col overflow-hidden">
          {/* Stay mounted so the draft and any running reply survive switching pages. */}
          <div className={cn('flex-1 min-h-0 flex-col overflow-hidden', view === 'chat' ? 'flex' : 'hidden')}>
            <ErrorBoundary>
            <ChatView
              localModels={MODEL_REGISTRY.filter((m) => downloadedModels.includes(m.id))}
              loadingModel={loadingModel}
              onLoadLocal={(id) => void handleModelChange(id)}
              onOpenConnections={() => setView('connections')}
              onOpenModels={() => setView('models')}
            />
            </ErrorBoundary>
          </div>
          <ErrorBoundary key={view}>
          {view === 'workspace' && <WorkspacePanel />}
          {view === 'agent' && <AgentPanel />}
          {view === 'knowledge' && <KnowledgePanel />}
          {view === 'memory' && <MemoryPanel />}
          {view === 'compare' && <ComparePanel />}
          {view === 'connections' && <ConnectionsPanel />}
          {view === 'tools' && <ToolsPanel />}
          {view === 'personalize' && <PersonasPanel />}
          {view === 'models' && (
            <div className="flex-1 overflow-y-auto p-6">
              <div className="max-w-3xl mx-auto">
                <div className="mb-6">
                  <h2 className="text-2xl font-semibold text-slate-900 dark:text-slate-100">Models</h2>
                  <p className="text-slate-600 dark:text-slate-400 mt-1">
                    Download and manage local AI models. All models run entirely on your machine.
                  </p>
                </div>
                <ModelSelector
                  currentModel={currentModel}
                  onModelChange={(id) => void handleModelChange(id)}
                  onModelDelete={handleModelDelete}
                  downloadedModels={downloadedModels}
                  downloadingModel={downloadingModel}
                  downloadProgress={downloadProgress}
                />
              </div>
            </div>
          )}
          {view === 'settings' && (
            <div className="flex-1 overflow-y-auto p-6">
              <div className="max-w-2xl mx-auto">
                <div className="mb-6">
                  <h2 className="text-2xl font-semibold text-slate-900 dark:text-slate-100">Settings</h2>
                  <p className="text-slate-600 dark:text-slate-400 mt-1">
                    Configure model parameters, system performance, and interface preferences.
                  </p>
                </div>
                <SettingsPanel />
              </div>
            </div>
          )}
          </ErrorBoundary>
        </div>

        {helpOpen && <ShortcutsHelp onClose={() => setHelpOpen(false)} />}
        {paletteOpen && <CommandPalette onClose={() => setPaletteOpen(false)} onView={setView} />}
        <ApprovalHost />

        {/* Status Bar */}
        {!narrow && <ErrorBoundary><StatusBar /></ErrorBoundary>}
      </main>
    </div>
  )
}