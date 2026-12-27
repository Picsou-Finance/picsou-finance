import { createContext, useCallback, useContext, useState } from 'react'
import type { SidecarSessionStatus } from '@/types/api'

/**
 * Set around a connector panel opened to sign in, from the Sync all dialog: called once the bank
 * accepted the login. Null on the Sync page and in the add-account dialog.
 */
export const SignInContext = createContext<(() => void) | null>(null)

/**
 * Signing in over a session the server still holds. A login the bank stopped accepting stays
 * active on the server until a sync finds out, or fails for a reason only a new login repairs. The
 * server replaces the old session when the new login succeeds, so nothing has to be disconnected
 * first: the panel only has to act as if it were not `connected`, which brings its form back.
 */
export function useSignInAgain(active: boolean) {
  const onSignedIn = useContext(SignInContext)
  const requested = onSignedIn !== null
  const [pending, setPending] = useState(requested)
  const start = useCallback(() => setPending(true), [])
  /** Back to the session that is there: the new one once the login went through, else the old one. */
  const close = useCallback(() => setPending(false), [])
  /** The login went through and its import is queued: the dialog takes over from here. */
  const done = useCallback(() => {
    setPending(false)
    onSignedIn?.()
  }, [onSignedIn])
  return {
    /** Whether the panel shows an open session rather than its sign-in form. */
    connected: active && !pending,
    /** The member is on the form by choice: why the old session failed has been said already. */
    signingIn: pending,
    /** The panel was opened to sign in, from the Sync all dialog, which has its own way back. */
    requested,
    start,
    close,
    done,
    /** Set while the member can still change their mind and keep the old session. */
    cancel: active && pending && !requested ? close : undefined,
  }
}

type SessionStamp = Pick<SidecarSessionStatus, 'isActive' | 'syncStatus' | 'lastSyncCompletedAt'>

/**
 * Whether `now` is another session than the one read before the login. The old one stays active
 * until it is replaced, so `isActive` alone would take it for the new one. A new session starts
 * with no import behind it.
 */
export function isNewSession(before: SessionStamp | undefined, now: SessionStamp): boolean {
  if (!now.isActive) return false
  if (!before?.isActive) return true
  return now.syncStatus !== before.syncStatus || now.lastSyncCompletedAt !== before.lastSyncCompletedAt
}
