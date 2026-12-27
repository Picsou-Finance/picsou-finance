import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { Icon } from '@astryxdesign/core/Icon'
import { List, ListItem } from '@astryxdesign/core/List'
import { ProgressBar } from '@astryxdesign/core/ProgressBar'
import { Text } from '@astryxdesign/core/Text'
import { Plus } from '@phosphor-icons/react'
import { useMoney } from '@/hooks/use-money'
import { formatLocalDate, formatPercent } from '@/lib/utils'
import { GoalStateLabel } from '@/pages/goals/GoalCards'
import { plansByStatus, savingsGoalState, type PlanStatus } from '@/pages/goals/plan-math'
import type { GoalProgress } from '@/types/api'
import { CardTitleRow, CardLink } from '@/components/shared/CardTitleRow'

const SHOWN = 3

/**
 * The member's goals, both shapes of them: the savings targets closest to done, then the
 * scheduled investments. The card once listed the targets alone and told a member who only had
 * scheduled investments that no goal was defined.
 */
export function GoalsCard({ goals, today }: { goals: readonly GoalProgress[]; today: string }) {
  const { t } = useTranslation()
  const targets = goals
    .filter(g => g.type !== 'RECURRING_INVESTMENT')
    .sort((a, b) => (b.percentComplete ?? 0) - (a.percentComplete ?? 0))
  const rows = [
    ...targets.map(goal => <SavingsGoalRow key={goal.id} goal={goal} today={today} />),
    ...plansByStatus(goals, today).map(({ goal, status }) => <PlanRow key={goal.id} goal={goal} status={status} />),
  ]

  return (
    <Card padding={5} height="100%">
      <CardTitleRow
        title={t('dashboard.goals')}
        action={rows.length > 0
          // Past three, the link says how many more there are.
          ? <CardLink label={rows.length > SHOWN ? t('dashboard.otherGoals', { count: rows.length - SHOWN }) : t('dashboard.goalsCard.all')} href="/goals" />
          : undefined}
      />
      {rows.length === 0 ? (
        <div className="flex flex-col items-start gap-3">
          <Text color="secondary">{t('dashboard.noGoals')}</Text>
          <Button label={t('goals.addGoal')} variant="secondary" size="sm" icon={<Icon icon={Plus} />} href="/goals" />
        </div>
      ) : (
        <List density="compact" edge="outset" hasDividers className="picsou-list-ends-card">
          {rows.slice(0, SHOWN)}
        </List>
      )}
    </Card>
  )
}

function useWholeAmount(): (value: number) => string {
  const money = useMoney()
  return value => money.amount(value, undefined, { maximumFractionDigits: 0 })
}

/** A savings target: its state, its bar, and the amount saved against the target. */
function SavingsGoalRow({ goal, today }: { goal: GoalProgress; today: string }) {
  const { t } = useTranslation()
  const whole = useWholeAmount()
  const percent = goal.percentComplete ?? 0
  const state = savingsGoalState(goal, today)
  return (
    <ListItem
      href={`/goals/${goal.id}`}
      // The state sits in the label row rather than in the item's end column: an end column takes
      // each row's own width, so the bars below would end at a different place on every row.
      label={
        <span className="flex items-baseline justify-between gap-3">
          <span className="min-w-0">{goal.name}</span>
          {state && <span className="shrink-0 self-center"><GoalStateLabel state={state} /></span>}
        </span>
      }
      description={
        <span className="mt-1.5 flex flex-col gap-1.5">
          <ProgressBar
            label={t('dashboard.goalsCard.progressLabel', { name: goal.name })}
            value={Math.min(100, percent)}
            isLabelHidden
          />
          <span className="flex items-baseline justify-between gap-3">
            <Text color="secondary" hasTabularNumbers>
              {t('dashboard.goalsCard.progress', { current: whole(goal.currentTotal), target: whole(goal.targetAmount ?? 0) })}
            </Text>
            <Text color="secondary" hasTabularNumbers>{formatPercent(percent, { fractionDigits: 0 })}</Text>
          </span>
        </span>
      }
    />
  )
}

/**
 * A scheduled investment: what goes in each month and the account it goes into. It has no target,
 * so no bar is drawn for it; one that is not running says since or from when instead.
 */
function PlanRow({ goal, status }: { goal: GoalProgress; status: PlanStatus }) {
  const { t } = useTranslation()
  const whole = useWholeAmount()
  const account = goal.accounts[0]
  const detail =
    status === 'ended' && goal.endDate
      ? t('goals.endedOn', { date: formatLocalDate(goal.endDate) })
      : status === 'upcoming' && goal.startDate
        ? t('goals.startsOn', { date: formatLocalDate(goal.startDate) })
        : account && t('goals.card.onAccount', { account: account.name, amount: whole(goal.currentTotal) })
  return (
    <ListItem
      href={`/goals/${goal.id}`}
      label={
        <span className="flex items-baseline justify-between gap-3">
          <span className="min-w-0">{goal.name}</span>
          <span className="flex shrink-0 items-baseline gap-1.5">
            <Text weight="medium" hasTabularNumbers>{whole(goal.monthlyAmount ?? 0)}</Text>
            <Text color="secondary">{t('goals.card.perMonth')}</Text>
          </span>
        </span>
      }
      // An element, not a string: Astryx cuts a string description to one line.
      description={detail && <span>{detail}</span>}
    />
  )
}
