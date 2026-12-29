import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'
import { Text } from '@astryxdesign/core/Text'
import { ConfirmDialog } from '@/components/shared/ConfirmDialog'
import {
  ConnectorField, ConnectorNote, ConnectorSessionActions, ConnectorSignInCancel, ConnectorStatus, ConnectorSubmit,
} from './ConnectorControls'
import { ConnectorErrorCard } from './ConnectorDiagnostic'
import {
  useYomoniStatus,
  useConnectYomoni,
  useSyncYomoni,
  useDisconnectYomoni,
} from '@/features/sync/hooks'
import { useSignInAgain } from '@/features/sync/sign-in-again'
import { formatYomoniError } from '@/lib/errors'
import { formatDateTime } from '@/lib/utils'
import type { YomoniSyncResponse } from '@/types/api'

const STATUS_ERROR = 'ERROR'
const STATUS_REAUTH_REQUIRED = 'REAUTH_REQUIRED'

interface YomoniPanelProps {
  onConnected?: () => void
}

export function YomoniPanel({ onConnected }: YomoniPanelProps = {}) {
  const { t } = useTranslation()

  const [email, setEmail] = useState('')
  const [password, setPassword] = useState('')
  const [error, setError] = useState<string | null>(null)
  const [showDisconnectConfirm, setShowDisconnectConfirm] = useState(false)

  const { data: status, isLoading: statusLoading, error: statusError, refetch } = useYomoniStatus()

  const isConnected = status?.connected ?? false
  const needsReauth = status?.status === STATUS_REAUTH_REQUIRED
  const lastSyncFailed = status?.status === STATUS_ERROR
  const signIn = useSignInAgain(isConnected)

  const connectMutation = useConnectYomoni()
  const syncMutation = useSyncYomoni()
  const disconnectMutation = useDisconnectYomoni()

  function announce(result: YomoniSyncResponse) {
    toast.success(t('sync.yomoni.syncedToast', { count: result.contracts }))
    if (result.skippedContracts > 0) {
      toast.warning(t('sync.yomoni.skippedToast', { count: result.skippedContracts }))
    }
    if (result.unlistedLines > 0) {
      toast.info(t('sync.yomoni.unlistedToast', { count: result.unlistedLines }))
    }
  }

  function handleConnect(e: React.FormEvent) {
    e.preventDefault()
    if (!email.trim() || !password) return
    setError(null)
    connectMutation.mutate({ username: email.trim(), password }, {
      onSuccess: (result) => {
        setPassword('')
        announce(result)
        signIn.done()
        onConnected?.()
      },
      onError: (err) => setError(formatYomoniError(err, t, 'sync.yomoni.errors.connectFailed')),
    })
  }

  if (statusLoading) {
    return <Text type="supporting" color="secondary">{t('common.loading')}</Text>
  }
  if (!status && statusError) {
    return (
      <ConnectorErrorCard
        message={formatYomoniError(statusError, t, 'sync.yomoni.errors.statusFailed')}
        onRetry={() => void refetch()}
      />
    )
  }

  const loginForm = (
    <form onSubmit={handleConnect} className="flex flex-col gap-4">
      <Text type="supporting" color="secondary">
        {t(needsReauth ? 'sync.yomoni.reauthHint' : 'sync.yomoni.setupHint')}
      </Text>
      <ConnectorField
        id="yomoni-email" kind="email" label={t('sync.yomoni.email')}
        placeholder={t('sync.yomoni.emailPlaceholder')} value={email} onChange={setEmail}
      />
      <ConnectorField
        id="yomoni-password" kind="password" label={t('sync.yomoni.password')}
        value={password} onChange={setPassword}
      />
      <ConnectorSubmit
        busy={connectMutation.isPending}
        label={t(isConnected ? 'sync.yomoni.reconnect' : 'sync.yomoni.connect')}
      />
    </form>
  )

  return (
    <div className="flex flex-col gap-6">
      <ConnectorStatus
        connected={isConnected}
        activeLabel={t('sync.yomoni.connected')}
        attention={!isConnected ? undefined
          : needsReauth ? { label: t('sync.yomoni.statusReauth'), severity: 'warning' }
            : lastSyncFailed ? { label: t('sync.yomoni.statusError'), severity: 'error' } : undefined}
        scope={t('sync.yomoni.intro')}
      >
        {isConnected && status && (
          <ConnectorNote>
            {status.lastSyncedAt
              ? `${t('common.labelColon', { label: t('sync.yomoni.lastSync') })} ${formatDateTime(status.lastSyncedAt)}`
              : t('sync.yomoni.neverSynced')}
          </ConnectorNote>
        )}
      </ConnectorStatus>

      {error && <ConnectorErrorCard message={error} />}

      {(!signIn.connected || needsReauth) && loginForm}

      {signIn.cancel && !needsReauth && !connectMutation.isPending && (
        <ConnectorSignInCancel onCancel={() => { setError(null); signIn.close() }} />
      )}

      {signIn.connected && (
        // Signing in again is the form's job; removing the connection stays possible meanwhile.
        <ConnectorSessionActions
          translationPrefix="sync.yomoni"
          syncing={syncMutation.isPending}
          disconnecting={disconnectMutation.isPending}
          disconnectLabel={t('sync.yomoni.disconnect')}
          onSync={needsReauth ? undefined : () => syncMutation.mutate(undefined, {
            onSuccess: (result) => {
              setError(null)
              announce(result)
            },
            onError: (err: unknown) => setError(formatYomoniError(err, t, 'sync.yomoni.errors.syncFailed')),
          })}
          onSignInAgain={!needsReauth && (error || lastSyncFailed) ? () => { setError(null); signIn.start() } : undefined}
          onDisconnect={() => setShowDisconnectConfirm(true)}
        />
      )}

      <Text type="supporting" color="secondary">{t('sync.yomoni.scopeNote')}</Text>

      <ConfirmDialog
        open={showDisconnectConfirm}
        onOpenChange={setShowDisconnectConfirm}
        title={t('sync.yomoni.disconnect')}
        description={t('sync.yomoni.disconnectConfirm')}
        onConfirm={() => disconnectMutation.mutate(undefined, {
          onSuccess: () => {
            setShowDisconnectConfirm(false)
            setError(null)
          },
          onError: (err: unknown) => {
            setShowDisconnectConfirm(false)
            setError(formatYomoniError(err, t, 'sync.yomoni.errors.disconnectFailed'))
          },
        })}
        loading={disconnectMutation.isPending}
      />
    </div>
  )
}
