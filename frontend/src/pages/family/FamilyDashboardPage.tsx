import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { Heading } from '@astryxdesign/core/Heading'
import { Icon } from '@astryxdesign/core/Icon'
import { InfoTip } from '@astryxdesign/core/InfoTip'
import { List, ListItem } from '@astryxdesign/core/List'
import { ProgressBar } from '@astryxdesign/core/ProgressBar'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Text } from '@astryxdesign/core/Text'
import { ShareNetwork } from '@phosphor-icons/react'
import { useMoney } from '@/hooks/use-money'
import { AccountMark } from '@/components/shared/AccountMark'
import { CardHeader } from '@/components/shared/CardHeader'
import { PageHeader } from '@/components/shared/PageHeader'
import { ErrorState } from '@/components/shared/ErrorState'
import { FactRow, FactTable } from '@/components/shared/FactTable'
import { useFamilyDashboard } from '@/features/family/hooks'
import type { SharedAccountInfo, SharedGoalInfo } from '@/features/family/api'
import type { AccountType } from '@/types/api'
import { accountTypeLabelKey } from '@/lib/constants'
import { formatLocalDate, formatPercent, toLocalIsoDate } from '@/lib/utils'
import { planStatus } from '@/pages/goals/plan-math'

/**
 * What the members of the household share with each other: the sum of the shared accounts, the
 * accounts themselves and the shared goals. Each member chooses what they share in Settings, so
 * the page links there, and an empty list says where the choice is made.
 */
export function FamilyDashboardPage() {
  const { t } = useTranslation()
  const { data, isLoading, isError, refetch } = useFamilyDashboard()

  const header = (
    <PageHeader
      title={t('family.dashboard.title')}
      actions={
        <Button
          label={t('family.dashboard.manageSharing')}
          variant="secondary"
          icon={<Icon icon={ShareNetwork} />}
          href="/settings/family"
        />
      }
    />
  )

  if (isLoading) {
    return (
      <div className="flex flex-col space-y-4">
        {header}
        <Skeleton height={136} />
        <Skeleton height={200} />
      </div>
    )
  }

  if (isError || !data) {
    return (
      <div className="flex flex-col space-y-4">
        {header}
        <ErrorState message={t('family.dashboard.error')} onRetry={() => void refetch()} />
      </div>
    )
  }

  return (
    <div className="flex flex-col space-y-4">
      {header}
      <NetWorthCard total={data.totalSharedNetWorth} accounts={data.sharedAccounts.length} />
      <SharedAccountsCard accounts={data.sharedAccounts} />
      <SharedGoalsSection goals={data.sharedGoals} />
    </div>
  )
}

function NetWorthCard({ total, accounts }: { total: number; accounts: number }) {
  const { t } = useTranslation()
  const money = useMoney()
  return (
    <Card padding={5}>
      <div className="flex min-w-0 flex-col gap-1.5">
        {/* What the figure adds up sits behind the info icon, as on the home page's net worth;
            an empty household keeps its line in view, since it says what to do. */}
        <div className="flex items-center gap-1.5">
          <Text type="label" color="secondary">{t('family.dashboard.sharedNetWorth')}</Text>
          {accounts > 0 && (
            <InfoTip
              label={t('family.dashboard.sharedNetWorth')}
              content={t('family.dashboard.netWorthHint', { count: accounts })}
            />
          )}
        </div>
        <Text type="display-1" weight="semibold" hasTabularNumbers>{money.amount(total)}</Text>
        {accounts === 0 && <Text color="secondary">{t('family.dashboard.netWorthEmpty')}</Text>}
      </div>
    </Card>
  )
}

/** One row per shared account: its name, its type and whose it is, then its balance. */
function SharedAccountsCard({ accounts }: { accounts: SharedAccountInfo[] }) {
  const { t } = useTranslation()
  const money = useMoney()
  return (
    <Card padding={5}>
      <CardHeader title={t('family.dashboard.sharedAccounts')} />
      {accounts.length === 0 ? (
        <Text color="secondary">{t('family.dashboard.noSharedAccounts')}</Text>
      ) : (
        <List edge="outset" hasDividers>
          {accounts.map((account) => (
            <ListItem
              key={account.id}
              startContent={<AccountMark account={{ ...account, type: account.type as AccountType }} />}
              label={<Text weight="medium" className="break-words">{account.name}</Text>}
              description={`${t(accountTypeLabelKey(account.type))} · ${account.ownerName}`}
              endContent={
                <span className="flex flex-col items-end">
                  <Text weight="semibold" hasTabularNumbers className="whitespace-nowrap">
                    {money.amount(account.balanceEur)}
                  </Text>
                  {/* An account kept in another currency also says what it holds in it. */}
                  {account.currency !== money.currency && (
                    <Text type="supporting" color="secondary" hasTabularNumbers className="whitespace-nowrap">
                      {money.amount(account.balance, account.currency)}
                    </Text>
                  )}
                </span>
              }
            />
          ))}
        </List>
      )}
    </Card>
  )
}

function SharedGoalsSection({ goals }: { goals: SharedGoalInfo[] }) {
  const { t } = useTranslation()
  const [today] = useState(() => toLocalIsoDate())
  if (goals.length === 0) {
    return (
      <Card padding={5}>
        <CardHeader title={t('family.dashboard.sharedGoals')} />
        <Text color="secondary">{t('family.dashboard.noSharedGoals')}</Text>
      </Card>
    )
  }
  return (
    <section className="flex flex-col gap-3" aria-labelledby="family-goals">
      <Heading level={2} id="family-goals">{t('family.dashboard.sharedGoals')}</Heading>
      <div className="grid gap-4 md:grid-cols-2">
        {goals.map((goal) =>
          goal.targetAmount == null
            ? <SharedPlanCard key={goal.id} goal={goal} today={today} />
            : <SharedGoalCard key={goal.id} goal={goal} target={goal.targetAmount} />,
        )}
      </div>
    </section>
  )
}

/**
 * A shared goal as on the Goals page: what it holds out of its target and the share as a bar.
 * Who put in how much follows only when it tells something the amount does not: several members,
 * or one who is not the owner.
 */
function SharedGoalCard({ goal, target }: { goal: SharedGoalInfo; target: number }) {
  const { t } = useTranslation()
  const money = useMoney()
  // Whole euros, as on the Goals page: cents say nothing about how far a goal is.
  const whole = (value: number) => money.amount(value, undefined, { maximumFractionDigits: 0 })
  const percent = target > 0 ? (goal.currentTotal / target) * 100 : 0
  const showsContributions =
    goal.contributions.length > 1 ||
    (goal.contributions.length === 1 && goal.contributions[0].memberName !== goal.ownerName)
  return (
    <Card padding={5} height="100%">
      <div className="flex flex-col gap-3">
        <div className="flex flex-col gap-0.5">
          <Heading level={3} className="break-words">{goal.name}</Heading>
          <Text type="supporting" color="secondary">{t('family.dashboard.goalOwner', { name: goal.ownerName })}</Text>
        </div>
        <div>
          <div className="flex items-baseline justify-between gap-3">
            <span className="flex min-w-0 flex-wrap items-baseline gap-x-2">
              <Text type="display-3" weight="semibold" hasTabularNumbers>{whole(goal.currentTotal)}</Text>
              <Text color="secondary" hasTabularNumbers>
                {t('family.dashboard.goalOf', { target: whole(target) })}
              </Text>
            </span>
            {/* A share, so it survives privacy mode when the amounts beside it do not. */}
            <Text color="secondary" hasTabularNumbers>{formatPercent(percent, { fractionDigits: 0 })}</Text>
          </div>
          <div className="mt-3">
            <ProgressBar
              label={t('family.dashboard.goalProgress', { name: goal.name })}
              isLabelHidden
              value={Math.min(100, Math.max(0, percent))}
            />
          </div>
        </div>
        {showsContributions && (
          <div className="flex flex-col gap-3 border-t border-border pt-4">
            <Text weight="medium">{t('family.dashboard.contributions')}</Text>
            <FactTable label={t('family.dashboard.contributions')}>
              {goal.contributions.map((c) => <FactRow key={c.memberName} label={c.memberName} value={whole(c.amount)} />)}
            </FactTable>
          </div>
        )}
      </div>
    </Card>
  )
}

/**
 * A shared scheduled investment: what goes in each month. It has no target, so no bar and no share;
 * one that is not running says since or from when.
 */
function SharedPlanCard({ goal, today }: { goal: SharedGoalInfo; today: string }) {
  const { t } = useTranslation()
  const money = useMoney()
  const status = planStatus(goal, today)
  const when =
    status === 'ended' && goal.endDate
      ? t('goals.endedOn', { date: formatLocalDate(goal.endDate) })
      : status === 'upcoming' && goal.startDate
        ? t('goals.startsOn', { date: formatLocalDate(goal.startDate) })
        : null
  return (
    <Card padding={5} height="100%">
      <div className="flex flex-col gap-3">
        <div className="flex flex-col gap-0.5">
          <Heading level={3} className="break-words">{goal.name}</Heading>
          <Text type="supporting" color="secondary">{t('family.dashboard.planOwner', { name: goal.ownerName })}</Text>
        </div>
        <span className="flex min-w-0 flex-wrap items-baseline gap-x-2">
          <Text type="display-3" weight="semibold" hasTabularNumbers>
            {money.amount(goal.monthlyAmount ?? 0, undefined, { maximumFractionDigits: 0 })}
          </Text>
          <Text color="secondary">{t('goals.card.perMonth')}</Text>
        </span>
        {when && <Text type="supporting" color="secondary">{when}</Text>}
      </div>
    </Card>
  )
}
