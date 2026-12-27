import { mkdirSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { expect, test, type Page } from '@playwright/test'
import app from '../package.json' with { type: 'json' }

const SHOTS = [
  { name: 'home', path: '/', theme: 'light' },
  { name: 'home-dark', path: '/', theme: 'dark' },
  { name: 'accounts', path: '/accounts', theme: 'light' },
  { name: 'budget', path: '/budget', theme: 'light' },
  { name: 'investments', path: '/accounts/2', theme: 'light' },
  { name: 'analysis', path: '/analysis', theme: 'light', tab: 1 },
] as const

test.use({
  viewport: { width: 1440, height: 900 },
  // Twice the width a README shows an image at, near enough.
  deviceScaleFactor: 1.25,
  contextOptions: { reducedMotion: 'reduce' },
  // On Linux, hinted glyphs snap to whole pixels and close the spaces between words.
  launchOptions: { args: ['--font-render-hinting=none'] },
})

/** Playwright writes PNG and JPEG only. The browser turns the capture into a WebP a tenth of the size. */
async function toWebp(page: Page, png: Buffer) {
  const base64 = await page.evaluate(async (source) => {
    const image = new Image()
    image.src = `data:image/png;base64,${source}`
    await image.decode()
    const canvas = document.createElement('canvas')
    canvas.width = image.width
    canvas.height = image.height
    canvas.getContext('2d')!.drawImage(image, 0, 0)
    return canvas.toDataURL('image/webp', 0.9).split(',')[1]
  }, png.toString('base64'))
  return Buffer.from(base64, 'base64')
}

for (const locale of ['en', 'fr', 'de', 'es']) {
  for (const shot of SHOTS) {
    test(`${locale} ${shot.name}`, async ({ page }) => {
      await page.addInitScript(({ locale, theme, version }) => {
        localStorage.setItem('picsou-locale', locale)
        localStorage.setItem('theme', theme)
        // No Christmas decor and no "What's new" card: both would date the image.
        const state = { sidebarCollapsed: false, christmasMode: 'off', dismissedWhatsNewVersion: version }
        localStorage.setItem('picsou-app', JSON.stringify({ state, version: 0 }))
      }, { locale, theme: shot.theme, version: app.version })
      // The 10th: a month with spending behind it and payments still to come.
      const day = new Date()
      day.setDate(10)
      day.setHours(10, 0, 0, 0)
      await page.clock.setFixedTime(day)

      await page.goto(shot.path)
      await page.waitForLoadState('networkidle')
      if ('tab' in shot) {
        await page.getByRole('main').getByRole('tab').nth(shot.tab).click()
        await page.mouse.move(0, 0)
      }
      const main = page.getByRole('main')
      await expect(main.getByRole('heading', { level: 1 })).toBeVisible()
      // Visible ones only: a closed dialog keeps its own in the page.
      await expect(main.locator('.astryx-skeleton').filter({ visible: true })).toHaveCount(0)
      await page.evaluate(() => document.fonts.ready)
      // The charts draw their curve over a second and a half, whatever the motion preference.
      await page.waitForTimeout(2500)
      // A chart follows its card's size a moment late, and is drawn shrunk until then.
      await expect.poll(() => main.locator('.recharts-responsive-container').evaluateAll((boxes) =>
        boxes.every((box) => {
          const chart = box.querySelector('svg.recharts-surface') as SVGSVGElement | null
          return chart !== null && Math.abs(chart.viewBox.baseVal.width - box.clientWidth) <= 1
        }))).toBe(true)

      const folder = join(import.meta.dirname, '..', '..', 'docs', 'screenshots', locale)
      mkdirSync(folder, { recursive: true })
      writeFileSync(join(folder, `${shot.name}.webp`), await toWebp(page, await page.screenshot()))
    })
  }
}
