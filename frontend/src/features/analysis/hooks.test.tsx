import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { renderHook, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { useAppStore } from '@/stores/app-store'
import type { MemberProfile } from '@/types/api'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, options?: Record<string, unknown>) =>
      options ? `${key}:${Object.values(options).join(',')}` : key,
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))

let profile: Partial<MemberProfile> | undefined
vi.mock('@/features/profile/hooks', () => ({
  useMemberProfile: () => ({ data: profile }),
}))

const projection = vi.fn()
vi.mock('./api', () => ({ analysisApi: { projection: (years: number) => projection(years) } }))

const { useProjection, useProjectionDateLabel } = await import('./hooks')

/**
 * Unmounts before returning: the hook subscribes to the app store, and leaving an instance
 * mounted while a later case calls setState re-renders it outside act() and fills the run with
 * warnings the next reader has to triage.
 */
function label(date: string) {
  const { result, unmount } = renderHook(() => useProjectionDateLabel())
  const rendered = result.current(date)
  unmount()
  return rendered
}

beforeEach(() => {
  profile = undefined
  useAppStore.setState({ dateFormat: 'locale' })
})

describe('useProjection', () => {
  // The horizon switch is inside what it reloads: emptied, the tab scrolled back to its top and the
  // switch left the finger that had just pressed it.
  it('keeps the previous horizon on screen while the next one loads', async () => {
    projection.mockImplementation((years: number) =>
      years === 20 ? Promise.resolve({ years: 20 }) : new Promise(() => {}),
    )
    const client = new QueryClient()
    const { result, rerender, unmount } = renderHook(({ years }) => useProjection(years), {
      initialProps: { years: 20 },
      wrapper: ({ children }) => <QueryClientProvider client={client}>{children}</QueryClientProvider>,
    })
    await waitFor(() => expect(result.current.data).toEqual({ years: 20 }))

    rerender({ years: 30 })
    expect(projection).toHaveBeenLastCalledWith(30)
    expect(result.current.data).toEqual({ years: 20 })
    unmount()
  })
})

describe('useProjectionDateLabel', () => {
  // The bug: the tooltip printed the payload's raw yyyy-MM-dd, so someone who had chosen a
  // format in Settings saw one shape here and another everywhere else in the app.
  it('writes the date in the format chosen in settings', () => {
    expect(label('2042-08-31').date).toBe('31/08/2042')

    useAppStore.setState({ dateFormat: 'iso' })
    expect(label('2042-08-31').date).toBe('31-08-2042')
  })

  it('adds the age the member will be on that date', () => {
    profile = { birthDate: '1998-09-20' }

    // 31 August is before the September birthday, so 43 rather than 44 — which is the whole
    // reason this is computed per point instead of reusing the profile's current age.
    // Apart from the date: the tooltip gives it a line of its own rather than a « · » run.
    expect(label('2042-08-31')).toEqual({ date: '31/08/2042', age: 'analysis.projection.atAge:43' })
    expect(label('2042-09-20')).toEqual({ date: '20/09/2042', age: 'analysis.projection.atAge:44' })
  })

  it('shows the date alone when no birth date is stated', () => {
    profile = { birthDate: null }
    expect(label('2042-08-31')).toEqual({ date: '31/08/2042', age: null })
  })

  it('shows the date alone before the profile has loaded', () => {
    profile = undefined
    expect(label('2042-08-31')).toEqual({ date: '31/08/2042', age: null })
  })
})
