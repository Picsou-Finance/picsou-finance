import { describe, expect, it } from 'vitest'
import de from './locales/de.json'
import en from './locales/en.json'
import es from './locales/es.json'
import fr from './locales/fr.json'

/**
 * The words on Enable Banking's own screens, read from its Control Panel and documentation in
 * December 2026. Their interface is in English only, so a translated or shortened name sends
 * people looking for a field that is not there. When they rename one, change it here first.
 */
const LABELS = {
  body: ['API applications', 'Add a new application'],
  environment: ['Production', 'Sandbox'],
  keyMethod: ['Generate in the browser (using SubtleCrypto) and export private key'],
  name: ['Application name'],
  redirectUrls: ['Allowed redirect URLs'],
  description: ['Application description'],
  email: ['Email for data protection matters'],
  policyUrls: ['Privacy URL of the application', 'Terms URL of the application'],
  register: ['Register'],
  activationBody: ['Inactive', 'Activate by linking accounts', 'ASPSP', 'Usage type', 'Link', 'Request activation'],
  restrictedMode: ['Link accounts'],
} as const
const KEY_LABELS = {
  uploadInstruction: [
    'Generate outside the browser and import public certificate',
    'Public certificate in PEM format',
  ],
} as const

/** Quoted as the locale quotes, so "Link" is the button and not a part of "Link accounts". */
const quoted = (text: string) =>
  [...text.matchAll(/«\s*([^»]+?)\s*»|„([^“]+)“|"([^"]+)"/g)].map((m) => m[1] ?? m[2] ?? m[3])

describe.each(Object.entries({ fr, en, de, es }))('Enable Banking labels in %s', (_, locale) => {
  it.each(Object.entries(LABELS))('names the fields of %s as Enable Banking writes them', (key, labels) => {
    const text = (locale.setup.enablebanking.redirect as Record<string, string>)[key]
    expect(quoted(text)).toEqual(expect.arrayContaining([...labels]))
  })

  it.each(Object.entries(KEY_LABELS))('names where the key goes in %s', (key, labels) => {
    const text = (locale.admin.enableBanking.key as Record<string, string>)[key]
    expect(quoted(text)).toEqual(expect.arrayContaining([...labels]))
  })
})
