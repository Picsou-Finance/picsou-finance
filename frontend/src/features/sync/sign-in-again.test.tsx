import { act, renderHook } from '@testing-library/react'
import type { ReactNode } from 'react'
import { describe, expect, it, vi } from 'vitest'
import { SignInContext, isNewSession, useSignInAgain } from './sign-in-again'

const fromDialog = (onSignedIn: () => void) => ({ children }: { children: ReactNode }) => (
  <SignInContext value={onSignedIn}>{children}</SignInContext>
)

describe('useSignInAgain', () => {
  it('shows the open session until the member asks to sign in again, and gives it back on cancel', () => {
    const { result } = renderHook(() => useSignInAgain(true))
    expect(result.current.connected).toBe(true)
    expect(result.current.cancel).toBeUndefined()

    act(() => result.current.start())
    expect(result.current.connected).toBe(false)

    act(() => result.current.cancel?.())
    expect(result.current.connected).toBe(true)
  })

  it('starts on the form from the Sync all dialog, which hears of the login once', () => {
    const onSignedIn = vi.fn()
    const { result } = renderHook(() => useSignInAgain(true), { wrapper: fromDialog(onSignedIn) })
    expect(result.current.connected).toBe(false)
    expect(result.current.cancel).toBeUndefined()

    act(() => result.current.done())
    expect(result.current.connected).toBe(true)
    expect(onSignedIn).toHaveBeenCalledOnce()
  })
})

describe('isNewSession', () => {
  const session = { isActive: true, syncStatus: 'FAILED', lastSyncCompletedAt: '2026-08-10T08:00:00Z' } as const

  it('does not take the old session, still active, for the new one', () => {
    expect(isNewSession(session, session)).toBe(false)
    expect(isNewSession(session, { ...session, isActive: false })).toBe(false)
  })

  it('knows the new one by the import it has not run yet, or by being the first', () => {
    expect(isNewSession(session, { ...session, syncStatus: 'QUEUED', lastSyncCompletedAt: null })).toBe(true)
    expect(isNewSession(undefined, session)).toBe(true)
    expect(isNewSession({ ...session, isActive: false }, session)).toBe(true)
  })
})
