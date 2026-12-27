/**
 * Solid, theme-stable colours for a breakdown's proportional bars and stacked bands.
 *
 * Shared by the charts that tell slices apart by colour (a holding's sectors, the projection's
 * allocation): two palettes would read as two unrelated charts of the same thing.
 *
 * CSS values rather than Tailwind classes, because Recharts paints through `fill` and the
 * bars through `backgroundColor`; a class name is useless to both. The values are indirections
 * to `--slice-N` in `index.css`, so there is still exactly one definition per colour.
 */
export const SLICE_PALETTE = [
  'var(--slice-1)',
  'var(--slice-2)',
  'var(--slice-3)',
  'var(--slice-4)',
  'var(--slice-5)',
  'var(--slice-6)',
  'var(--slice-7)',
  'var(--slice-8)',
  'var(--slice-9)',
  'var(--slice-10)',
] as const

/**
 * The colour of the slice at `index` in a list ordered largest first. The palette is a ramp, not
 * a set of hues, so it is never cycled: an eleventh slice would come back to the deepest green
 * and read as the largest. Past the tenth, every slice takes the palest step.
 */
export function sliceColor(index: number): string {
  return SLICE_PALETTE[Math.min(Math.max(index, 0), SLICE_PALETTE.length - 1)]
}

/** The remainder a top-N breakdown does not name. */
export const OTHERS_SLICE_COLOR = 'color-mix(in oklab, var(--color-muted-foreground) 30%, transparent)'
