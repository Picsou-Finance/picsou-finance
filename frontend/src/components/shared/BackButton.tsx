import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { Icon } from '@astryxdesign/core/Icon'
import { ArrowLeft } from '@phosphor-icons/react'

/** Back to a dialog's previous view. */
export function BackButton({ onClick }: { onClick: () => void }) {
  const { t } = useTranslation()
  return (
    // Pulled left by its own inset, so the arrow lines up with the content under it.
    <div className="-ml-2 self-start">
      <Button label={t('common.back')} variant="ghost" size="sm" icon={<Icon icon={ArrowLeft} />} onClick={onClick} />
    </div>
  )
}
