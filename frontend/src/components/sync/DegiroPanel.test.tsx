import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

const { post } = vi.hoisted(() => ({ post: vi.fn() }))
let statusFails = false
vi.mock('@/lib/api-client', () => ({ api: {
  get: async () => {
    if (statusFails) throw new Error('Network Error')
    return { data: { isActive: false, status: null, lastSyncedAt: null } }
  },
  post,
} }))
vi.mock('react-i18next', () => ({ useTranslation: () => ({ t: (key: string) => key }) }))

const { DegiroPanel } = await import('./DegiroPanel')

beforeEach(() => {
  post.mockReset()
  statusFails = false
})
afterEach(() => vi.useRealTimers())

it('requires a six-digit DEGIRO code and keeps leading zeroes', async () => {
  post.mockResolvedValueOnce({ data: { processId: 'p1', totpRequired: true } })
    .mockResolvedValueOnce({ data: { isActive: true } })
  render(<QueryClientProvider client={new QueryClient()}><DegiroPanel /></QueryClientProvider>)
  fireEvent.change(await screen.findByLabelText('sync.degiro.username'), { target: { value: 'sample' } })
  expect(screen.getByText('sync.degiro.scope')).toBeVisible()
  const password = screen.getByLabelText('sync.degiro.password')
  expect(password).toHaveAttribute('type', 'password')
  fireEvent.change(password, { target: { value: 'synthetic' } })
  const submit = () => screen.getByRole('button', { name: 'sync.degiro.connect' })
  fireEvent.click(submit())
  const code = await screen.findByLabelText('sync.degiro.totpCode')
  fireEvent.change(code, { target: { value: '0012' } })
  // Never greyed out: a short code is refused under the field.
  fireEvent.click(submit())
  expect(screen.getAllByText('sync.field.digitsExact').length).toBeGreaterThan(0)
  expect(post).toHaveBeenCalledTimes(1)
  fireEvent.change(code, { target: { value: '001234' } })
  fireEvent.click(submit())
  await waitFor(() => expect(post).toHaveBeenLastCalledWith('/degiro/auth/complete', { processId: 'p1', code: '001234' }))
})

it('keeps the code form when the status read after a network cut fails', async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true })
  post.mockResolvedValueOnce({ data: { processId: 'p1', totpRequired: true } })
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  render(<QueryClientProvider client={client}><DegiroPanel /></QueryClientProvider>)
  fireEvent.change(await screen.findByLabelText('sync.degiro.username'), { target: { value: 'sample' } })
  fireEvent.change(screen.getByLabelText('sync.degiro.password'), { target: { value: 'synthetic' } })
  fireEvent.click(screen.getByRole('button', { name: 'sync.degiro.connect' }))
  fireEvent.change(await screen.findByLabelText('sync.degiro.totpCode'), { target: { value: '0012' } })

  // The status has no regular read: a stale one (30 s) is read again when the browser is back online.
  statusFails = true
  await act(() => vi.advanceTimersByTimeAsync(31_000))
  window.dispatchEvent(new Event('offline'))
  window.dispatchEvent(new Event('online'))
  await act(() => vi.advanceTimersByTimeAsync(1_000))
  expect(client.getQueryCache().findAll({ predicate: query => query.state.status === 'error' })).toHaveLength(1)
  expect(screen.queryByRole('alert')).not.toBeInTheDocument()
  expect(screen.getByLabelText('sync.degiro.totpCode')).toHaveValue('0012')
})
