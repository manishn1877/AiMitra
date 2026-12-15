import { Cpu, Loader2, AlertTriangle } from 'lucide-react'

export interface EngineState {
  installed: boolean
  canAutoInstall: boolean
}

export interface EngineProgress {
  stage: 'looking' | 'downloading' | 'extracting' | 'done'
  progress: number
}

const STAGE_TEXT: Record<EngineProgress['stage'], string> = {
  looking: 'Finding the latest engine…',
  downloading: 'Downloading the engine…',
  extracting: 'Unpacking the engine…',
  done: 'Engine ready',
}

interface EngineBannerProps {
  engine: EngineState | null
  progress: EngineProgress | null
  installing: boolean
  error: string | null
  onInstall: () => void
  /** Installs the engine from a file or folder the user already has (no internet needed). */
  onInstallFromFile: (kind: 'file' | 'folder') => void
}

/** Shown only while the AI engine (llama-server) is missing or being installed. */
export function EngineBanner({ engine, progress, installing, error, onInstall, onInstallFromFile }: EngineBannerProps) {
  if (!engine || (engine.installed && !installing)) return null

  if (installing) {
    const percent = Math.round(progress?.progress ?? 0)
    return (
      <div className="border-b border-brand-200 bg-brand-50 px-4 py-3 dark:border-brand-900 dark:bg-brand-900/20" role="status">
        <div className="flex items-center gap-2 text-sm text-brand-800 dark:text-brand-200">
          <Loader2 className="h-4 w-4 animate-spin" aria-hidden="true" />
          <span>{STAGE_TEXT[progress?.stage ?? 'looking']}</span>
          {progress?.stage === 'downloading' && <span className="ml-auto tabular-nums">{percent}%</span>}
        </div>
        {progress?.stage === 'downloading' && (
          <div className="mt-2 h-1.5 overflow-hidden rounded-full bg-brand-100 dark:bg-brand-900/50">
            <div className="h-full bg-brand-500 transition-all" style={{ width: `${percent}%` }} />
          </div>
        )}
      </div>
    )
  }

  return (
    <div className="border-b border-amber-200 bg-amber-50 px-4 py-3 dark:border-amber-900 dark:bg-amber-900/20" role="alert">
      <div className="flex flex-wrap items-center gap-3 text-sm text-amber-900 dark:text-amber-100">
        {engine.canAutoInstall ? (
          <Cpu className="h-4 w-4 flex-shrink-0" aria-hidden="true" />
        ) : (
          <AlertTriangle className="h-4 w-4 flex-shrink-0" aria-hidden="true" />
        )}
        <span className="min-w-0 flex-1">
          {engine.canAutoInstall
            ? 'AiMitra needs its small CPU engine (llama.cpp) once. It downloads from the official llama.cpp releases on GitHub.'
            : 'The AI engine (llama-server from llama.cpp) is not installed. Install it with your package manager and restart AiMitra.'}
          {error && <span className="mt-1 block text-red-700 dark:text-red-300">{error}</span>}
        </span>
        <div className="flex flex-wrap gap-2">
          {engine.canAutoInstall && (
            <button type="button" onClick={onInstall} className="btn-primary px-3 py-1.5 text-sm">
              Install engine
            </button>
          )}
          <button type="button" onClick={() => onInstallFromFile('file')} className="btn-secondary px-3 py-1.5 text-sm" title="Choose the llama.cpp .zip you already have">
            No internet? Use a file
          </button>
          <button type="button" onClick={() => onInstallFromFile('folder')} className="btn-secondary px-3 py-1.5 text-sm" title="Choose a folder that contains llama-server">
            Use a folder
          </button>
        </div>
      </div>
    </div>
  )
}
