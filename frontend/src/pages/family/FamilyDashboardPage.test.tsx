import '@testing-library/jest-dom/vitest'
import { render, screen, within } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { FamilyDashboard } from '@/features/family/api'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string) => key,
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))

const state = vi.hoisted(() => ({ data: null as unknown }))

vi.mock('@/features/family/hooks', () => ({
  useFamilyDashboard: () => ({ isLoading: false, isError: false, refetch: vi.fn(), data: state.data }),
}))

vi.mock('@/features/accounts/hooks', () => ({ useInstitutionLogoUrl: () => () => null }))

const { FamilyDashboardPage } = await import('./FamilyDashboardPage')

const dashboard = (overrides: Partial<FamilyDashboard> = {}): FamilyDashboard => ({
  totalSharedNetWorth: 12000,
  sharedAccounts: [
    { id: 1, name: 'Livret commun', ownerName: 'Jane Doe', type: 'LIVRET_A', balance: 12000, balanceEur: 12000, currency: 'EUR' },
  ],
  sharedGoals: [],
  ...overrides,
})

const goal = (contributions: { memberName: string; amount: number }[]) => ({
  id: 7, ownerName: 'Jane Doe', name: 'Holidays', targetAmount: 2000, currentTotal: 500, contributions,
})

function renderPage() {
  return render(<MemoryRouter><FamilyDashboardPage /></MemoryRouter>)
}

describe('FamilyDashboardPage', () => {
  beforeEach(() => {
    state.data = dashboard()
  })

  it('translates shared account types via accountTypeLabelKey instead of raw enum codes', () => {
    renderPage()

    expect(screen.getByText(/accountTypes\.livretA/)).toBeInTheDocument()
    expect(screen.queryByText(/accounts\.types\.LIVRET_A/)).not.toBeInTheDocument()
  })

  it('shows each shared account with the logo of its bank', () => {
    state.data = dashboard({
      sharedAccounts: [{ id: 1, name: 'Compte courant', ownerName: 'Jane Doe', type: 'CHECKING', balance: 10, balanceEur: 10, currency: 'EUR', logoUrl: 'https://example.com/bank.png' }],
    })
    const { container } = renderPage()

    expect(container.querySelector('li img')).toHaveAttribute('src', 'https://example.com/bank.png')
  })

  it('leads to the sharing settings, where each member chooses what they share', () => {
    renderPage()

    expect(screen.getByRole('link', { name: 'family.dashboard.manageSharing' })).toHaveAttribute('href', '/settings/family')
  })

  it('says where sharing is chosen when nothing is shared yet', () => {
    state.data = dashboard({ totalSharedNetWorth: 0, sharedAccounts: [], sharedGoals: [] })
    renderPage()

    expect(screen.getByText('family.dashboard.netWorthEmpty')).toBeInTheDocument()
    expect(screen.getByText('family.dashboard.noSharedAccounts')).toBeInTheDocument()
    expect(screen.getByText('family.dashboard.noSharedGoals')).toBeInTheDocument()
  })

  it('lists who put in how much when several members did', () => {
    state.data = dashboard({ sharedGoals: [goal([{ memberName: 'Jane Doe', amount: 300 }, { memberName: 'John Doe', amount: 200 }])] })
    renderPage()

    expect(screen.getByText('family.dashboard.contributions')).toBeInTheDocument()
    expect(screen.getByText('John Doe')).toBeInTheDocument()
  })

  it.each([
    ['running', {}, null],
    ['ended', { endDate: '2020-01-31' }, /goals\.endedOn/],
    ['not started', { startDate: '2999-01-01' }, /goals\.startsOn/],
  ])('shows a shared scheduled investment by its monthly amount, with no target or bar: %s', (_, dates, when) => {
    state.data = dashboard({
      sharedGoals: [{ id: 8, ownerName: 'Jane Doe', name: 'Monthly', monthlyAmount: 100, currentTotal: 0, contributions: [], ...dates }],
    })
    renderPage()

    const card = screen.getByRole('heading', { name: 'Monthly' }).closest<HTMLElement>('.astryx-card')!
    expect(card).toHaveTextContent(/100/)
    expect(card).toHaveTextContent('goals.card.perMonth')
    expect(card).not.toHaveTextContent('NaN')
    expect(within(card).queryByRole('progressbar')).not.toBeInTheDocument()
    if (when) expect(card).toHaveTextContent(when)
    else expect(card).not.toHaveTextContent(/goals\.(endedOn|startsOn)/)
  })

  it('leaves the list out when the owner alone put money in, since the amount above says it', () => {
    state.data = dashboard({ sharedGoals: [goal([{ memberName: 'Jane Doe', amount: 500 }])] })
    renderPage()

    expect(screen.queryByText('family.dashboard.contributions')).not.toBeInTheDocument()
  })
})
