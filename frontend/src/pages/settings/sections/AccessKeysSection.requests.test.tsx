import '@testing-library/jest-dom/vitest'
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { QueryClientProvider } from '@tanstack/react-query'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import en from '@/i18n/locales/en.json'
import type { AccessKey } from '@/features/accessKeys/api'

// The section over its real hooks and API module, in front of a small server that keeps the
// backend's rules: AccessKeysSection.test.tsx mocks the hooks, so it cannot see a wrong address
// nor a list that is not refreshed.
const server = vi.hoisted(() => ({ keys: [] as AccessKey[], deletes: [] as string[], failWith: 0 }))

vi.mock('@/lib/api-client', () => {
  const refuse = (status: number, detail: string) => Promise.reject({ response: { status, data: { detail } } })
  return {
    api: {
      get: async () => ({ data: [...server.keys] }),
      delete: (url: string) => {
        server.deletes.push(url)
        if (server.failWith) return refuse(server.failWith, 'Unavailable')
        const [, revokedOnly, id] = /^\/access-keys\/(revoked\/)?(\d+)$/.exec(url) ?? []
        const found = server.keys.find((k) => k.id === Number(id) && (!revokedOnly || k.revokedAt))
        if (!found) return refuse(404, revokedOnly ? 'Revoked access key not found' : 'Access key not found')
        server.keys = revokedOnly
          ? server.keys.filter((k) => k !== found)
          : server.keys.map((k) => (k === found ? { ...k, revokedAt: '2026-03-02T09:00:00Z' } : k))
        return Promise.resolve({ data: null })
      },
    },
  }
})

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, opts?: Record<string, unknown>) => {
      const value = key
        .split('.')
        .reduce<unknown>((acc, part) => (acc as Record<string, unknown> | undefined)?.[part], en)
      const str = typeof value === 'string' ? value : key
      return Object.entries(opts ?? {}).reduce((acc, [k, v]) => acc.replace(`{{${k}}}`, String(v)), str)
    },
    i18n: { language: 'en', resolvedLanguage: 'en' },
  }),
}))

// zustand stores read localStorage at module evaluation (node 26 jsdom gap).
const stored = new Map<string, string>()
const storage = {
  getItem: (k: string) => stored.get(k) ?? null,
  setItem: (k: string, v: string) => void stored.set(k, v),
  removeItem: (k: string) => void stored.delete(k),
  clear: () => stored.clear(),
  key: () => null,
  length: 0,
} as Storage
vi.stubGlobal('localStorage', storage)
vi.stubGlobal('sessionStorage', storage)
vi.stubGlobal('ResizeObserver', class { observe() {} unobserve() {} disconnect() {} })
vi.stubGlobal('matchMedia', (query: string) => ({
  matches: false,
  media: query,
  addEventListener: () => {},
  removeEventListener: () => {},
}))

const { AccessKeysSection } = await import('./AccessKeysSection')
const { createQueryClient } = await import('@/lib/query-client')

const ak = en.accessKeys
const REVOKE = 'Revoke the Old laptop key'
const DELETE = 'Delete the Old laptop key'

function oldLaptop(revokedAt: string | null): AccessKey {
  return {
    id: 7,
    name: 'Old laptop',
    keyPrefix: 'psk_synt',
    scopes: ['accounts:read'],
    expiresAt: null,
    lastUsedAt: null,
    revokedAt,
    createdAt: '2026-01-15T10:00:00Z',
  }
}

async function open(keys: AccessKey[], button: string) {
  server.keys = keys
  render(
    <QueryClientProvider client={createQueryClient()}>
      <AccessKeysSection />
    </QueryClientProvider>,
  )
  await screen.findByRole('button', { name: button })
}

async function confirm(button: string, action: string) {
  fireEvent.click(await screen.findByRole('button', { name: button }))
  fireEvent.click(within(await screen.findByRole('alertdialog')).getByRole('button', { name: action }))
}

describe('AccessKeysSection requests', () => {
  beforeEach(() => {
    server.deletes = []
    server.failWith = 0
  })

  it('revokes a key, then deletes it through its own route, and the row leaves', async () => {
    await open([oldLaptop(null)], REVOKE)
    await confirm(REVOKE, ak.revoke)
    await confirm(DELETE, en.common.delete)
    expect(await screen.findByText(ak.empty)).toBeInTheDocument()
    await waitFor(() => expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument())
    expect(server.deletes).toEqual(['/access-keys/7', '/access-keys/revoked/7'])
  })

  // Deleted in another tab, or by a first call whose answer was lost: the row on screen is stale,
  // and without a refresh every new try would fail on it again.
  it.each([
    { action: 'delete', revokedAt: '2026-03-02T09:00:00Z', button: DELETE, label: en.common.delete },
    { action: 'revoke', revokedAt: null, button: REVOKE, label: ak.revoke },
  ])('drops the row of a key already gone when asked to $action it', async ({ revokedAt, button, label }) => {
    await open([oldLaptop(revokedAt)], button)
    server.keys = []
    await confirm(button, label)
    expect(await screen.findByRole('alert')).toBeInTheDocument()
    expect(screen.queryByText('Old laptop')).not.toBeInTheDocument()
  })

  it('keeps the row and says so when the server fails', async () => {
    await open([oldLaptop('2026-03-02T09:00:00Z')], DELETE)
    server.failWith = 500
    await confirm(DELETE, en.common.delete)
    expect(await screen.findByRole('alert')).toHaveTextContent(en.common.errors.serverError)
    expect(screen.getByText('Old laptop')).toBeInTheDocument()
  })
})
