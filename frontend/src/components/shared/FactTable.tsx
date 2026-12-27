import type { ReactNode } from 'react'
import { InfoTip } from '@astryxdesign/core/InfoTip'
import { Text } from '@astryxdesign/core/Text'
import { cn } from '@/lib/utils'

/**
 * A card's secondary figures: each one a cell, its name above its value, a hairline between two
 * cells.
 *
 * Two layouts came before it. Figures side by side with nothing between them read as one run of
 * unrelated numbers. One figure a line, its name at one edge of the card and its value at the
 * other, sent the eye across a thousand pixels of nothing to pair the two. Here a value sits under
 * its own name, and the hairline says where one figure ends and the next begins.
 *
 * Two columns on a phone or in a narrow panel, then as many as fit, all of one width: the cells of
 * two cards line up, and two figures stay together at the start of a wide card. `isPair` keeps the
 * two columns at every width: for a card of half a page with never more than two figures, whose
 * names wrapped in a third of it beside an empty column. A figure alone in its table, or last and
 * alone on its line in two columns, takes the whole line: its name wrapped beside an empty cell.
 */
export function FactTable({
  children,
  className,
  label,
  isPair = false,
}: {
  children: ReactNode
  className?: string
  label?: string
  isPair?: boolean
}) {
  return (
    // Every cell draws the hairline at its start. The grid is shifted by that hairline and its
    // padding, so a first column's text sits on the card's edge and its hairline falls outside
    // this box, which clips it. The 4px left around keep the focus ring of a link or an info icon.
    <div className={cn('@container [clip-path:inset(-4px)]', className)}>
      <dl
        aria-label={label}
        className={cn(
          '-ml-[calc(1.25rem+1px)] grid grid-cols-2 gap-y-5',
          !isPair && '@min-[22rem]:grid-cols-[repeat(auto-fill,minmax(11rem,1fr))]',
          '[&>:only-child]:col-span-full',
          // Under 31.6rem the grid has two columns: a third takes 33rem, less the shift above. A wide
          // cell takes a line of its own, so the count of cells no longer tells which one is alone.
          '@max-[31.6rem]:[&:not(:has(>.col-span-2))>:last-child:nth-child(odd)]:col-span-2',
        )}
      >
        {children}
      </dl>
    </div>
  )
}

interface FactRowProps {
  label: ReactNode
  help?: { label: string; content: string }
  /** Already formatted. An amount reads in ink, semibold, in tabular figures. */
  value: ReactNode
  /** A short note on the value, under it: what share of the value a debt is. */
  detail?: ReactNode
  /** A value in words (an address, a note, an account's name): two cells wide. */
  wide?: boolean
  /** Stable id for tests and styles, as `data-fact`. */
  id?: string
}

export function FactRow({ label, help, value, detail, wide = false, id }: FactRowProps) {
  return (
    // The name and the value share the grid's own rows: beside a name that wraps, the values of a
    // line of cells still stand level.
    <div
      className={cn(
        'row-span-2 grid min-w-0 grid-rows-subgrid gap-y-1 border-l border-border pr-2 pl-5',
        wide && 'col-span-2',
      )}
      data-fact={id}
    >
      <dt className="flex min-w-0 items-center gap-1.5 self-end">
        <Text type="label" color="secondary">{label}</Text>
        {help && <InfoTip label={help.label} content={help.content} />}
      </dt>
      <dd className="flex min-w-0 flex-col items-start gap-0.5 break-words">
        <Text weight="semibold" hasTabularNumbers>{value}</Text>
        {detail && <Text type="supporting" color="secondary">{detail}</Text>}
      </dd>
    </div>
  )
}
