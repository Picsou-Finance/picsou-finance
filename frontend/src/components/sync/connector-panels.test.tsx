import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { SignInContext } from '@/features/sync/sign-in-again'
import type { PanelConnectorId } from './connector-panels'

const { apiGet, apiPost, apiDelete } = vi.hoisted(() => ({ apiGet: vi.fn(), apiPost: vi.fn(), apiDelete: vi.fn() }))
vi.mock('@/lib/api-client', () => ({ api: { get: apiGet, post: apiPost, delete: apiDelete } }))
vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string) => key, i18n: { exists: () => true } }),
}))

const { CONNECTOR_PANELS } = await import('./connector-panels')

/** An open session whose last import failed, in the shape of either family of status. */
const FAILED_SESSION = {
  isActive: true, syncStatus: 'FAILED', lastSyncError: 'UPSTREAM_UNAVAILABLE', expiresAt: null,
  lastSyncStartedAt: null, lastSyncCompletedAt: '2026-08-10T08:00:00Z', unsupported: [], unsupportedCount: 0,
  connected: true, connectionId: 1, status: 'ERROR', lastSyncedAt: '2026-08-09T08:00:00Z',
}
/** DEGIRO has a word of its own for it. */
const statusOf = (id: PanelConnectorId) => id === 'degiro' ? { ...FAILED_SESSION, status: 'FAILED' } : FAILED_SESSION

// Revolut and Louve Invest sign in on a page of their own: there is no form to bring back.
const IDS = (Object.keys(CONNECTOR_PANELS) as PanelConnectorId[]).filter((id) => id !== 'revolut' && id !== 'louve')

function renderPanel(id: PanelConnectorId, onSignedIn: (() => void) | null = null) {
  apiGet.mockImplementation((url: string) => url.endsWith('/status')
    ? Promise.resolve({ data: statusOf(id) })
    : Promise.resolve({ data: [] }))
  const Panel = CONNECTOR_PANELS[id]
  const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
  render(
    <QueryClientProvider client={client}>
      <MemoryRouter><SignInContext value={onSignedIn}><Panel /></SignInContext></MemoryRouter>
    </QueryClientProvider>,
  )
}

/** What a member types a login in. */
const fields = () => document.querySelectorAll('form input:not([type="checkbox"])')

describe('every connector panel over a session whose sync failed', () => {
  beforeEach(() => {
    apiGet.mockReset()
    apiPost.mockReset()
    apiDelete.mockReset()
  })

  it.each(IDS)('%s: signs in again without disconnecting, and can go back to the session', async (id) => {
    renderPanel(id)

    const again = await screen.findByRole('button', { name: 'sync.all.actions.reconnect' })
    expect(fields()).toHaveLength(0)
    fireEvent.click(again)

    await waitFor(() => expect(fields().length).toBeGreaterThan(0))
    fireEvent.click(screen.getByRole('button', { name: 'common.cancel' }))
    expect(await screen.findByRole('button', { name: 'sync.all.actions.reconnect' })).toBeInTheDocument()
    expect(fields()).toHaveLength(0)
    expect(apiDelete).not.toHaveBeenCalled()
  })

  it.each(['bourso', 'fortuneo', 'bnp', 'lbp'] as const)('%s: a refused login is forgotten with the attempt', async (id) => {
    apiPost.mockRejectedValue({ response: { status: 401, data: { code: 'INVALID_CREDENTIALS', detail: 'INVALID_CREDENTIALS' } } })
    renderPanel(id)
    fireEvent.click(await screen.findByRole('button', { name: 'sync.all.actions.reconnect' }))
    await waitFor(() => expect(fields().length).toBeGreaterThan(0))
    fields().forEach((field) => fireEvent.change(field, { target: { value: '12345678' } }))
    fireEvent.submit(document.querySelector('form')!)
    const refused = (await screen.findByRole('alert')).textContent

    fireEvent.click(await screen.findByRole('button', { name: 'common.cancel' }))
    expect(await screen.findByRole('button', { name: 'sync.all.actions.reconnect' })).toBeInTheDocument()
    expect(screen.getByRole('alert').textContent).not.toBe(refused)
  })

  it.each(IDS)('%s: opened to sign in, starts on the form, with the dialog\'s own way back', async (id) => {
    renderPanel(id, vi.fn())

    await waitFor(() => expect(fields().length).toBeGreaterThan(0))
    // The failure that led here was said on the row: the form does not open on it.
    expect(screen.queryByRole('alert')).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'sync.all.actions.reconnect' })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'common.cancel' })).not.toBeInTheDocument()
  })
})
