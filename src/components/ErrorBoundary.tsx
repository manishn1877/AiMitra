import { Component, type ReactNode } from 'react'

/** Keeps one broken page from blanking the whole window. Give it a key to reset it. */
export class ErrorBoundary extends Component<{ children: ReactNode }, { error: Error | null }> {
  state: { error: Error | null } = { error: null }

  static getDerivedStateFromError(error: Error) {
    return { error }
  }

  render() {
    if (!this.state.error) return this.props.children
    return (
      <div role="alert" className="flex flex-1 flex-col items-center justify-center gap-3 p-6 text-center">
        <p className="font-medium text-slate-900 dark:text-slate-100">This page hit an error.</p>
        <p className="max-w-md text-sm text-slate-500">{this.state.error.message}</p>
        <button type="button" className="btn-primary px-3 py-1.5 text-sm" onClick={() => this.setState({ error: null })}>Try again</button>
      </div>
    )
  }
}
