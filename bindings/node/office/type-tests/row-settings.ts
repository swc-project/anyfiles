import { streamXlsxRows, streamXlsxRowsSync, streamXlsxEvents } from '../index.js'
const sheet = { name: 'outer', rows: [[1]] }
const settings = { finish: async () => [] }
streamXlsxRowsSync([{ ...sheet, settings: { visibility: 'visible' } }])
streamXlsxRows([{ ...sheet, settings }])
streamXlsxEvents([{ name: 'outer', ...settings }], [])
// @ts-expect-error A synchronous writer cannot await the callback.
streamXlsxRowsSync([{ ...sheet, settings }])
