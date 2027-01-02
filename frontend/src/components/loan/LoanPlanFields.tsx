import { Controller, useFieldArray, useWatch, type Control, type FieldErrors } from 'react-hook-form'
import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { Icon } from '@astryxdesign/core/Icon'
import { Selector } from '@astryxdesign/core/Selector'
import { Text } from '@astryxdesign/core/Text'
import { Trash } from '@phosphor-icons/react'
import type { AccountFormData, AccountFormValues } from '@/components/shared/AccountForm'
import { NumericField } from '@/components/shared/NumericInput'
import { PrivateAmountField } from '@/components/shared/PrivateAmountField'
import { parseAmount } from '@/lib/utils'
import { REPAYMENT_KINDS } from './loan-plan'

interface LoanPlanFieldsProps {
  control: Control<AccountFormValues, unknown, AccountFormData>
  errors: FieldErrors<AccountFormValues>['steps']
}

/**
 * A loan's repayment plan, step by step as its offer lists it: a deferral, then payments that
 * change. Empty for a loan with one level payment.
 */
export function LoanPlanFields({ control, errors }: LoanPlanFieldsProps) {
  const { t } = useTranslation()
  const { fields, append, remove } = useFieldArray({ control, name: 'steps' })
  const steps = useWatch({ control, name: 'steps' }) ?? []
  const planned = steps.reduce((sum, step) => sum + (parseAmount(step.installments) || 0), 0)
  const status = (message: string | undefined) => (message ? { type: 'error' as const, message: t(message) } : undefined)

  return (
    <div role="group" aria-labelledby="loan-plan-title" className="flex flex-col gap-4">
      <div className="flex flex-col gap-1">
        <Text id="loan-plan-title" weight="medium">{t('debt.plan.title')}</Text>
        <Text type="supporting" color="secondary">{t('debt.plan.hint')}</Text>
      </div>
      {fields.map((step, i) => (
        <div
          key={step.id}
          role="group"
          aria-label={t('debt.plan.step', { number: i + 1 })}
          className="grid grid-cols-1 items-start gap-4 rounded-lg border border-border/60 p-4 sm:grid-cols-2"
        >
          <Controller
            name={`steps.${i}.kind`}
            control={control}
            render={({ field }) => (
              <Selector
                label={t('debt.plan.kind')}
                options={REPAYMENT_KINDS.map((kind) => ({ value: kind, label: t(`debt.plan.kinds.${kind}`) }))}
                value={field.value}
                onChange={field.onChange}
                presentation="adaptive"
                width="100%"
              />
            )}
          />
          <Controller
            name={`steps.${i}.installments`}
            control={control}
            render={({ field }) => (
              <NumericField
                ref={field.ref}
                label={t('debt.plan.installments')}
                inputMode="numeric"
                value={field.value ?? ''}
                onChange={field.onChange}
                onBlur={field.onBlur}
                status={status(errors?.[i]?.installments?.message)}
              />
            )}
          />
          {steps[i]?.kind === 'PAYMENT' && (
            <Controller
              name={`steps.${i}.monthlyPayment`}
              control={control}
              render={({ field }) => (
                <PrivateAmountField
                  ref={field.ref}
                  label={t('debt.plan.payment')}
                  value={field.value ?? ''}
                  onChange={field.onChange}
                  onBlur={field.onBlur}
                  status={status(errors?.[i]?.monthlyPayment?.message)}
                />
              )}
            />
          )}
          <Button
            type="button"
            label={t('debt.plan.removeStep', { number: i + 1 })}
            icon={<Icon icon={Trash} />}
            isIconOnly
            variant="ghost"
            onClick={() => remove(i)}
            className="picsou-touch-hit justify-self-end self-end sm:col-start-2"
          />
        </div>
      ))}
      <div className="flex flex-wrap items-center justify-between gap-3">
        <Button
          type="button"
          label={t('debt.plan.addStep')}
          variant="secondary"
          onClick={() => append({ kind: 'PAYMENT', installments: '', monthlyPayment: '' })}
          className="picsou-touch-hit"
        />
        {fields.length > 0 && (
          <Text type="supporting" color="secondary">{t('debt.plan.total', { count: planned })}</Text>
        )}
      </div>
    </div>
  )
}
