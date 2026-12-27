import { useId } from 'react'
import { useTranslation } from 'react-i18next'
import { Collapsible } from '@astryxdesign/core/Collapsible'
import { Field } from '@astryxdesign/core/Field'
import { SelectableCard } from '@astryxdesign/core/SelectableCard'
import { SelectableCardGroup } from '@astryxdesign/core/SelectableCardGroup'
import { Text } from '@astryxdesign/core/Text'
import { ReportsDisclosure } from '@/components/shared/ReportsDisclosure'

interface ReportsChoiceProps {
  /** `null` until the person answers: no answer is ever chosen for them. */
  value: boolean | null
  onChange: (share: boolean) => void
  /** Set once the screen was sent without an answer. */
  error?: string
  desktop: boolean
}

const ANSWERS = [
  { value: 'share', label: 'telemetry.consent.share' },
  { value: 'decline', label: 'telemetry.consent.decline' },
] as const

/**
 * The anonymous reports question on the screen that creates the account. The two answers look the
 * same and neither is chosen in advance, so a yes is always one the person gave. Nothing leaves
 * before that screen is sent: the answer travels with the account, and the server saves both. The
 * caller shows it only when the server says reports have somewhere to go.
 */
export function ReportsChoice({ value, onChange, error, desktop }: ReportsChoiceProps) {
  const { t } = useTranslation()
  const id = useId()
  return (
    // data-invalid: the group cannot take the focus itself, so the form sends it to the first answer.
    <div className="flex flex-col gap-3" data-invalid={error ? 'true' : undefined}>
      <Field
        label={t('telemetry.choice.title')}
        description={t('telemetry.choice.hint')}
        inputID={id}
        labelID={`${id}-label`}
        descriptionID={`${id}-hint`}
        isGroupLabel
        status={error ? { type: 'error', message: error } : undefined}
        // Detached: attached, the message's background rises behind a single input and would show
        // between the two answers.
        statusVariant="detached"
      >
        <SelectableCardGroup
          id={id}
          label={t('telemetry.choice.title')}
          isLabelHidden
          aria-describedby={`${id}-hint`}
          value={value === null ? null : value ? 'share' : 'decline'}
          onChange={(answer) => onChange(answer === 'share')}
        >
          {/* The group lays its children out in a row, so the grid asks for the whole width. */}
          <div className="grid w-full grid-cols-2 gap-2">
            {ANSWERS.map((answer) => (
              <SelectableCard key={answer.value} value={answer.value} label={t(answer.label)} padding={3} height="100%">
                <span className="flex h-full items-center justify-center text-center">
                  <Text weight="medium">{t(answer.label)}</Text>
                </span>
              </SelectableCard>
            ))}
          </div>
        </SelectableCardGroup>
      </Field>
      <Collapsible trigger={<Text type="supporting" weight="medium">{t('telemetry.choice.details')}</Text>} defaultIsOpen={false}>
        <div className="pt-3">
          <ReportsDisclosure desktop={desktop} headingLevel={2} />
        </div>
      </Collapsible>
    </div>
  )
}
