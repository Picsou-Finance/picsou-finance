import { test, expect, type Page } from '@playwright/test'
import { setupLocale } from './helpers'

// The net worth card ends level with the to-do and month cards beside it. The room that column
// leaves over goes to the curve, never to a blank band under the balance sheet. The balance sheet
// reads as cells: an amount under its label, level with its neighbour's, a hairline between two of
// them (bare figures side by side read as one run of numbers).

async function balanceSheet(page: Page, { tallerTodo = false } = {}) {
  await setupLocale(page)
  await page.goto('/')
  const main = page.getByRole('main')
  const owned = main.getByText('Vous possédez', { exact: true })
  await expect(owned).toBeVisible()
  // Once the curve is drawn, the card has its final height.
  await expect(main.locator('.recharts-responsive-container svg').first()).toBeVisible()
  if (tallerTodo) {
    // The demo's to-do list is short enough for the card to be the taller one. A household with
    // more to do makes the column beside it taller, which is when the blank band showed.
    await main.getByRole('heading', { name: 'À traiter' }).evaluate((heading) => {
      ;(heading.closest('.astryx-card') as HTMLElement).style.minHeight = '640px'
    })
  }
  return owned.evaluate((label) => {
    const table = label.closest('dl')!
    const card = table.closest('.astryx-card')!
    const c = card.getBoundingClientRect()
    const g = table.getBoundingClientRect()
    return {
      blankBelow: c.bottom - g.bottom,
      rightGap: c.right - g.right,
      cells: [...table.children].map((cell) => {
        const box = cell.getBoundingClientRect()
        const label = cell.querySelector('dt')!.getBoundingClientRect()
        const value = cell.querySelector('dd')!.getBoundingClientRect()
        return {
          left: box.left - c.left,
          right: box.right - c.left,
          top: box.top - g.top,
          hairline: parseFloat(getComputedStyle(cell).borderLeftWidth),
          labelLeft: label.left - c.left,
          labelBottom: label.bottom - g.top,
          valueLeft: value.left - c.left,
          valueTop: value.top - g.top,
          valueHeight: value.height,
        }
      }),
    }
  })
}

test('a taller column beside the net worth card grows its curve, not a blank band', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 })
  const sheet = await balanceSheet(page, { tallerTodo: true })
  // The card's 20 px padding, and nothing more.
  expect(sheet.blankBelow).toBeLessThanOrEqual(21)
})

for (const width of [1440, 375]) {
  test(`the balance sheet sets each amount under its label, a hairline between two, at ${width} px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 })
    const { cells } = await balanceSheet(page)
    // Owned, owed and the monthly repayments: the demo has a loan.
    expect(cells).toHaveLength(3)
    for (const cell of cells) {
      expect(cell.valueTop).toBeGreaterThanOrEqual(cell.labelBottom)
      expect(Math.abs(cell.valueLeft - cell.labelLeft)).toBeLessThan(1)
      // "1 337 € par mois" on one line, even on a phone.
      expect(cell.valueHeight).toBeLessThan(32)
    }
    // Two amounts on one line: level, apart, and a hairline where the second cell starts.
    const [first, second, third] = cells
    expect(second.top).toBe(first.top)
    expect(Math.abs(second.valueTop - first.valueTop)).toBeLessThan(1)
    expect(second.left).toBeGreaterThanOrEqual(first.right)
    expect(second.hairline).toBeGreaterThan(0)
    // Alone under them on a phone, the third takes the whole line rather than half of it.
    if (width === 375) expect(third.right).toBeCloseTo(second.right, 0)
    // The first label stands on the card's 20 px edge, its own hairline out of sight.
    expect(Math.round(first.labelLeft)).toBe(20)
  })
}
