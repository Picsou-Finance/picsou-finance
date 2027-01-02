import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

const { apiGet, apiPost } = vi.hoisted(() => ({ apiGet: vi.fn(), apiPost: vi.fn() }))
vi.mock('@/lib/api-client', () => ({ api: { get: apiGet, post: apiPost, delete: vi.fn() } }))
vi.mock('react-i18next', () => ({ useTranslation: () => ({ t: (key: string) => key }) }))

const { XtbPanel } = await import('./XtbPanel')

const DISCONNECTED = {
  isActive: false, syncStatus: 'IDLE', lastSyncStartedAt: null, lastSyncCompletedAt: null, lastSyncError: null,
  credentialsRemembered: false,
}
const CONNECTED = { ...DISCONNECTED, isActive: true, syncStatus: 'QUEUED', credentialsRemembered: true }

function type(label: RegExp, value: string) {
  fireEvent.change(screen.getByLabelText(label), { target: { value } })
}

describe('XtbPanel', () => {
  beforeEach(() => {
    vi.resetAllMocks()
  })

  it('signs in with the login, keeps the code form after a wrong code, and says the login is remembered', async () => {
    apiGet.mockResolvedValue({ data: DISCONNECTED })
    apiPost.mockImplementation((url: string, body: { code?: string }) => {
      if (url === '/xtb/auth/initiate') {
        return Promise.resolve({ data: { processId: 'p-1', mfaRequired: true, mfaType: 'SMS' } })
      }
      if (body.code === '000000') return Promise.reject({ response: { status: 422, data: { code: 'INVALID_OTP' } } })
      apiGet.mockResolvedValue({ data: CONNECTED })
      return Promise.resolve({ data: CONNECTED })
    })
    const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
    render(<QueryClientProvider client={client}><XtbPanel /></QueryClientProvider>)

    await screen.findByLabelText(/sync\.xtb\.login/)
    type(/sync\.xtb\.login/, 'a@example.com')
    type(/sync\.xtb\.password/, 'secret')
    fireEvent.click(screen.getByLabelText(/sync\.xtb\.remember/))
    fireEvent.submit(document.querySelector('form')!)

    await screen.findByLabelText(/sync\.xtb\.otpCode/)
    expect(apiPost).toHaveBeenCalledWith('/xtb/auth/initiate', {
      login: 'a@example.com', password: 'secret', remember: true,
    })
    type(/sync\.xtb\.otpCode/, '000000')
    fireEvent.submit(document.querySelector('form')!)
    expect(await screen.findByText('sync.xtb.errors.invalidCode')).toBeInTheDocument()

    type(/sync\.xtb\.otpCode/, '123456')
    fireEvent.submit(document.querySelector('form')!)
    expect(await screen.findByText('sync.xtb.credentialsRemembered')).toBeInTheDocument()
    await waitFor(() => expect(document.querySelector('form')).toBeNull())
  })
})
