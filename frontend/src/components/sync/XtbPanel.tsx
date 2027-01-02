import { ChartLineUp } from '@phosphor-icons/react'
import { SidecarSessionPanel } from '@/components/sync/SidecarSessionPanel'

interface XtbPanelProps {
  onConnected?: () => void
}

/**
 * XTB: e-mail and password, then the code XTB sends. Remembered, the login signs in again by itself:
 * Picsou's browser joins the member's trusted ones at XTB, which then asks for no code.
 */
export function XtbPanel({ onConnected }: XtbPanelProps = {}) {
  return (
    <SidecarSessionPanel
      provider="xtb"
      translationPrefix="sync.xtb"
      fieldIdPrefix="xtb"
      loginIcon={ChartLineUp}
      otpRetryable
      rememberCredentials
      onConnected={onConnected}
    />
  )
}
