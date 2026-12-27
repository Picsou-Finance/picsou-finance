import type { ExchangeType } from '@/types/api'
import { BackButton } from '@/components/shared/BackButton'
import { SignInContext } from '@/features/sync/sign-in-again'
import { CONNECTOR_PANELS, type PanelConnectorId } from './connector-panels'
import { CryptoExchangeForm } from './CryptoExchangeForm'

/** What the Sync all dialog signs in to: a connector's own session, or an exchange's API key. */
export type SignInTarget = { connector: PanelConnectorId } | { exchange: ExchangeType }

interface SyncAllSignInProps {
  target: SignInTarget
  onBack: () => void
  /** The bank accepted the login; the import it queued shows on the connection's row. */
  onSignedIn: () => void
}

/** The Sync all dialog's second view: signing in to one connection without leaving the dialog. */
export function SyncAllSignIn({ target, onBack, onSignedIn }: SyncAllSignInProps) {
  const Panel = 'connector' in target ? CONNECTOR_PANELS[target.connector] : null
  return (
    <>
      <BackButton onClick={onBack} />
      {'exchange' in target && <CryptoExchangeForm variant="modal" exchange={target.exchange} onSuccess={onSignedIn} />}
      {Panel && <SignInContext value={onSignedIn}><Panel /></SignInContext>}
    </>
  )
}
