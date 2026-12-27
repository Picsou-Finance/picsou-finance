import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { ProgressBar } from '@astryxdesign/core/ProgressBar'
import { Text } from '@astryxdesign/core/Text'
import { CardHeader } from '@/components/shared/CardHeader'
import { formatDecimal, formatPercent } from '@/lib/utils'
import { useMoney } from '@/hooks/use-money'
import type { WealthPyramid, WealthTierLine } from '@/types/api'

/** Gap in points beyond which a tier's distance to its target is worth saying in euros. */
const NOTABLE_GAP = 5

/**
 * The score, shaped like the cushion card under it: a title, one figure, its bar. Its two parts are
 * not repeated here: they are what the other two cards show. What those cards cannot show is behind
 * the info icon, only when it applies: a half that is missing, the points an overfunded cushion
 * loses under a full bar, and those that crypto and a mortgage move.
 *
 * Of the API's alerts, only the concentration has a line. An empty tier already reads 0 % on its
 * own row and an overfunded cushion says its excess, but nothing else on the page tells that one
 * account weighs most of the wealth, and the score cannot see it.
 */
function ScoreCard({ pyramid }: { pyramid: WealthPyramid }) {
  const { t } = useTranslation()
  const { safetyNet, score, alerts } = pyramid
  const concentration = alerts.find((alert) => alert.code === 'SINGLE_ASSET_CONCENTRATION')
  const help = [
    t('analysis.balance.howBody'),
    // With one half missing, the backend scores on the other alone: "40 %, 60 %" is then not true.
    score.global != null && !safetyNet.known && t('analysis.score.cushionNotCounted'),
    score.global != null && score.allocation == null && t('analysis.score.allocationNotCounted'),
    safetyNet.known &&
      safetyNet.excessEur > 0 &&
      safetyNet.score != null &&
      safetyNet.score < 100 &&
      t('analysis.score.cushionOverTarget', { value: safetyNet.score }),
    score.cryptoPenalty > 0 && t('analysis.score.cryptoPenalty', { value: formatDecimal(score.cryptoPenalty, 1) }),
    score.leverageBonus > 0 && t('analysis.score.leverageBonus', { value: formatDecimal(score.leverageBonus, 1) }),
  ]
    .filter(Boolean)
    .join(' ')

  return (
    <Card padding={5}>
      <CardHeader title={t('analysis.score.cardTitle')} help={help} />
      <div className="flex flex-col gap-3">
        {/* The wire format drops null fields: `== null` covers an absent one too. */}
        {score.global == null ? (
          <Text color="secondary">{t('analysis.score.notRated')}</Text>
        ) : (
          <>
            <div className="flex items-baseline gap-1.5" data-fact="score">
              <Text type="display-3" weight="semibold" hasTabularNumbers>{score.global}</Text>
              <Text color="secondary">{t('analysis.score.outOf')}</Text>
            </div>
            <ProgressBar label={t('analysis.score.cardTitle')} isLabelHidden value={score.global} />
          </>
        )}
        {concentration && (
          <Text type="supporting" color="secondary">
            {t('analysis.alerts.SINGLE_ASSET_CONCENTRATION', {
              label: concentration.label ?? '',
              percent: formatPercent(concentration.percent, { fractionDigits: 0 }),
            })}
          </Text>
        )}
      </div>
    </Card>
  )
}

/**
 * One investment tier: its share against the target marked on the same bar, its value, and,
 * once the gap is worth acting on, that gap in euros, which a member can act on where "−6.4
 * points" is not. Every bar is the app's one green: the name on each row says which tier it is.
 */
function TierRow({ line }: { line: WealthTierLine }) {
  const { t } = useTranslation()
  const money = useMoney()
  const name = t(`analysis.tiers.${line.tier}`)
  const whole = (v: number) => money.amount(v, undefined, { maximumFractionDigits: 0 })
  const gapEur = line.valueEur - line.targetEur
  const notable = Math.abs(line.gapPercent) >= NOTABLE_GAP
  const targetPercent = formatPercent(line.targetPercent, { fractionDigits: 0 })

  return (
    <li className="flex flex-col gap-2 border-b border-border py-3.5 first:pt-0 last:border-b-0 last:pb-0">
      <div className="flex items-baseline justify-between gap-3">
        <Text weight="medium" className="min-w-0">{name}</Text>
        <Text weight="semibold" hasTabularNumbers>{formatPercent(line.actualPercent)}</Text>
      </div>
      <ProgressBar
        label={t('analysis.balance.tierBar', { tier: name, percent: formatPercent(line.actualPercent) })}
        isLabelHidden
        value={Math.min(100, Math.max(0, line.actualPercent))}
        marks={line.targetPercent > 0 ? [{ value: Math.min(100, line.targetPercent), label: t('analysis.balance.targetMark', { percent: targetPercent }) }] : undefined}
      />
      {/* One line under the bar: how far from its target when that matters, else the target.
          The amount and the target's amount at either end of a second line read as a pair of
          unrelated figures. */}
      <Text type="supporting" color="secondary" hasTabularNumbers>
        {notable
          ? t(gapEur > 0 ? 'analysis.balance.aboveTarget' : 'analysis.balance.belowTarget', {
              amount: whole(Math.abs(gapEur)),
              percent: targetPercent,
            })
          : t('analysis.balance.targetMark', { percent: targetPercent })}
      </Text>
    </li>
  )
}

function SafetyNetCard({
  pyramid,
  onConfigureExpenses,
}: {
  pyramid: WealthPyramid
  onConfigureExpenses?: () => void
}) {
  const { t } = useTranslation()
  const money = useMoney()
  const { safetyNet } = pyramid
  const whole = (v: number) => money.amount(v, undefined, { maximumFractionDigits: 0 })
  const coverage = safetyNet.coverage
  const short = coverage != null && coverage < 1
  const target = whole(safetyNet.targetEur ?? 0)
  // Where the cushion stands, said once. In whole euros, as shown: a few cents over the target
  // would read "0 € above".
  const standing = short
    ? t('analysis.safetyNet.short', { value: formatPercent((coverage ?? 0) * 100, { fractionDigits: 0 }), target })
    : Math.round(safetyNet.excessEur) > 0
      ? t('analysis.safetyNet.excess', { value: whole(safetyNet.excessEur), target })
      : t('analysis.safetyNet.covered', { target })
  // Current accounts are left out of the cushion on purpose, which a member may not expect.
  const help = [
    t('analysis.safetyNet.help'),
    safetyNet.dailyCashEur > 0 && t('analysis.balance.dailyCash', { amount: whole(safetyNet.dailyCashEur) }),
  ]
    .filter(Boolean)
    .join(' ')

  return (
    <Card padding={5}>
      <CardHeader
        title={t('analysis.safetyNet.cardTitle')}
        help={help}
        actions={
          !safetyNet.known ? (
            <Button
              variant="secondary"
              size="sm"
              label={t('analysis.safetyNet.configureCta')}
              isDisabled={!onConfigureExpenses}
              onClick={onConfigureExpenses}
            />
          ) : undefined
        }
      />
      <div className="flex flex-col gap-3">
        <Text type="display-3" weight="semibold" hasTabularNumbers>{whole(safetyNet.valueEur)}</Text>
        {safetyNet.known && coverage != null ? (
          <>
            <ProgressBar
              label={t('analysis.safetyNet.cardTitle')}
              isLabelHidden
              value={Math.min(100, coverage * 100)}
              // Short of its target, the cushion is a risk to watch, not a failure.
              variant={short ? 'warning' : 'accent'}
            />
            <Text type="supporting" color="secondary" hasTabularNumbers>{standing}</Text>
          </>
        ) : (
          <Text color="secondary">{t('analysis.safetyNet.unknown')}</Text>
        )}
      </div>
    </Card>
  )
}

/**
 * Analysis → Équilibre: the score and the cushion in one column, the investment tiers beside them.
 * Each figure is said once: the card that used to open the tab with a sentence, both parts of the
 * score and the empty tiers repeated the two cards under it.
 */
export function PyramidSection({
  pyramid,
  onConfigureExpenses,
}: {
  pyramid: WealthPyramid
  onConfigureExpenses?: () => void
}) {
  const { t } = useTranslation()
  // A tier with neither money nor a target has nothing to compare: "0 %, target 0 %" says nothing.
  const tiers = pyramid.tiers.filter((line) => line.valueEur !== 0 || line.targetPercent > 0)

  return (
    <div className="grid items-start gap-4 lg:grid-cols-2">
      <div className="flex min-w-0 flex-col gap-4">
        <ScoreCard pyramid={pyramid} />
        <SafetyNetCard pyramid={pyramid} onConfigureExpenses={onConfigureExpenses} />
      </div>
      <Card padding={5}>
        <CardHeader title={t('analysis.allocationCardTitle')} help={t('analysis.balance.allocationHint')} />
        <ul className="flex flex-col">
          {tiers.map((line) => (
            <TierRow key={line.tier} line={line} />
          ))}
        </ul>
      </Card>
    </div>
  )
}
