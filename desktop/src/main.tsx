import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import { App } from './App'
import type { Events, Ipc } from './ipc'
import './styles.css'

/**
 * Inside the app the window talks to Rust. In a plain browser (`npm run dev`, or a build with `--mode mock`)
 * there is no Rust side, so the sample backend answers. A normal build does not contain the sample backend:
 * the condition below is false at build time and the import is left out.
 */
async function backend(): Promise<{ ipc?: Ipc; events?: Events }> {
  const inApp = '__TAURI_INTERNALS__' in window
  if (!inApp && (import.meta.env.DEV || import.meta.env.MODE === 'mock')) {
    const { browserBackend } = await import('./mock/browser')
    return browserBackend()
  }
  return {}
}

void backend().then((props) => {
  createRoot(document.getElementById('root')!).render(
    <StrictMode>
      <App {...props} />
    </StrictMode>,
  )
})
