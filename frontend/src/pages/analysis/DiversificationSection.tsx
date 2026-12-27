import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { ArrowsClockwise, CaretRight } from '@phosphor-icons/react'
import { toast } from 'sonner'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { Icon } from '@astryxdesign/core/Icon'
import { List, ListItem } from '@astryxdesign/core/List'
import { Text } from '@astryxdesign/core/Text'
import { CardHeader } from '@/components/shared/CardHeader'
import { useMoney } from '@/hooks/use-money'
import { cn, formatDecimal, formatPercent, translateInsightLabel } from '@/lib/utils'
import { useRefreshSecurityProfiles } from '@/features/analysis/hooks'
import { HoldingClassificationModal } from './HoldingClassificationModal'
import { UnclassifiedBreakdownDialog } from './UnclassifiedBreakdownDialog'
import {
  axisUnclassifiedValue,
  headlineAxis as resolveHeadlineAxis,
  isIncompleteCompositionOnly,
  type DiversificationAxis,
} from './unclassified'
import { SliceContributors } from './SliceContributors'
import type {
  Diversification,
  DiversificationBreakdown,
  DiversificationSecurity,
  DiversificationSlice,
  UnclassifiedLine,
} from '@/types/api'
import { shownTicker } from '@/lib/line-code'

// Aggregates of whole holdings: cents would only lengthen every amount on the tab.
const WHOLE = { maximumFractionDigits: 0 }

/** Longest list shown before it is cut; the rest are in the unclassified panel. */
const MAX_UNCLASSIFIED_SHOWN = 8

/** Slices listed before the rest wait behind a button: past the fifth, each is a few percent. */
const MAX_SLICES_SHOWN = 5

/** Below this a slice is thinner than a hairline; it joins the remainder instead. */
const MIN_VISIBLE_PERCENT = 0.5

interface SliceItem {
  /** The backend's stable label; null on the folded remainder, which nothing sits behind. */
  key: string | null
  label: string
  percent: number
}

/** Whatever has no name of its own: the backend's `other` slice, or the hairlines folded here. */
function isRemainder(item: SliceItem): boolean {
  return item.key === null || item.key === 'other'
}

/** Merges hairline slices into an explicit `other` slice so its row and drill-down stay aligned. */
function mergeOtherSlice(
  base: DiversificationSlice,
  hairlines: DiversificationSlice[],
  mergedPercent: number,
): DiversificationSlice {
  const all = [base, ...hairlines]
  const valueEur = Math.round(all.reduce((acc, s) => acc + s.valueEur, 0) * 100) / 100
  const byTicker = new Map<string, number>()
  let foldedEur = 0
  let foldedCount = 0
  for (const slice of all) {
    let namedInSlice = 0
    for (const c of slice.contributors) {
      if (c.ticker == null) {
        foldedEur += c.valueEur
        foldedCount += Math.max(1, slice.contributorCount - (slice.contributors.length - 1))
      } else {
        namedInSlice += 1
        byTicker.set(c.ticker, (byTicker.get(c.ticker) ?? 0) + c.valueEur)
      }
    }
    if (namedInSlice === 0 && slice.contributors.length === 0 && slice.contributorCount > 0) {
      foldedCount += slice.contributorCount
    }
  }
  const contributors: DiversificationSlice['contributors'] = [...byTicker.entries()]
    .sort((a, b) => b[1] - a[1])
    .map(([ticker, val]) => ({
      ticker,
      valueEur: Math.round(val * 100) / 100,
      sharePercent: valueEur > 0 ? Math.round((val / valueEur) * 10000) / 100 : 0,
    }))
  if (foldedEur > 0) {
    contributors.push({
      ticker: null,
      valueEur: Math.round(foldedEur * 100) / 100,
      sharePercent: valueEur > 0 ? Math.round((foldedEur / valueEur) * 10000) / 100 : 0,
    })
  }
  return {
    label: base.label,
    percent: mergedPercent,
    valueEur,
    contributorCount: byTicker.size + foldedCount,
    contributors,
  }
}

/** The amount a breakdown could not place, as a button that opens the lines behind it. */
function UnclassifiedButton({
  amountEur,
  ariaLabel,
  onClick,
}: {
  amountEur: number
  ariaLabel: string
  onClick: () => void
}) {
  const { t } = useTranslation()
  const money = useMoney()
  return (
    <Button
      variant="secondary"
      size="sm"
      label={ariaLabel}
      endContent={<Icon icon={CaretRight} />}
      onClick={onClick}
    >
      {t('analysis.diversification.unclassifiedAmount', { amount: money.amount(amountEur, undefined, WHOLE) })}
    </Button>
  )
}

/**
 * One row of a breakdown: the slice's name and share over a bar in the app's green, drawn with
 * spans so the whole row can be the button that opens the holdings behind it. Its track and fill
 * are Astryx's ProgressBar colours, so the Balance tab's bars and these read as one.
 */
function SliceRow({ item }: { item: SliceItem }) {
  const width = Math.min(100, Math.max(0, item.percent))
  return (
    <>
      <span className="flex items-baseline justify-between gap-3">
        <Text className="min-w-0 [overflow-wrap:anywhere]">{item.label}</Text>
        <Text color="secondary" hasTabularNumbers className="shrink-0">{formatPercent(item.percent)}</Text>
      </span>
      <span aria-hidden className="block h-2 overflow-hidden rounded-full bg-[var(--color-border-emphasized)]">
        <span
          className={cn(
            'block h-full min-w-1 rounded-full',
            // Grey for the remainder, which names nothing.
            isRemainder(item) ? 'bg-muted-foreground' : 'bg-[var(--color-accent)]',
          )}
          style={{ width: `${width}%` }}
        />
      </span>
    </>
  )
}

/**
 * One axis, shaped like the Balance tab's cards: a title, one figure, then the slices behind it,
 * largest first. What the score rests on is behind the info icon; the amount it could not place is
 * under the figure, since a score over part of the holdings must not read as one over all of them.
 */
function AxisCard({
  breakdown,
  axis,
  title,
  securities,
  unclassifiedValueEur,
  onOpenUnclassified,
}: {
  breakdown: DiversificationBreakdown
  axis: DiversificationAxis
  title: string
  securities: DiversificationSecurity[]
  unclassifiedValueEur: number
  onOpenUnclassified: () => void
}) {
  const { t, i18n } = useTranslation()
  const [selected, setSelected] = useState<string | null>(null)
  const [showsAll, setShowsAll] = useState(false)
  const language = i18n?.resolvedLanguage ?? i18n?.language
  const labelNs = axis === 'sectors' ? 'holdings.insight.sectorNames' : 'holdings.insight.countryNames'

  const visible = breakdown.slices.filter((s) => s.percent >= MIN_VISIBLE_PERCENT)
  const hairlines = breakdown.slices.filter((s) => s.percent < MIN_VISIBLE_PERCENT)
  const remainder = hairlines.reduce((acc, s) => acc + s.percent, 0)

  // Ranked by the backend, largest first but for the remainder, always last.
  const items: SliceItem[] = visible.map((slice) => ({
    key: slice.label,
    label: translateInsightLabel(t, labelNs, slice.label, language),
    percent: slice.percent,
  }))
  let mergedOtherPercent: number | null = null
  if (remainder >= MIN_VISIBLE_PERCENT) {
    const existingOther = items.find((item) => item.key === 'other')
    if (existingOther) {
      mergedOtherPercent = Math.round((existingOther.percent + remainder) * 100) / 100
      existingOther.percent = mergedOtherPercent
    } else {
      items.push({
        key: null,
        label: t('holdings.insight.others'),
        percent: Math.round(remainder * 100) / 100,
      })
    }
  }
  // Never a button that hides a single row: it would take the place of the row itself.
  const isLong = items.length > MAX_SLICES_SHOWN + 1
  // The remainder comes last whatever its size. When it is one of the five largest it keeps its
  // place at the end of the short list, or the button would hide the slice that weighs most.
  const last = items[items.length - 1]
  const keepsRemainder = isLong && isRemainder(last) && last.percent > items[MAX_SLICES_SHOWN - 1].percent
  const largest = keepsRemainder
    ? [...items.slice(0, MAX_SLICES_SHOWN - 1), last]
    : items.slice(0, MAX_SLICES_SHOWN)
  const shown = isLong && !showsAll ? largest : items

  const rawOpenSlice = selected === null ? null : breakdown.slices.find((s) => s.label === selected)
  const openSlice =
    rawOpenSlice != null && rawOpenSlice.label === 'other' && mergedOtherPercent !== null
      ? mergeOtherSlice(rawOpenSlice, hairlines, mergedOtherPercent)
      : rawOpenSlice
  const toggle = (key: string | null) => setSelected(selected === key ? null : key)

  return (
    <Card padding={5}>
      <section aria-label={title}>
        <CardHeader
          title={title}
          help={t(axis === 'sectors' ? 'analysis.diversification.effectiveSectors' : 'analysis.diversification.effectiveCountries', {
            value: formatDecimal(breakdown.effectiveCount, 1),
            target: breakdown.targetCount,
          })}
        />
        <div className="flex flex-col gap-3">
          {/* No slice, no score: a zero here would grade holdings nobody has placed yet. */}
          {items.length > 0 && (
            <div className="flex items-baseline gap-1.5" data-fact={`score-${axis}`}>
              <Text type="display-3" weight="semibold" hasTabularNumbers>{breakdown.score}</Text>
              <Text color="secondary">{t('analysis.score.outOf')}</Text>
            </div>
          )}
          {unclassifiedValueEur > 0 && (
            <div>
              <UnclassifiedButton
                amountEur={unclassifiedValueEur}
                ariaLabel={t('analysis.diversification.unclassifiedAxisAria', { dimension: title })}
                onClick={onOpenUnclassified}
              />
            </div>
          )}

          {items.length === 0 ? (
            <Text color="secondary">{t('analysis.diversification.noData')}</Text>
          ) : (
            <ul className="flex flex-col">
              {shown.map((item, i) => {
                const isOpen = item.key !== null && selected === item.key
                return (
                  <li key={`${item.label}-${i}`} className="flex flex-col">
                    {item.key === null ? (
                      // The folded remainder has nothing behind it to open.
                      <div className="flex flex-col gap-1.5 py-2">
                        <SliceRow item={item} />
                      </div>
                    ) : (
                      <button
                        type="button"
                        aria-expanded={isOpen}
                        onClick={() => toggle(item.key)}
                        className={cn(
                          '-mx-2 flex flex-col gap-1.5 rounded-md px-2 py-2 text-left transition-colors hover:bg-muted/60',
                          isOpen && 'bg-muted/60',
                        )}
                      >
                        <SliceRow item={item} />
                      </button>
                    )}
                    {isOpen && openSlice != null && (
                      <div className="pt-1 pb-2">
                        <SliceContributors slice={openSlice} securities={securities} />
                      </div>
                    )}
                  </li>
                )
              })}
            </ul>
          )}
          {isLong && (
            <div>
              <Button
                variant="secondary"
                size="sm"
                label={
                  showsAll
                    ? t('analysis.diversification.showLess')
                    : t('analysis.diversification.showMore', { count: items.length - MAX_SLICES_SHOWN })
                }
                onClick={() => setShowsAll(!showsAll)}
              />
            </div>
          )}
        </div>
      </section>
    </Card>
  )
}

/** The lines missing from a breakdown: what the member can act on, so a card of its own, only when needed. */
function UnclassifiedList({
  data,
  onEdit,
}: {
  data: Diversification
  onEdit: (line: UnclassifiedLine) => void
}) {
  const { t } = useTranslation()
  const money = useMoney()
  const refresh = useRefreshSecurityProfiles()

  const lines = data.unclassified
  const shown = lines.slice(0, MAX_UNCLASSIFIED_SHOWN)
  const hidden = lines.length - shown.length
  // Already looked up and still unplaced: only a person can fix it, so offering a lookup would
  // promise a fix that cannot come.
  const anyPending = lines.some((line) => !line.profileLooked)

  return (
    <Card padding={5}>
      <CardHeader
        title={t('analysis.classification.listTitle')}
        actions={
          anyPending ? (
            <Button
              variant="secondary"
              size="sm"
              icon={<Icon icon={ArrowsClockwise} />}
              label={t('analysis.classification.refresh')}
              isLoading={refresh.isPending}
              onClick={() =>
                refresh.mutate(undefined, {
                  onSuccess: (result) =>
                    toast.success(
                      result.alreadyRunning
                        ? t('analysis.classification.refreshAlready')
                        : t('analysis.classification.refreshQueued', { count: result.queuedTickers }),
                    ),
                })
              }
            />
          ) : undefined
        }
      />

      {/* The line itself opens the classification, as a to-do row does: a "Classify" button
          beside each amount set two things at the end of every line, and none on the lines it
          cannot help. Those lines keep an empty slot where the chevron goes, so every amount
          stands in one column. */}
      <List density="compact" edge="outset" hasDividers>
        {shown.map((line) => {
          const isIncomplete = isIncompleteCompositionOnly(data, line.ticker)
          const canEdit = line.accountId != null && !isIncomplete
          const state = line.profileLooked
            ? t('analysis.classification.missing', {
                fields: [
                  line.sectorMissing && t('analysis.classification.sector'),
                  line.countryMissing && t('analysis.classification.country'),
                ]
                  .filter(Boolean)
                  .join(', '),
              })
            : t('analysis.classification.notLookedUp')
          return (
            <ListItem
              key={line.ticker}
              onClick={canEdit ? () => onEdit(line) : undefined}
              label={
                <span className="flex flex-wrap items-baseline gap-x-2">
                  <Text weight="medium" className="[overflow-wrap:anywhere]">{line.name ?? line.ticker}</Text>
                  {line.name && shownTicker(line.ticker) && <Text type="supporting" color="secondary">{line.ticker}</Text>}
                </span>
              }
              description={
                // Why a line cannot be placed is the part to read: at body size, not supporting.
                <Text type={isIncomplete ? 'body' : 'supporting'} color="secondary">
                  {isIncomplete ? t('analysis.diversification.incompleteCompositionHint') : state}
                </Text>
              }
              endContent={
                <span className="flex items-center gap-2">
                  <Text weight="medium" hasTabularNumbers>{money.amount(line.valueEur, undefined, WHOLE)}</Text>
                  <span className="flex size-5 items-center justify-center">
                    {canEdit && <Icon icon="chevronRight" color="secondary" />}
                  </span>
                </span>
              }
            />
          )
        })}
      </List>

      {hidden > 0 && (
        <div className="mt-3">
          <Text type="supporting" color="secondary">
            {t('analysis.classification.andMore', { count: hidden })}
          </Text>
        </div>
      )}
    </Card>
  )
}

interface ClassificationTarget {
  accountId: number | null
  ticker: string
  name: string | null
}

/**
 * Analysis → Diversification: one card an axis, its score over its largest slices, then the lines
 * missing from either. The card that opened the tab is gone: its sentence repeated the first row of
 * an axis, and a single coverage figure said less than the amount each axis gives for itself.
 */
export function DiversificationSection({ data }: { data: Diversification }) {
  const { t } = useTranslation()
  const [editing, setEditing] = useState<ClassificationTarget | null>(null)
  const [dialogAxis, setDialogAxis] = useState<DiversificationAxis | null>(null)

  const hasHoldings = data.totalValueEur > 0
  const hasBreakdowns =
    data.sectors.slices.some((s) => s.percent >= MIN_VISIBLE_PERCENT) ||
    data.countries.slices.some((s) => s.percent >= MIN_VISIBLE_PERCENT)
  const headlineAxis = resolveHeadlineAxis(data)

  if (!hasHoldings) {
    return (
      <Card padding={5}>
        <Text color="secondary">{t('analysis.diversification.noHoldings')}</Text>
      </Card>
    )
  }

  return (
    <div className="flex flex-col gap-4">
      {hasBreakdowns ? (
        <div className="grid items-start gap-4 lg:grid-cols-2">
          <AxisCard
            breakdown={data.sectors}
            axis="sectors"
            title={t('analysis.diversification.sectors')}
            securities={data.securities}
            unclassifiedValueEur={axisUnclassifiedValue(data, 'sectors')}
            onOpenUnclassified={() => setDialogAxis('sectors')}
          />
          <AxisCard
            breakdown={data.countries}
            axis="countries"
            title={t('analysis.diversification.countries')}
            securities={data.securities}
            unclassifiedValueEur={axisUnclassifiedValue(data, 'countries')}
            onOpenUnclassified={() => setDialogAxis('countries')}
          />
        </div>
      ) : (
        <Card padding={5}>
          <Text color="secondary">{t('analysis.diversification.pendingProfiles')}</Text>
        </Card>
      )}

      {data.unclassified.length > 0 && (
        <UnclassifiedList
          data={data}
          onEdit={(line) =>
            setEditing({ accountId: line.accountId ?? null, ticker: line.ticker, name: line.name })
          }
        />
      )}

      {/* Siblings, not nested: two overlays in one subtree fight over the focus trap. While the
          classification dialog is open, the panel closes, and it comes back when the dialog does. */}
      <UnclassifiedBreakdownDialog
        open={dialogAxis !== null && editing === null}
        axis={dialogAxis ?? headlineAxis}
        data={data}
        onAxisChange={setDialogAxis}
        onClassify={(item) =>
          setEditing({ accountId: item.accountId ?? null, ticker: item.ticker, name: item.name })
        }
        onClose={() => setDialogAxis(null)}
      />

      <HoldingClassificationModal
        open={editing !== null}
        accountId={editing?.accountId ?? null}
        ticker={editing?.ticker ?? null}
        name={editing?.name}
        onClose={() => setEditing(null)}
      />
    </div>
  )
}
