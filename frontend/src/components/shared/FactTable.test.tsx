import '@testing-library/jest-dom/vitest'
import { render, screen } from '@testing-library/react'
import { describe, expect, it } from 'vitest'
import { FactRow, FactTable } from './FactTable'

describe('FactTable', () => {
  it('sets each value under its own name, and a hairline on every cell', () => {
    const { container } = render(
      <FactTable label="December">
        <FactRow id="in" label="In" value="1 000" />
        <FactRow id="out" label="Out" value="600" detail="60 % of what came in" />
      </FactTable>,
    )

    expect(container.querySelector('dl')).toHaveAttribute('aria-label', 'December')
    expect(screen.getAllByRole('term').map((term) => term.textContent)).toEqual(['In', 'Out'])
    expect(screen.getAllByRole('definition').map((value) => value.textContent)).toEqual(['1 000', '60060 % of what came in'])
    for (const cell of container.querySelectorAll('[data-fact]')) {
      expect([...cell.children].map((child) => child.tagName)).toEqual(['DT', 'DD'])
      // Two figures share a line only with a line between them.
      expect(cell).toHaveClass('border-l')
    }
  })

  it('gives a value in words two cells', () => {
    const { container } = render(
      <FactTable>
        <FactRow id="rate" label="Rate" value="3 %" />
        <FactRow id="note" wide label="Note" value="A sentence of the member's own" />
      </FactTable>,
    )

    expect(container.querySelector('[data-fact="rate"]')).not.toHaveClass('col-span-2')
    expect(container.querySelector('[data-fact="note"]')).toHaveClass('col-span-2')
  })

  it('adds columns as it widens, unless it holds a pair', () => {
    const { container, rerender } = render(<FactTable><FactRow label="Rate" value="3 %" /></FactTable>)
    const widens = () => /repeat\(auto-fill/.test(container.querySelector('dl')!.className)
    expect(widens()).toBe(true)

    rerender(<FactTable isPair><FactRow label="Rate" value="3 %" /></FactTable>)
    expect(widens()).toBe(false)
    expect(container.querySelector('dl')).toHaveClass('grid-cols-2')
  })

  it('gives a figure alone in its table the whole line', () => {
    const { container } = render(<FactTable><FactRow label="Capital income expected" value="40" /></FactTable>)
    expect(container.querySelector('dl')).toHaveClass('[&>:only-child]:col-span-full')
  })
})
