import '@testing-library/jest-dom/vitest'
import { describe, it, expect, vi } from 'vitest'
import { fireEvent, render, screen } from '@testing-library/react'
import { PyramidSection } from './PyramidSection'
import type { WealthPyramid } from '@/types/api'

// Minimal i18n stub: interpolate {{value}}/{{count}} so the assertions below read the numbers
// the component actually computed, not a key.
vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, opts?: Record<string, unknown>) =>
      opts && typeof opts === 'object'
        ? `${key}:${Object.values(opts).join(',')}`
        : key,
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))

function pyramid(overrides: Partial<WealthPyramid> = {}): WealthPyramid {
  return {
    totalAssetsEur: 106000,
    allocatableEur: 100000,
    safetyNet: {
      valueEur: 6000,
      dailyCashEur: 0,
      targetEur: 6000,
      coverage: 1,
      excessEur: 0,
      known: true,
      score: 100,
    },
    tiers: [
      { tier: 'REAL_ESTATE', valueEur: 30000, actualPercent: 30, targetPercent: 30, targetEur: 30000, gapPercent: 0, accounts: [] },
      { tier: 'EQUITY', valueEur: 50000, actualPercent: 50, targetPercent: 50, targetEur: 50000, gapPercent: 0, accounts: [] },
      { tier: 'CRYPTO', valueEur: 10000, actualPercent: 10, targetPercent: 10, targetEur: 10000, gapPercent: 0, accounts: [] },
      { tier: 'ALTERNATIVE', valueEur: 10000, actualPercent: 10, targetPercent: 10, targetEur: 10000, gapPercent: 0, accounts: [] },
    ],
    alerts: [],
  score: {
      global: 100,
      allocation: 100,
      misplacedPercent: 0,
      cryptoPenalty: 0,
      leverageBonus: 0,
      cryptoTopTenShare: null,
      loanToValue: null,
    },
    ...overrides,
  }
}

describe('PyramidSection', () => {
  it('shows the score, the cushion and one row per investment tier', () => {
    render(<PyramidSection pyramid={pyramid()} />)

    expect(document.querySelector('[data-fact="score"]')).toHaveTextContent('100analysis.score.outOf')
    expect(screen.getByRole('progressbar', { name: 'analysis.score.cardTitle' })).toHaveAttribute('aria-valuenow', '100')
    expect(screen.getByText(/^analysis\.safetyNet\.covered:6\D?000/)).toBeInTheDocument()
    for (const tier of ['REAL_ESTATE', 'EQUITY', 'CRYPTO', 'ALTERNATIVE']) {
      expect(screen.getByText(`analysis.tiers.${tier}`)).toBeInTheDocument()
    }
    // The cushion is measured in euros against an absolute target, not as a share of anything.
    expect(screen.queryByText('analysis.tiers.SAFETY_NET')).not.toBeInTheDocument()
  })

  it('says once how far a short cushion is from its target', () => {
    const { container } = render(
      <PyramidSection
        pyramid={pyramid({
          safetyNet: { valueEur: 1500, dailyCashEur: 0, targetEur: 6000, coverage: 0.25, excessEur: 0, known: true, score: 25 },
          score: { global: 64, allocation: 90, misplacedPercent: 10, cryptoPenalty: 0, leverageBonus: 0, cryptoTopTenShare: null, loanToValue: null },
        })}
      />,
    )

    expect(screen.getByText(/^analysis\.safetyNet\.short:25\D*,6\D?000/)).toBeInTheDocument()
    const bar = screen.getByRole('progressbar', { name: 'analysis.safetyNet.cardTitle' })
    expect(bar).toHaveAttribute('aria-valuenow', '25')
    // Amber: a risk to watch.
    expect(bar.querySelector('[data-variant="warning"]')).not.toBeNull()
    // The cushion's own score is that same 25: a second place for it was the page repeating itself.
    expect(container.textContent?.match(/25/g)).toHaveLength(1)
  })

  it('leaves out a tier with neither money nor a target, and keeps one that only lacks one of them', () => {
    render(
      <PyramidSection
        pyramid={pyramid({
          tiers: [
            { tier: 'REAL_ESTATE', valueEur: 0, actualPercent: 0, targetPercent: 0, targetEur: 0, gapPercent: 0, accounts: [] },
            { tier: 'EQUITY', valueEur: 50000, actualPercent: 100, targetPercent: 90, targetEur: 45000, gapPercent: 10, accounts: [] },
            { tier: 'CRYPTO', valueEur: 0, actualPercent: 0, targetPercent: 10, targetEur: 5000, gapPercent: -10, accounts: [] },
            // A mortgage above the property's value: no share worth showing, but money all the same.
            { tier: 'ALTERNATIVE', valueEur: -200, actualPercent: 0, targetPercent: 0, targetEur: 0, gapPercent: 0, accounts: [] },
          ],
        })}
      />,
    )

    expect(screen.queryByText('analysis.tiers.REAL_ESTATE')).not.toBeInTheDocument()
    for (const tier of ['EQUITY', 'CRYPTO', 'ALTERNATIVE']) {
      expect(screen.getByText(`analysis.tiers.${tier}`)).toBeInTheDocument()
    }
  })

  it('keeps only the alert that no card already says', () => {
    render(
      <PyramidSection
        pyramid={pyramid({
          alerts: [
            { code: 'SINGLE_ASSET_CONCENTRATION', label: 'Main flat', valueEur: 50000, percent: 50 },
            { code: 'EMPTY_TIER', label: 'CRYPTO', valueEur: 0, percent: 0 },
            { code: 'CUSHION_OVERFUNDED', label: null, valueEur: 4000, percent: 4 },
          ],
        })}
      />,
    )

    expect(screen.getByText(/^analysis\.alerts\.SINGLE_ASSET_CONCENTRATION:Main flat,50/)).toBeInTheDocument()
    expect(screen.queryByText(/EMPTY_TIER|CUSHION_OVERFUNDED/)).not.toBeInTheDocument()
  })

  it('asks for the expenses instead of rating the cushion when they are unknown', () => {
    const onConfigureExpenses = vi.fn()
    render(
      <PyramidSection
        pyramid={pyramid({
          safetyNet: { valueEur: 6000, dailyCashEur: 0, targetEur: null, coverage: null, excessEur: 0, known: false, score: null },
        })}
        onConfigureExpenses={onConfigureExpenses}
      />,
    )

    expect(screen.getByText('analysis.safetyNet.unknown')).toBeInTheDocument()
    expect(screen.queryByText(/^analysis\.safetyNet\.(short|covered|excess)/)).not.toBeInTheDocument()
    // The prompt and CTA to fill in the figure sit once in the safety net card and open the targets modal, never Settings.
    expect(screen.queryByRole('link', { name: /analysis\.safetyNet\.configureCta/ })).not.toBeInTheDocument()
    const cta = screen.getByRole('button', { name: 'analysis.safetyNet.configureCta' })
    expect(cta).not.toHaveAttribute('aria-disabled')
    fireEvent.click(cta)
    expect(onConfigureExpenses).toHaveBeenCalledTimes(1)
  })

  it('survives the payload the API really sends, which omits nulls rather than sending them', () => {
    // Every fixture above writes `coverage: null`, `global: null` -- describing the DTO, not the
    // response. The API drops a null field entirely, so these arrive as undefined: undefined * 100
    // is NaN in the coverage bar, and a strict `=== null` would print "undefined" for the score.
    render(
      <PyramidSection
        pyramid={pyramid({
          safetyNet: { valueEur: 6000, dailyCashEur: 0, excessEur: 0, known: false },
          score: { misplacedPercent: 0, cryptoPenalty: 0, leverageBonus: 0 },
        } as never)}
      />,
    )

    expect(screen.getByText('analysis.score.notRated')).toBeInTheDocument()
    // No score, so nothing to say about what it rests on.
    expect(screen.queryByText(/NotCounted/)).not.toBeInTheDocument()
    expect(document.querySelector('[data-fact="score"]')).toBeNull()
    expect(screen.queryByText(/NaN|undefined/)).not.toBeInTheDocument()
  })

  it('says a tier gap in euros only once it is worth acting on', () => {
    render(
      <PyramidSection
        pyramid={pyramid({
          tiers: [
            { tier: 'EQUITY', valueEur: 50000, actualPercent: 30, targetPercent: 50, targetEur: 83333, gapPercent: -20, accounts: [] },
            { tier: 'CRYPTO', valueEur: 10000, actualPercent: 12, targetPercent: 10, targetEur: 8333, gapPercent: 2, accounts: [] },
          ],
        })}
      />,
    )

    expect(screen.getByText(/^analysis\.balance\.belowTarget:/)).toHaveTextContent(/33\D?333/)
    // A 2-point drift is noise, not advice.
    expect(screen.queryByText(/^analysis\.balance\.aboveTarget:/)).not.toBeInTheDocument()
  })

  it('says the excess of an overfunded cushion against its target', () => {
    render(
      <PyramidSection
        pyramid={pyramid({
          safetyNet: { valueEur: 10000, dailyCashEur: 0, targetEur: 6000, coverage: 1.667, excessEur: 4000, known: true, score: 87 },
        })}
      />,
    )

    expect(screen.getByText(/^analysis\.safetyNet\.excess:4\D?000\D*,6\D?000/)).toBeInTheDocument()
  })

  it('says a cushion a few cents over its target has reached it', () => {
    render(
      <PyramidSection
        pyramid={pyramid({
          safetyNet: { valueEur: 6000.3, dailyCashEur: 0, targetEur: 6000, coverage: 1.0001, excessEur: 0.3, known: true, score: 100 },
        })}
      />,
    )

    expect(screen.getByText(/^analysis\.safetyNet\.covered:/)).toBeInTheDocument()
    // It loses no point either: "counts for 100 out of 100" would explain nothing.
    expect(screen.queryByText(/cushionOverTarget/)).not.toBeInTheDocument()
  })

  it('says behind the info icon what current accounts hold, only when they hold something', () => {
    const { unmount } = render(<PyramidSection pyramid={pyramid()} />)
    fireEvent.click(screen.getByRole('button', { name: 'analysis.safetyNet.cardTitle' }))
    expect(screen.getByText('analysis.safetyNet.help')).toBeInTheDocument()
    unmount()

    render(
      <PyramidSection
        pyramid={pyramid({
          safetyNet: { valueEur: 6000, dailyCashEur: 2000, targetEur: 6000, coverage: 1, excessEur: 0, known: true, score: 100 },
        })}
      />,
    )
    fireEvent.click(screen.getByRole('button', { name: 'analysis.safetyNet.cardTitle' }))
    expect(screen.getByText(/analysis\.balance\.dailyCash:2\D?000/)).toBeInTheDocument()
  })

  it('explains the score behind its icon, with the points crypto and a mortgage move only when they do', () => {
    const { unmount } = render(<PyramidSection pyramid={pyramid()} />)
    fireEvent.click(screen.getByRole('button', { name: 'analysis.score.cardTitle' }))
    expect(screen.getByText('analysis.balance.howBody')).toBeInTheDocument()
    unmount()

    render(
      <PyramidSection
        pyramid={pyramid({
          score: {
            global: 82, allocation: 90, misplacedPercent: 10,
            cryptoPenalty: 1.5, leverageBonus: 4.2,
            cryptoTopTenShare: 40, loanToValue: 55,
          },
        })}
      />,
    )
    fireEvent.click(screen.getByRole('button', { name: 'analysis.score.cardTitle' }))
    expect(
      screen.getByText(/howBody analysis\.score\.cryptoPenalty:1\D5 analysis\.score\.leverageBonus:4\D2/),
    ).toBeInTheDocument()
  })

  it('says behind the score what no other card shows: the points an overfunded cushion loses', () => {
    // Every bar on the page is full or on its mark, yet the score is 84: the excess costs 16 points.
    render(
      <PyramidSection
        pyramid={pyramid({
          safetyNet: { valueEur: 60000, dailyCashEur: 0, targetEur: 6000, coverage: 10, excessEur: 54000, known: true, score: 60 },
          score: { global: 84, allocation: 100, misplacedPercent: 0, cryptoPenalty: 0, leverageBonus: 0, cryptoTopTenShare: null, loanToValue: null },
        })}
      />,
    )

    expect(screen.getByText('analysis.balance.howBody analysis.score.cushionOverTarget:60')).toBeInTheDocument()
  })

  it('says behind the score which half of it is missing', () => {
    const score = { misplacedPercent: 0, cryptoPenalty: 0, leverageBonus: 0, cryptoTopTenShare: null, loanToValue: null }
    const { unmount } = render(
      <PyramidSection
        pyramid={pyramid({
          safetyNet: { valueEur: 6000, dailyCashEur: 0, targetEur: null, coverage: null, excessEur: 0, known: false, score: null },
          score: { ...score, global: 80, allocation: 80 },
        })}
      />,
    )
    expect(screen.getByText('analysis.balance.howBody analysis.score.cushionNotCounted')).toBeInTheDocument()
    unmount()

    render(<PyramidSection pyramid={pyramid({ score: { ...score, global: 100, allocation: null } })} />)
    expect(screen.getByText('analysis.balance.howBody analysis.score.allocationNotCounted')).toBeInTheDocument()
  })
})
