import type { XlsxSheet, XlsxValue } from '../index.js'

declare const sheet: XlsxSheet
for (const row of sheet.sparseRows()) {
  // @ts-expect-error A column can be missing from a sparse row.
  const value: XlsxValue = row.values[1]
}
for (const row of sheet.rows()) {
  const value: XlsxValue = row.values[1]
}
