import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { Dialog } from '@astryxdesign/core/Dialog'
import { Text } from '@astryxdesign/core/Text'
import { DialogLayout } from '@/components/shared/DialogForm'
import { ReportsDisclosure } from '@/components/shared/ReportsDisclosure'
import { useUpdateTelemetry } from '@/features/admin/hooks'
import { useTelemetryConsentPrompt } from '@/features/telemetry/hooks'
import { useAppStore } from '@/stores/app-store'

/**
 * One-time opt-in prompt, for ADMIN users only (consent is instance-wide). Shown when the server
 * has a collector and nobody has answered yet: an account created before the first screen asked
 * (`ReportsChoice`), or one that came from single sign-on. Such an instance is never switched on
 * without an answer. Dismissing only hides it for this page load; it stays UNSET (= off) and asks
 * again next time.
 */
export function TelemetryConsentDialog() {
  const { t } = useTranslation()
  // Waits for the one-time sidebar prompt so two modals never stack on first launch.
  const { open } = useTelemetryConsentPrompt()
  const dismiss = useAppStore((s) => s.dismissTelemetryConsent)
  const desktopMode = useAppStore((s) => s.desktopMode)
  const update = useUpdateTelemetry()
  // Which answer is being saved, so only that button spins.
  const [choice, setChoice] = useState<boolean | null>(null)
  const [error, setError] = useState<string | null>(null)

  function choose(enabled: boolean) {
    setChoice(enabled)
    setError(null)
    update.mutate(enabled, {
      // Said in the dialog, which stays open for another try; a toast behind it would be missed.
      onError: () => setError(t('telemetry.consent.error')),
    })
  }

  return (
    <Dialog isOpen={open} onOpenChange={(next) => { if (!next) dismiss() }} width={560} padding={6} purpose="info">
      {open && (
        <DialogLayout
          title={t('telemetry.consent.title')}
          onClose={dismiss}
          error={error}
          footer={
            // Same size, same weight and the order of the first screen, unlike the actions of other
            // dialogs: a yes that stands out would push for it.
            <div className="grid grid-cols-2 gap-3">
              <Button
                label={t('telemetry.consent.share')}
                variant="secondary"
                isDisabled={update.isPending}
                isLoading={update.isPending && choice === true}
                onClick={() => choose(true)}
                className="picsou-touch-hit w-full"
              />
              <Button
                label={t('telemetry.consent.decline')}
                variant="secondary"
                isDisabled={update.isPending}
                isLoading={update.isPending && choice === false}
                onClick={() => choose(false)}
                className="picsou-touch-hit w-full"
              />
            </div>
          }
        >
          <Text color="secondary">{t('telemetry.consent.intro')}</Text>
          <ReportsDisclosure desktop={desktopMode} />
        </DialogLayout>
      )}
    </Dialog>
  )
}
