import type { CSSProperties } from 'react'
import './charts.css'

export interface BenchmarkBar {
  /** The package or the setting that the bar measures. */
  label: string
  /** The time. For a range, the lowest value. */
  value: number
  /** The highest value of a range. */
  max?: number
  /** Draw the bar in the accent color. Use it for the anyformat package. */
  highlight?: boolean
  /** The number of decimal places. The default is the value of the chart. */
  digits?: number
}

export interface BenchmarkGroup {
  /** The operation that the bars of the group measure. */
  label: string
  bars: BenchmarkBar[]
}

export interface BenchmarkBarsProps {
  /** A short description of the chart. */
  title: string
  groups: BenchmarkGroup[]
  /** The legend text of the highlighted bars and of the other bars. */
  legend: { highlight: string; other: string }
  /** The number of decimal places of the values. */
  digits?: number
  unit?: string
}

function formatValue(bar: BenchmarkBar, chartDigits: number, unit: string) {
  const digits = bar.digits ?? chartDigits
  const value = bar.value.toFixed(digits)
  if (bar.max === undefined) {
    return `${value} ${unit}`
  }
  return `${value}–${bar.max.toFixed(digits)} ${unit}`
}

/**
 * A horizontal bar chart of benchmark times. Each group has its own scale, so
 * the bars of one operation can be compared, also when the times of the
 * operations are very different. A table with the same data is below the chart.
 */
export function BenchmarkBars({
  title,
  groups,
  legend,
  digits = 1,
  unit = 'ms',
}: BenchmarkBarsProps) {
  return (
    <figure className="af-chart">
      <div className="af-chart__body rp-not-doc">
        <figcaption className="af-chart__title">{title}</figcaption>
        <p className="af-chart__subtitle">
          Shorter is faster. Each operation has its own scale.
        </p>
        <ul className="af-legend" aria-hidden="true">
          <li>
            <span className="af-legend__swatch af-legend__swatch--highlight" />
            {legend.highlight}
          </li>
          <li>
            <span className="af-legend__swatch af-legend__swatch--other" />
            {legend.other}
          </li>
        </ul>
        {groups.map((group) => {
          const scale = Math.max(...group.bars.map((b) => b.max ?? b.value))
          return (
            <div
              key={group.label}
              className="af-bars__group"
              role="group"
              aria-label={group.label}
            >
              <div className="af-bars__group-label">{group.label}</div>
              {group.bars.map((bar) => {
                const text = formatValue(bar, digits, unit)
                const end = bar.max ?? bar.value
                const width = (end / scale) * 100
                const solid = (bar.value / end) * 100
                return (
                  <div
                    key={bar.label}
                    className={`af-bars__row${bar.highlight ? ' af-bars__row--highlight' : ''}`}
                    role="img"
                    aria-label={`${bar.label}: ${text}`}
                    tabIndex={0}
                  >
                    <span className="af-bars__name">{bar.label}</span>
                    <span className="af-bars__track">
                      <span
                        className="af-bars__bar"
                        style={{ '--af-width': width / 100 } as CSSProperties}
                      >
                        <span
                          className="af-bars__solid"
                          style={{ flexBasis: `${solid}%` }}
                        />
                        {bar.max !== undefined && (
                          <span className="af-bars__range" />
                        )}
                      </span>
                      <span className="af-bars__value">{text}</span>
                    </span>
                  </div>
                )
              })}
            </div>
          )
        })}
      </div>
      <details className="af-chart__data">
        <summary>Show the data as a table</summary>
        <table>
          <thead>
            <tr>
              <th>Operation</th>
              <th>Package</th>
              <th>Time</th>
            </tr>
          </thead>
          <tbody>
            {groups.flatMap((group) =>
              group.bars.map((bar) => (
                <tr key={`${group.label}/${bar.label}`}>
                  <td>{group.label}</td>
                  <td>{bar.label}</td>
                  <td className="af-num">{formatValue(bar, digits, unit)}</td>
                </tr>
              )),
            )}
          </tbody>
        </table>
      </details>
    </figure>
  )
}
