import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { TelemetrySettings } from '@/types/api'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string) => key }),
}))
vi.mock('sonner', () => ({ toast: { error: vi.fn() } }))
const { toast } = await import('sonner')

const api = vi.hoisted(() => ({ updateTelemetry: vi.fn() }))
vi.mock('@/features/admin/api', () => ({ adminApi: api }))
const telemetry = vi.hoisted(() => ({ shutdownTelemetry: vi.fn() }))
vi.mock('@/lib/telemetry', () => telemetry)

const { TelemetrySection } = await import('./TelemetrySection')

function renderSection(settings: TelemetrySettings) {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  return render(
    <QueryClientProvider client={qc}>
      <TelemetrySection settings={settings} />
    </QueryClientProvider>,
  )
}

describe('TelemetrySection', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    api.updateTelemetry.mockResolvedValue(undefined)
  })

  it('says what is shared and what never is', () => {
    renderSection({ available: true, consent: 'DISABLED' })
    expect(screen.getByText('telemetry.consent.never1')).toBeInTheDocument()
    expect(screen.getByText('telemetry.consent.collected1')).toBeInTheDocument()
  })

  it('reflects the consent state', () => {
    renderSection({ available: true, consent: 'ENABLED' })
    const toggle = screen.getByRole('switch')
    expect(toggle).toBeChecked()
    expect(toggle).toHaveAccessibleDescription('telemetry.section.toggleHint')
  })

  it('turning on PUTs enabled=true and does not shut the SDK down', async () => {
    renderSection({ available: true, consent: 'DISABLED' })
    fireEvent.click(screen.getByRole('switch'))
    await waitFor(() => expect(api.updateTelemetry).toHaveBeenCalledWith(true))
    expect(telemetry.shutdownTelemetry).not.toHaveBeenCalled()
  })

  it('turning off PUTs enabled=false then shuts the SDK down immediately', async () => {
    renderSection({ available: true, consent: 'ENABLED' })
    fireEvent.click(screen.getByRole('switch'))
    await waitFor(() => expect(api.updateTelemetry).toHaveBeenCalledWith(false))
    await waitFor(() => expect(telemetry.shutdownTelemetry).toHaveBeenCalledTimes(1))
  })

  it('says so and goes back to the saved position when the change is refused', async () => {
    api.updateTelemetry.mockRejectedValue(new Error('409'))
    renderSection({ available: true, consent: 'DISABLED' })
    const toggle = screen.getByRole('switch')
    fireEvent.click(toggle)
    await waitFor(() => expect(toast.error).toHaveBeenCalledWith('telemetry.section.error'))
    await waitFor(() => expect(toggle).not.toBeChecked())
    expect(telemetry.shutdownTelemetry).not.toHaveBeenCalled()
  })
})
