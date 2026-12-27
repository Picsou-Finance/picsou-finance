import { useId } from 'react'
import { useTranslation } from 'react-i18next'
import { Heading } from '@astryxdesign/core/Heading'
import { Text } from '@astryxdesign/core/Text'

const COLLECTED = ['collected1', 'collected2', 'collected3'] as const
const NEVER = ['never1', 'never2', 'never3'] as const

/**
 * What anonymous reports hold and what they never do. The one wording for every place that asks:
 * the first screen, the consent dialog and Settings, so no two of them promise different things.
 * `desktop`: the reports are cleaned on the person's own machine, there is no server of theirs.
 * `headingLevel`: one under the title of the screen or card that holds it. The size stays the same:
 * these name two lists inside a card, never above the card's own title.
 */
export function ReportsDisclosure({ desktop, headingLevel = 3 }: { desktop: boolean; headingLevel?: 2 | 3 }) {
  const { t } = useTranslation()
  return (
    <div className="flex flex-col gap-4">
      <DisclosureList level={headingLevel} title={t('telemetry.consent.neverTitle')} items={NEVER.map((k) => t(`telemetry.consent.${k}`))} />
      <DisclosureList level={headingLevel} title={t('telemetry.consent.collectedTitle')} items={COLLECTED.map((k) => t(`telemetry.consent.${k}`))} />
      <Text type="supporting" color="secondary">
        {desktop ? t('telemetry.consent.tunnelDesktop') : t('telemetry.consent.tunnel')}
      </Text>
    </div>
  )
}

function DisclosureList({ level, title, items }: { level: 2 | 3; title: string; items: string[] }) {
  const id = useId()
  return (
    <section aria-labelledby={id} className="flex flex-col gap-1.5">
      <Heading level={4} accessibilityLevel={level} id={id}>{title}</Heading>
      <ul className="flex list-disc flex-col gap-1 pl-5 marker:text-[var(--color-icon-accent)]">
        {items.map((item) => (
          <li key={item}><Text>{item}</Text></li>
        ))}
      </ul>
    </section>
  )
}
