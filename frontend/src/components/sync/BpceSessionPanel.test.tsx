import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { ReactNode } from 'react'

const { apiGet } = vi.hoisted(() => ({ apiGet: vi.fn() }))

vi.mock('@/lib/api-client', () => ({
  api: { get: apiGet, post: vi.fn(), delete: vi.fn() },
}))

// Interpolation options are appended to the key so tests can assert on the count.
vi.mock('react-i18next', () => {
  const t = (key: string, options?: Record<string, unknown>) =>
    options && Object.keys(options).length > 0 ? `${key} ${JSON.stringify(options)}` : key
  return { useTranslation: () => ({ t }) }
})

const { BanquePopulairePanel } = await import('./BanquePopulairePanel')

const CONNECTED = {
  isActive: true,
  syncStatus: 'SUCCESS',
  lastSyncError: null,
  lastSyncStartedAt: '2026-11-14T08:00:00Z',
  lastSyncCompletedAt: '2026-11-14T08:00:05Z',
  remembered: true,
  unsupported: [] as { externalId: string; familyCode: string; subFamilyCode?: string | null }[],
  unsupportedCount: 0,
}

function withUnsupported(unsupported: typeof CONNECTED.unsupported) {
  apiGet.mockResolvedValue({
    data: { ...CONNECTED, unsupported, unsupportedCount: unsupported.length },
  })
}

function renderPanel() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  function Wrapper({ children }: { children: ReactNode }) {
    return <QueryClientProvider client={client}>{children}</QueryClientProvider>
  }
  return render(<BanquePopulairePanel />, { wrapper: Wrapper })
}

describe('BpceSessionPanel unsupported contracts', () => {
  beforeEach(() => {
    vi.clearAllMocks()
  })

  it('names the home loan, personal loan and revolving credit next to their code', async () => {
    withUnsupported([
      { externalId: 'SECRET-CONTRACT-ID-1', familyCode: '6', subFamilyCode: '13' },
      { externalId: 'SECRET-CONTRACT-ID-2', familyCode: '6', subFamilyCode: '12' },
      { externalId: 'SECRET-CONTRACT-ID-3', familyCode: '2', subFamilyCode: '11' },
    ])
    renderPanel()

    expect(await screen.findByText('sync.bpceContracts.homeLoan (6/13)')).toBeInTheDocument()
    expect(screen.getByText('sync.bpceContracts.personalLoan (6/12)')).toBeInTheDocument()
    expect(screen.getByText('sync.bpceContracts.revolvingCredit (2/11)')).toBeInTheDocument()
    expect(screen.queryByText(/SECRET-CONTRACT-ID/)).not.toBeInTheDocument()
  })

  it('keeps the bare code of an unknown contract', async () => {
    withUnsupported([
      { externalId: 'SECRET-CONTRACT-ID-4', familyCode: '9', subFamilyCode: '99' },
      { externalId: 'SECRET-CONTRACT-ID-5', familyCode: '6' },
    ])
    renderPanel()

    expect(await screen.findByText('9/99')).toBeInTheDocument()
    expect(screen.getByText('6')).toBeInTheDocument()
    expect(screen.queryByText(/sync\.bpceContracts\.(?!notImported)/)).not.toBeInTheDocument()
    expect(screen.queryByText(/SECRET-CONTRACT-ID/)).not.toBeInTheDocument()
  })

  it('adds the count of contracts not imported to the success line', async () => {
    withUnsupported([{ externalId: 'SECRET-CONTRACT-ID-1', familyCode: '6', subFamilyCode: '13' }])
    renderPanel()

    expect(await screen.findByText('sync.banquePopulaire.syncSuccess')).toBeInTheDocument()
    expect(screen.getByText('sync.bpceContracts.notImported {"count":1}')).toBeInTheDocument()
  })

  it('passes the plural count when several contracts are not imported', async () => {
    withUnsupported([
      { externalId: 'SECRET-CONTRACT-ID-1', familyCode: '6', subFamilyCode: '13' },
      { externalId: 'SECRET-CONTRACT-ID-2', familyCode: '6', subFamilyCode: '12' },
      { externalId: 'SECRET-CONTRACT-ID-3', familyCode: '9' },
    ])
    renderPanel()

    expect(await screen.findByText('sync.bpceContracts.notImported {"count":3}')).toBeInTheDocument()
  })

  it('shows no count once the session is gone, since the list is hidden too', async () => {
    apiGet.mockResolvedValue({
      data: {
        ...CONNECTED,
        isActive: false,
        unsupported: [{ externalId: 'SECRET-CONTRACT-ID-1', familyCode: '6', subFamilyCode: '13' }],
        unsupportedCount: 1,
      },
    })
    renderPanel()

    expect(await screen.findByText('sync.banquePopulaire.syncSuccess')).toBeInTheDocument()
    expect(screen.queryByText(/sync\.bpceContracts\.notImported/)).not.toBeInTheDocument()
  })

  it('shows no count when every contract is imported', async () => {
    withUnsupported([])
    renderPanel()

    expect(await screen.findByText('sync.banquePopulaire.syncSuccess')).toBeInTheDocument()
    expect(screen.queryByText(/sync\.bpceContracts\.notImported/)).not.toBeInTheDocument()
  })
})

describe('BpceSessionPanel partial-import warnings', () => {
  beforeEach(() => {
    vi.clearAllMocks()
  })

  it('shows a partial-import count and distinguishes PEL history, loan details, and unavailable accounts', async () => {
    apiGet.mockResolvedValue({
      data: {
        ...CONNECTED,
        warnings: [
          {
            scope: 'TRANSACTIONS_UNAVAILABLE',
            accountKind: 'PEL',
            code: 'UPSTREAM_UNAVAILABLE',
            accountName: 'Mon PEL',
            lastSyncedAt: '2026-11-14T08:00:05Z',
          },
          {
            scope: 'ACCOUNT_UNAVAILABLE',
            accountKind: 'LIVRET_A',
            code: 'UPSTREAM_UNAVAILABLE',
            accountName: 'Livret A',
            lastSyncedAt: '2026-11-10T08:00:00Z',
          },
          {
            scope: 'ACCOUNT_UNAVAILABLE',
            accountKind: 'PER',
            code: 'UPSTREAM_FORMAT_CHANGED',
          },
          {
            scope: 'LOAN_DETAILS_UNAVAILABLE',
            accountKind: 'LOAN',
            code: 'UPSTREAM_UNAVAILABLE',
            accountName: 'Pret Perso',
          },
        ],
      },
    })
    renderPanel()

    expect(await screen.findByText('sync.bpcePartial.count {"count":4}')).toBeInTheDocument()
    expect(screen.getByText('sync.bpcePartial.title')).toBeInTheDocument()
    expect(
      screen.getByText('sync.bpcePartial.transactionsUnavailable {"name":"Mon PEL"}'),
    ).toBeInTheDocument()
    expect(
      screen.getByText(/sync\.bpcePartial\.accountUnavailable \{"name":"Livret A"/),
    ).toBeInTheDocument()
    expect(
      screen.getByText('sync.bpcePartial.accountUnavailableNew {"kind":"sync.bpcePartial.kinds.PER"}'),
    ).toBeInTheDocument()
    expect(
      screen.getByText('sync.bpcePartial.loanDetailsUnavailable {"name":"Pret Perso"}'),
    ).toBeInTheDocument()
  })

  it('shows no partial-import warning when every account synced cleanly', async () => {
    apiGet.mockResolvedValue({ data: { ...CONNECTED, warnings: [] } })
    renderPanel()

    expect(await screen.findByText('sync.banquePopulaire.syncSuccess')).toBeInTheDocument()
    expect(screen.queryByText(/sync\.bpcePartial\./)).not.toBeInTheDocument()
  })

  it('hides partial-import warnings when the session is inactive', async () => {
    apiGet.mockResolvedValue({
      data: {
        ...CONNECTED,
        isActive: false,
        warnings: [
          {
            scope: 'TRANSACTIONS_UNAVAILABLE',
            accountKind: 'PEL',
            code: 'UPSTREAM_UNAVAILABLE',
            accountName: 'Mon PEL',
          },
        ],
      },
    })
    renderPanel()

    expect(await screen.findByText('sync.banquePopulaire.syncSuccess')).toBeInTheDocument()
    expect(screen.queryByText(/sync\.bpcePartial\./)).not.toBeInTheDocument()
  })
})
