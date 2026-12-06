import type { CSSProperties } from 'react'
import './charts.css'

export interface ScatterPoint {
  /** The short label next to the dot. An empty string shows no label. */
  label: string
  /** The full name of the point, for the tooltip and the table. */
  name: string
  x: number
  y: number
  /** The side of the dot where the label is. The default is `top`. */
  labelPosition?: 'top' | 'bottom' | 'left' | 'right'
}

export interface ScatterSeries {
  name: string
  points: ScatterPoint[]
}

export interface ScatterAxis {
  label: string
  unit: string
  min: number
  max: number
  ticks: number[]
  /** Use a logarithmic scale. */
  log?: boolean
  /** The number of decimal places of the values. */
  digits?: number
}

export interface ScatterChartProps {
  /** A short description of the chart. */
  title: string
  subtitle?: string
  /** At most three series. More series are not easy to tell apart. */
  series: ScatterSeries[]
  x: ScatterAxis
  y: ScatterAxis
}

function position(axis: ScatterAxis, value: number) {
  if (axis.log) {
    const min = Math.log10(axis.min)
    return ((Math.log10(value) - min) / (Math.log10(axis.max) - min)) * 100
  }
  return ((value - axis.min) / (axis.max - axis.min)) * 100
}

function format(axis: ScatterAxis, value: number) {
  return `${value.toFixed(axis.digits ?? 0)} ${axis.unit}`
}

/**
 * A scatter chart that shows a trade-off between two measures, for example
 * the size and the time of an encoder setting. A table with the same data is
 * below the chart.
 */
export function ScatterChart({ title, subtitle, series, x, y }: ScatterChartProps) {
  return (
    <figure className="af-chart">
      <div className="af-chart__body rp-not-doc">
        <figcaption className="af-chart__title">{title}</figcaption>
        {subtitle && <p className="af-chart__subtitle">{subtitle}</p>}
        <ul className="af-legend" aria-hidden="true">
          {series.map((s, i) => (
            <li key={s.name}>
              <span className={`af-legend__dot af-series-${i + 1}`} />
              {s.name}
            </li>
          ))}
        </ul>
        <div className="af-scatter">
          <div className="af-scatter__y-label">{`${y.label} (${y.unit})`}</div>
          <div className="af-scatter__plot">
            {y.ticks.map((tick) => (
              <div
                key={`y${tick}`}
                className="af-scatter__grid af-scatter__grid--y"
                style={{ bottom: `${position(y, tick)}%` }}
              >
                <span className="af-scatter__tick">{tick}</span>
              </div>
            ))}
            {x.ticks.map((tick) => (
              <div
                key={`x${tick}`}
                className="af-scatter__grid af-scatter__grid--x"
                style={{ left: `${position(x, tick)}%` }}
              >
                <span className="af-scatter__tick">{tick}</span>
              </div>
            ))}
            {series.flatMap((s, i) =>
              s.points.map((point) => {
                const left = position(x, point.x)
                // Keep the tooltip inside the chart near the left and right edges.
                const align = left < 30 ? 'start' : left > 70 ? 'end' : 'center'
                const text = `${s.name}, ${point.name}: ${format(y, point.y)}, ${format(x, point.x)}`
                return (
                  <div
                    key={`${s.name}/${point.name}`}
                    className="af-scatter__point"
                    style={
                      {
                        left: `${left}%`,
                        bottom: `${position(y, point.y)}%`,
                      } as CSSProperties
                    }
                  >
                    <span
                      className={`af-scatter__dot af-series-${i + 1}`}
                      role="img"
                      aria-label={text}
                      tabIndex={0}
                    />
                    {point.label && (
                      <span
                        className={`af-scatter__label af-scatter__label--${point.labelPosition ?? 'top'}`}
                        aria-hidden="true"
                      >
                        {point.label}
                      </span>
                    )}
                    <span
                      className={`af-tooltip af-tooltip--${align}`}
                      aria-hidden="true"
                    >
                      <strong>
                        {format(y, point.y)}, {format(x, point.x)}
                      </strong>
                      <span>
                        {s.name}: {point.name}
                      </span>
                    </span>
                  </div>
                )
              }),
            )}
          </div>
          <div className="af-scatter__x-label">{`${x.label} (${x.unit}${x.log ? ', logarithmic scale' : ''})`}</div>
        </div>
      </div>
      <details className="af-chart__data">
        <summary>Show the data as a table</summary>
        <table>
          <thead>
            <tr>
              <th>Package</th>
              <th>Setting</th>
              <th>{y.label}</th>
              <th>{x.label}</th>
            </tr>
          </thead>
          <tbody>
            {series.flatMap((s) =>
              s.points.map((point) => (
                <tr key={`${s.name}/${point.name}`}>
                  <td>{s.name}</td>
                  <td>{point.name}</td>
                  <td className="af-num">{format(y, point.y)}</td>
                  <td className="af-num">{format(x, point.x)}</td>
                </tr>
              )),
            )}
          </tbody>
        </table>
      </details>
    </figure>
  )
}
