'use strict'

const workbook = require('./xlsx-workbook.js')
const stream = require('./xlsx-stream.js')

module.exports = {
  XlsxWorkbook: workbook.XlsxWorkbook,
  readXlsx: workbook.readXlsx,
  readXlsxSync: workbook.readXlsxSync,
  writeXlsx: workbook.writeXlsx,
  writeXlsxSync: workbook.writeXlsxSync,
  writeXlsxFile: workbook.writeXlsxFile,
  writeXlsxFileSync: workbook.writeXlsxFileSync,
  writeXlsxStream: workbook.writeXlsxStream,
  inspectXlsx: workbook.inspectXlsx,
  inspectXlsxSync: workbook.inspectXlsxSync,
  scanXlsxSharedStrings: stream.scanXlsxSharedStrings,
  scanXlsxSharedStringsSync: stream.scanXlsxSharedStringsSync,
  scanXlsxRows: stream.scanXlsxRows,
  scanXlsxRowsSync: stream.scanXlsxRowsSync,
  scanXlsxSheets: stream.scanXlsxSheets,
  scanXlsxSheetsSync: stream.scanXlsxSheetsSync,
  streamXlsxRows: stream.streamXlsxRows,
  streamXlsxRowsSync: stream.streamXlsxRowsSync,
  streamXlsxEvents: stream.streamXlsxEvents,
  streamXlsxEventsSync: stream.streamXlsxEventsSync,
}
