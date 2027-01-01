import { useTranslation } from 'react-i18next'
import { Link } from '@astryxdesign/core/Link'
import { PICSOU_GITHUB_URL } from '@/lib/whats-new-latest'

const POLICY_PAGES = ['SECURITY.md', 'LICENSE'] as const

/**
 * What to answer in Enable Banking's "Add a new application" form, in the order its Production
 * form asks, each field under the name written there. Shared by the first-run wizard and
 * Administration, so a change on their side is followed in one place. The names are theirs, in
 * English in every language: `i18n/enable-banking-labels.test.ts` holds the list.
 */
export function EnableBankingFormGuide() {
  const { t } = useTranslation()
  return (
    <ol className="flex list-decimal flex-col gap-2 pl-5 text-sm text-muted-foreground *:pl-1">
      <li>{t('setup.enablebanking.redirect.environment')}</li>
      <li>{t('setup.enablebanking.redirect.keyMethod')}</li>
      <li>{t('setup.enablebanking.redirect.name')}</li>
      <li>{t('setup.enablebanking.redirect.redirectUrls')}</li>
      <li>{t('setup.enablebanking.redirect.description')}</li>
      <li>{t('setup.enablebanking.redirect.email')}</li>
      <li>
        {t('setup.enablebanking.redirect.policyUrls')}
        <span className="mt-1 flex flex-wrap gap-x-4 gap-y-1">
          {POLICY_PAGES.map((page) => (
            <Link key={page} href={`${PICSOU_GITHUB_URL}/blob/main/${page}`} isExternalLink type="supporting">{page}</Link>
          ))}
        </span>
      </li>
      <li>{t('setup.enablebanking.redirect.register')}</li>
    </ol>
  )
}
