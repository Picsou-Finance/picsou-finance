import { useId } from 'react'
import { useTranslation } from 'react-i18next'
import { Card } from '@astryxdesign/core/Card'
import { Collapsible } from '@astryxdesign/core/Collapsible'
import { Switch } from '@astryxdesign/core/Switch'
import { Text } from '@astryxdesign/core/Text'
import { ReportsDisclosure } from '@/components/shared/ReportsDisclosure'

interface ReportsChoiceProps {
  value: boolean
  onChange: (share: boolean) => void
  desktop: boolean
}

/**
 * The anonymous reports choice on the screen that creates the account, on until the person turns
 * it off. Nothing leaves before that screen is sent: the choice travels with the account, and the
 * server saves both. The caller shows it only when the server says reports have somewhere to go.
 */
export function ReportsChoice({ value, onChange, desktop }: ReportsChoiceProps) {
  const { t } = useTranslation()
  const hintId = useId()
  return (
    <Card padding={4}>
      <div className="flex flex-col gap-3">
        <div className="flex items-start justify-between gap-4">
          <div className="flex min-w-0 flex-col gap-1">
            <Text weight="medium">{t('telemetry.section.toggle')}</Text>
            <Text id={hintId} type="supporting" color="secondary">{t('telemetry.choice.hint')}</Text>
          </div>
          <Switch
            label={t('telemetry.section.toggle')}
            isLabelHidden
            aria-describedby={hintId}
            value={value}
            onChange={onChange}
          />
        </div>
        <Collapsible trigger={<Text type="supporting" weight="medium">{t('telemetry.choice.details')}</Text>} defaultIsOpen={false}>
          <div className="pt-3">
            <ReportsDisclosure desktop={desktop} headingLevel={2} />
          </div>
        </Collapsible>
      </div>
    </Card>
  )
}
