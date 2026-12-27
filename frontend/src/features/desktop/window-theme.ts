import type { Theme } from '@/lib/theme'

interface TauriGlobal {
  core?: { invoke?: (cmd: string, args?: Record<string, unknown>) => Promise<unknown> }
}

/** Gives the desktop window's own frame the theme of the page. Nothing to do in a browser. */
export function setDesktopTheme(theme: Theme) {
  const invoke = (window as Window & { __TAURI__?: TauriGlobal }).__TAURI__?.core?.invoke
  // A frame left in the wrong colour is no reason to bother anyone, least of all at startup.
  void invoke?.('set_desktop_theme', { theme }).catch(() => undefined)
}
