import '@testing-library/jest-dom/vitest'
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { QueryClientProvider } from '@tanstack/react-query'
import { AxiosError } from 'axios'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import en from '@/i18n/locales/en.json'
import type { AccessKey } from '@/features/accessKeys/api'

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

// The API client sends the whole page to /error/500 when a read fails: the address is watched.
const address = { href: '/settings', pathname: '/settings', search: '', origin: 'http://localhost', hostname: 'localhost', protocol: 'http:' }
Object.defineProperty(window, 'location', { value: address, configurable: true, writable: true })

const { AccessKeysSection } = await import('./AccessKeysSection')
const { createQueryClient } = await import('@/lib/query-client')
const { api } = await import('@/lib/api-client')

// The section over its real hooks and API client, in front of a small server that keeps the
// backend's rules: AccessKeysSection.test.tsx mocks the hooks, so it cannot see a wrong address
// nor a list that is not refreshed.
const server = { keys: [] as AccessKey[], calls: [] as string[], down: false }

function answer(method: string, url: string): { status: number; data: unknown } {
  if (server.down) return { status: 502, data: null }
  if (method === 'get') return { status: 200, data: [...server.keys] }
  const [, revokedOnly, id] = /^\/access-keys\/(revoked\/)?(\d+)$/.exec(url) ?? []
  const found = server.keys.find((k) => k.id === Number(id) && (!revokedOnly || k.revokedAt))
  if (!found) {
    return { status: 404, data: { detail: revokedOnly ? 'Revoked access key not found' : 'Access key not found' } }
  }
  server.keys = revokedOnly
    ? server.keys.filter((k) => k !== found)
    : server.keys.map((k) => (k === found ? { ...k, revokedAt: '2026-03-02T09:00:00Z' } : k))
  return { status: 204, data: null }
}

api.defaults.adapter = async (config) => {
  const [method, url] = [config.method ?? '', config.url ?? '']
  server.calls.push(`${method} ${url}`)
  const response = { ...answer(method, url), statusText: '', headers: {}, config }
  if (response.status >= 400) throw new AxiosError('Refused', undefined, config, {}, response)
  return response
}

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
    server.calls = []
    server.down = false
    address.href = '/settings'
  })

  it('revokes a key, then deletes it through its own route, and the row leaves', async () => {
    await open([oldLaptop(null)], REVOKE)
    await confirm(REVOKE, ak.revoke)
    await confirm(DELETE, en.common.delete)
    expect(await screen.findByText(ak.empty)).toBeInTheDocument()
    await waitFor(() => expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument())
    expect(server.calls.filter((call) => call.startsWith('delete'))).toEqual([
      'delete /access-keys/7',
      'delete /access-keys/revoked/7',
    ])
  })

  const EITHER_ACTION = [
    { action: 'delete', revokedAt: '2026-03-02T09:00:00Z', button: DELETE, label: en.common.delete },
    { action: 'revoke', revokedAt: null, button: REVOKE, label: ak.revoke },
  ]

  // Deleted in another tab, or by a first call whose answer was lost: the row on screen is stale,
  // and without a refresh every new try would fail on it again.
  it.each(EITHER_ACTION)('drops the row of a key already gone when asked to $action it', async ({ revokedAt, button, label }) => {
    await open([oldLaptop(revokedAt)], button)
    server.keys = []
    await confirm(button, label)
    expect(await screen.findByRole('alert')).toBeInTheDocument()
    await waitFor(() => expect(screen.queryByText('Old laptop')).not.toBeInTheDocument())
  })

  // Reading the list again from a server that is down would replace the page with /error/500.
  it.each(EITHER_ACTION)('says in the dialog that the server failed to $action', async ({ revokedAt, button, label }) => {
    await open([oldLaptop(revokedAt)], button)
    server.calls = []
    server.down = true
    await confirm(button, label)
    expect(await screen.findByRole('alert')).toHaveTextContent(en.common.errors.serverError)
    expect(server.calls).toHaveLength(1)
    expect(address.href).toBe('/settings')
    expect(screen.getByText('Old laptop')).toBeInTheDocument()
  })
})
