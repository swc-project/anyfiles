// The public type definitions of @swc/anyfiles-office. See index.js.

import type { Buffer } from 'node:buffer'
import type { ReadableStream } from 'node:stream/web'

import type { DetectedFormat } from './binding.js'

export { detectPrefixLenSync, detectSync, supportedFormats } from './binding.js'
export type { DetectedFormat } from './binding.js'

/**
 * Identifies the office document format of `data`. Copies the prefix for the thread
 * pool. When a ZIP data descriptor stops prefix detection, copies the whole
 * input, so that the thread pool can check the central directory.
 *
 * Returns `null` when the format is not recognized.
 */
export declare function detect(data: Uint8Array): Promise<DetectedFormat | null>

/**
 * Identifies the office document format of the file at `path` on the thread pool. Reads the prefix and may check
 * the ZIP central directory.
 *
 * Returns `null` when the format is not recognized. Rejects with an `Error`
 * whose `code` is the errno name, for example `ENOENT`, when the file cannot
 * be read.
 */
export declare function detectFile(path: string | URL): Promise<DetectedFormat | null>

/**
 * Identifies the office document format of the file at `path`. Reads the prefix and may check
 * the ZIP central directory.
 *
 * Returns `null` when the format is not recognized.
 */
export declare function detectFileSync(path: string | URL): DetectedFormat | null

/** The result of `detectStream`. */
export interface DetectStreamResult {
  /** True when detection read the entire input. */
  complete: boolean
  /** The format, or `null` when the format is not recognized. */
  result: DetectedFormat | null
  /** A stream that gives all of the bytes of the input. */
  stream: ReadableStream<Uint8Array>
}

/**
 * Identifies the office document format of a stream. Reads chunks until it has the
 * bytes that `detectPrefixLenSync` asks for or the input ends.
 * Complete mode buffers the entire input up to `maxInputBytes`.
 *
 * The returned `stream` gives all of the bytes of the input, including the
 * bytes that the function read. Use it in place of the input stream.
 */
export declare function detectStream(
  stream: ReadableStream<Uint8Array> | AsyncIterable<Uint8Array>,
  options?: import('@swc/anyfiles-utils').StreamDetectionOptions | null,
): Promise<DetectStreamResult>

export type XlsxPath = string | URL
/** Async reads snapshot the supplied bytes before the call returns. */
export type XlsxSource = ArrayBufferLike | ArrayBufferView | XlsxPath
export type XlsxStream = AsyncIterable<Uint8Array> | ReadableStream<Uint8Array>
/**
 * Each limit must be a non-negative integer below 2 ** 64. A function that
 * reads the input rejects any other value, for example `Infinity` or `NaN`,
 * before it reads the source.
 */
export interface XlsxLimits { maxInputBytes?: number; maxExpandedBytes?: number; maxCells?: number }
/** Open an editable workbook. Stream input can spool to disk. */
export declare function readXlsx(source: XlsxSource | Blob | XlsxStream, options?: XlsxReadOptions): Promise<XlsxWorkbook>
/** Open an editable workbook on the caller thread. */
export declare function readXlsxSync(source: XlsxSource, options?: XlsxReadOptions): XlsxWorkbook
/** Serialize an independent snapshot of the workbook. */
export declare function writeXlsx(book: XlsxWorkbook, options?: XlsxWriteOptions): Promise<Buffer>
/** Serialize to owned bytes on the caller thread. */
export declare function writeXlsxSync(book: XlsxWorkbook, options?: XlsxWriteOptions): Buffer
/** Publish a complete XLSX to a path. */
export declare function writeXlsxFile(path: XlsxPath, book: XlsxWorkbook, options?: XlsxWriteOptions): Promise<void>
/** Publish a complete XLSX on the caller thread. */
export declare function writeXlsxFileSync(path: XlsxPath, book: XlsxWorkbook, options?: XlsxWriteOptions): void
/** Stream a snapshot as ZIP chunks with backpressure. */
export declare function writeXlsxStream(book: XlsxWorkbook, options?: XlsxWriteOptions): Promise<ReadableStream<Uint8Array>>
export type XlsxScalar = null | string | boolean | number | Date | XlsxTemporal | XlsxError | XlsxNumberToken
/** A timezone-free Excel date/time serial, including serial 60. */
export interface XlsxTemporal { serial: number; kind: 'date' | 'datetime' | 'time' | 'duration' }
export interface XlsxError { error: string }
export interface XlsxFormula { formula: string; cached?: XlsxScalar; range?: string; kind?: 'normal' | 'array' | 'dynamic' }
export interface XlsxSharedStringEntry { index: number; text: string; runs?: readonly XlsxRun[] }
export declare function scanXlsxSharedStrings(source: XlsxSource | Blob | XlsxStream, options?: {limits?: XlsxLimits; spool?: 'auto'|'memory'|'disk'}): Promise<AsyncIterableIterator<XlsxSharedStringEntry>>
export declare function scanXlsxSharedStringsSync(source: XlsxSource, options?: {limits?: XlsxLimits}): IterableIterator<XlsxSharedStringEntry>
export interface XlsxRun { text: string; font?: XlsxFont }
export type XlsxValue = XlsxScalar | XlsxFormula | { richText: XlsxRun[] }
export interface XlsxFont {
  shadow?: boolean

  outline?: boolean

  charset?: number

  family?: number

  scheme?: 'major' | 'minor' | 'none'

  underlineStyle?: string
  script?: string
   name?: string; size?: number; bold?: boolean; italic?: boolean; underline?: boolean; color?: string; strike?: boolean }
export interface XlsxBorder { style: string; color?: string }
export interface XlsxStyle {
  quotePrefix?: boolean

  fillPattern?: XlsxFill
  numberFormatId?: number
  diagonalUp?: boolean
  diagonalDown?: boolean
  shrinkToFit?: boolean
  readingOrder?: number
  checkbox?: boolean
  
  numberFormat?: string; font?: XlsxFont; fill?: string
  borders?: Partial<Record<'top'|'bottom'|'left'|'right'|'diagonal', XlsxBorder>>
  horizontal?: string; vertical?: string; wrap?: boolean; rotation?: number; indent?: number
  locked?: boolean; hidden?: boolean
}
export interface XlsxAxisLayout {
  pixels?: number
  collapsed?: boolean
   size?: number; hidden?: boolean; outlineLevel?: number; style?: XlsxStyle }
export interface XlsxSeries {
  categoryCache?: readonly (string | null)[] | readonly (number | null)[]
  valueCache?: readonly (number | null)[]
  nameRef?: XlsxPointLabel
  points?:readonly XlsxSeriesPoint[]

  errorBars?: XlsxErrorBars[]

  marker?: XlsxChartMarker

  labels?: XlsxLabel
  trendline?: XlsxTrendline
   name?: string; categories?: string; values: string; xValues?: string; bubbleSizes?: string; axis?: 'primary'|'secondary'; type?: string; color?: string }
export interface XlsxChart {
  wireframe?: boolean
  styleIndex?: number
  titleRef?: XlsxPointLabel
  xTitleRef?: XlsxPointLabel
  yTitleRef?: XlsxPointLabel
  dataTable?: {horizontal?:boolean; vertical?:boolean; outline?:boolean; legendKeys?:boolean}

  showHiddenData?: boolean

  displayBlanks?: 'gap' | 'zero' | 'span'

  holeSize?: number

  xAxis?: XlsxChartAxis
  yAxis?: XlsxChartAxis
  secondaryXAxis?: XlsxChartAxis
  secondaryYAxis?: XlsxChartAxis
   kind: 'chart'; name: string; anchor: string | XlsxAnchor; type: string; series: XlsxSeries[]; title?: string; legend?: string; xTitle?: string; yTitle?: string; grouping?: string }
export interface XlsxTableColumn {
  bodyStyle?: XlsxStyle

  totalCached?: XlsxScalar

  filterButton?: boolean
  totalFormula?: string
   name: string; formula?: string; totalFunction?: string; totalLabel?: string }
export interface XlsxTable {
  firstColumn?: boolean
  lastColumn?: boolean
  rowBands?: boolean
  columnBands?: boolean
  filterSettings?: XlsxFilter
   kind: 'table'; name: string; range: string; columns: XlsxTableColumn[]; style?: string; totals?: boolean; header?: boolean; filter?: boolean; stripes?: boolean }
export interface XlsxImage {
  title?: string
  link?: XlsxLink
  placement?: string
  decorative?: boolean
  fallbackPng?: Uint8Array
   kind: 'image'; name: string; anchor: string | XlsxAnchor; data: Uint8Array; mediaType: string; alt?: string }
export interface XlsxRule {
  promptTitle?: string
  prompt?: string
  errorTitle?: string
  errorText?: string
  showPrompt?: boolean
  showError?: boolean
  showDropdown?: boolean
  errorStyle?: string
  priority?: number
  stopIfTrue?: boolean
  condition?: XlsxCondition
   kind: 'validation'|'conditionalFormat'; name: string; range: string; type: string; operator?: string; formulas?: string[]; style?: XlsxStyle; allowBlank?: boolean; message?: string }
export type XlsxObject = XlsxTable | XlsxChart | XlsxImage | XlsxRule | (XlsxTextBox & {kind:'textBox'}) | (XlsxSparkline & {kind:'sparkline'})
/** Optional report settings. Unspecified fields retain the current value. */
export interface XlsxLayout {
  defaultRowsHidden?: boolean
  draftQuality?: boolean
  horizontalDpi?: number
  verticalDpi?: number
  printErrors?: "displayed" | "blank" | "dash" | "NA"
  printAreas?:readonly string[]
  printAreaEncoding?:"union"|"exceljs"
  columnBreakSpans?: XlsxPageBreak[]

  rowBreakSpans?: XlsxPageBreak[]

  headersImages?: XlsxHeaderImage[]

  cellComments?: 'none' | 'atEnd' | 'asDisplayed'

  blackAndWhite?: boolean

  printHeadings?: boolean

  firstPageNumber?: number

  pageOrder?: 'downThenOver' | 'overThenDown'

  filter?: XlsxFilter
  protection?: XlsxProtection | null
  view?: XlsxView
  tabColor?: string
  defaultRowHeight?: number
  defaultColumnWidth?: number
  summaryBelow?: boolean
  summaryRight?: boolean
  printGridLines?: boolean
  margins?: XlsxMargins
  headers?: XlsxHeaders
  centerHorizontal?: boolean
  centerVertical?: boolean
  rowBreaks?: Array<number>
  columnBreaks?: Array<number>
  scale?: number
  defaultDateFormat?: string
  ignoredErrors?: Array<XlsxIgnoredError>
   freezeRows?: number; freezeColumns?: number; autoFilter?: string | null; orientation?: 'portrait'|'landscape'; paperSize?: number; printArea?: string | null; repeatRows?: string | null; repeatColumns?: string | null; gridLines?: boolean; fitWidth?: number; fitHeight?: number }
export interface XlsxRowOptions { range?: string; formulas?: 'formula'|'cached'; emptyRows?: boolean; projection?: XlsxProjection }
export interface XlsxScannedRowLayout extends XlsxAxisLayout { hidden: boolean }
export interface XlsxRow {
  layout?: XlsxScannedRowLayout
  dateSystem: "1900"|"1904"
  cells?: Array<XlsxStoredCell>
   index: number; values: XlsxValue[] }
/** A row with holes for columns that have no stored value. */
export interface XlsxSparseRow {
  index: number
  dateSystem: '1900' | '1904'
  values: Array<XlsxValue | undefined>
}
export interface XlsxLink {
  location?: string
   target?: string; tooltip?: string }
export interface XlsxNote {
  entries?: XlsxNoteEntry[]

  runs?: Array<XlsxRun>
  visible?: boolean
  box?: XlsxNoteBox
   author: string; text: string }
/** Ordered worksheet handles and workbook-scoped defined names. */
export declare class XlsxWorkbook {
  readonly indexedColors: readonly string[]
  readonly customNumberFormats: ReadonlyMap<number, string>
  xml(part?: string): XlsxXml
  readonly calculationChain: readonly XlsxChainEntry[]
  readonly tabs: readonly XlsxTab[]
  activeTab: string
  view: XlsxBookView
  properties: XlsxCoreProperties
  extendedProperties:XlsxExtendedProperties
  protection:XlsxWorkbookProtection|null
  selectedTabs:readonly string[]
  applyTheme(preset:"office2023"):void
  customProperties: Record<string,string|number|boolean|Date|XlsxPropertyNumber|XlsxLinkedProperty>
  privacy: boolean
  calculation: XlsxCalculation
  theme: Uint8Array | null
  defaultStyle: XlsxStyle
  namedStyles: Record<string,XlsxStyle>
  sheetById(id:number): XlsxSheet
  copySheet(source:XlsxSheet, newName:string): XlsxSheet
  addChartSheet(name:string, chart:XlsxChart): XlsxChartSheet
  chartSheet(name:string): XlsxChartSheet
  readonly definedNames: readonly XlsxDefinedName[]
  putName(definition:XlsxDefinedName):void
  deleteName(name:string,sheet?:string):void
  namesAt(sheet:string,address:XlsxAddress):XlsxDefinedName[]
  constructor()
  readonly sheets: readonly XlsxSheet[]
  /** Edits may invalidate cached formulas. False does not prove a cache is current. */
  readonly hasContentEdits: boolean
  dateSystem: '1900' | '1904'
  sheet(key: string | number, options?: {exactName?:boolean}): XlsxSheet
  addSheet(name: string, options?: {collision?:'error'|'number'|'appendNumber'}): XlsxSheet
  removeSheet(name: string): void
  moveSheet(name: string, index: number): void
  readonly names: Readonly<Record<string,string>>
  defineName(name: string, formula: string | null): void
}
/** A live worksheet. A1 references have no sheet prefix. */
export interface XlsxSheet {
  xml(kind?: string, key?: string): XlsxXml
  readonly id:number
  declaredRange:string|null
  master(address:XlsxAddress):string
  storedCell(address:XlsxAddress):XlsxStoredCell|null
  formulaReferences(address:XlsxAddress):readonly string[]
  cells(range?:string):IterableIterator<XlsxStoredCell>
  setStoredCell(address:XlsxAddress, cell:XlsxCellWrite|null):void
  setFormulaGroup(group:XlsxFormulaGroup):void
  scalarMatrix(options?:XlsxScalarOptions):Array<Array<string|number|boolean|Date|null>>
  sparseRows(options?: XlsxRowOptions): IterableIterator<XlsxSparseRow>
  formulaList(range?:string, options?:{constants?:boolean; temporals?:"serial"|"display"}):string[]
  spliceCells(start:XlsxAddress,deleteCount:number,values:readonly XlsxInputCell[],options?:{references?:"update"|"literal"}):void
  matrix(options?:XlsxProjection):XlsxValue[][]
  records(options?:XlsxRecordOptions):IterableIterator<XlsxRecord>
  writeRecords<T>(records:Iterable<T>, options?:XlsxRecordWrite<T>):string[]
  appendRows(rows:Iterable<XlsxInputRow>, options?:XlsxCoercion):void
  splice(axis:'row'|'column', first:number, deleteCount:number, insertCount:number,options?:{inherit?:"before"|"after"|"none"; references?:"update"|"literal"}):void
  moveRange(source:string, target:XlsxAddress, options?:{formulas?:"literal"|"translate"; externalReferences?:"literal"|"update"}):void
  copyRange(source:string, target:XlsxAddress, options?:{formulas?:'translate'|'literal'}):void
  replaceRows(rows:Iterable<XlsxInputRow>):void
  editTable(name:string, axis:'row'|'column', edit:XlsxTableEdit):void
  setStyleName(range:string,name:string):void
  autofit(first:number,last:number,maxPixels?:number):void
  putImage(image:Omit<XlsxImage,'data'> & {data:XlsxSource|Blob|XlsxStream}):Promise<void>
  name: string; visibility: 'visible'|'hidden'|'veryHidden'
  readonly usedRange: string | null
  get(address: XlsxAddress, projection?: XlsxProjection): XlsxValue
  set(address: XlsxAddress, value: XlsxValue): void
  rows(options?: XlsxRowOptions): IterableIterator<XlsxRow>
  writeRows(start: XlsxAddress, rows: Iterable<XlsxInputRow>, options?: XlsxCoercion): void
  getStyle(address: string): XlsxStyle
  setStyle(range: string, patch: XlsxStyle): void
  readonly merges: readonly string[]
  merge(range: string, options?: {covered?:'reject'|'discard'|'preserve'}): void
  unmerge(range: string): void
  axis(axis: 'row'|'column', index: number): XlsxAxisLayout
  setAxis(axis: 'row'|'column', first: number, last: number, patch: XlsxAxisLayout): void
  readonly layout: XlsxLayout
  setLayout(patch: XlsxLayout): void
  getLink(address: string): XlsxLink | null
  setLink(address: string, link: XlsxLink | null): void
  getNote(address: string): XlsxNote | null
  setNote(address: string, note: XlsxNote | null): void
  readonly objects: readonly XlsxObject[]
  putObject(object: XlsxObject): void
  removeObject(kind: XlsxObject['kind'], name: string): void
}
/** Pull one worksheet incrementally. The default is the first worksheet. */
export declare function scanXlsxRows(source: XlsxSource | Blob | XlsxStream, options?: XlsxScanOptions): Promise<AsyncIterableIterator<XlsxRow>>
/** Read rows incrementally from bytes or a path. */
export declare function scanXlsxRowsSync(source: XlsxSource, options?: XlsxScanOptions): IterableIterator<XlsxRow>
export interface XlsxStreamChartSheet {kind:"chartSheet"; name:string; chart:XlsxChart; visibility?:"visible"|"hidden"|"veryHidden"}
type SheetFinish = readonly XlsxRule[] | XlsxSheetEnd
export type XlsxAsyncStreamSheet = Omit<XlsxStreamSheet, 'finish'> & {
  finish?: (lastRow: number) => SheetFinish | PromiseLike<SheetFinish>
}
/** If present, the nested name must match the data sheet name. */
export type XlsxRowSettings = Omit<XlsxStreamSheet, 'name'> & { name?: string }
export interface XlsxDataSheet {
  settings?: Omit<XlsxAsyncStreamSheet, 'name'> & { name?: string }
   name: string; rows: Iterable<XlsxInputRow> | AsyncIterable<XlsxInputRow> }
/** Produce XLSX bytes incrementally from ordered row sources. */
export declare function streamXlsxRows(sheets: Iterable<XlsxDataSheet | XlsxStreamChartSheet>, options?: XlsxWriteOptions): Promise<ReadableStream<Uint8Array>>
/** Produce ZIP chunks lazily on the caller thread. */
export declare function streamXlsxRowsSync(sheets: Iterable<{name: string; rows: Iterable<XlsxInputRow>; settings?: XlsxRowSettings} | XlsxStreamChartSheet>, options?: XlsxWriteOptions): IterableIterator<Uint8Array>
export interface XlsxMarker {
  fractionMetric?: "cell"|"exceljs"

  fractionY?: number

  fractionX?: number

  cell?: string
  x?: number
  y?: number
}
export interface XlsxAnchor {
  from?: XlsxMarker
  to?: XlsxMarker
  x?: number
  y?: number
  width?: number
  height?: number
  positioning?: string
}
export interface XlsxFill {
  type?: string
  pattern?: string
  foreground?: string
  background?: string
  gradient?: string
  degree?: number
  left?: number
  top?: number
  right?: number
  bottom?: number
  stops?: Array<XlsxStop>
}
export interface XlsxStop {
  position: number
  color: string
}
export interface XlsxThreshold {
  type: string
  value?: string | number
  color?: string
}
export interface XlsxCondition {
  axisPosition?: 'automatic' | 'middle' | 'none'

  borderColor?: string

  barBorder?: boolean

  direction?: 'context' | 'leftToRight' | 'rightToLeft'

  thresholds?: Array<XlsxThreshold>
  colors?: Array<string>
  iconSet?: string
  reverse?: boolean
  iconsOnly?: boolean
  showValue?: boolean
  barColor?: string
  negativeColor?: string
  axisColor?: string
  gradient?: boolean
  minLength?: number
  maxLength?: number
  rank?: number
  percent?: boolean
  bottom?: boolean
  text?: string
  timePeriod?: string
  aboveAverage?: boolean
  equalAverage?: boolean
  stdDev?: number
}
export interface XlsxFilterColumn {
  dateGroups?: XlsxDateGroup[]

  column?: number
  type?: string
  values?: Array<string>
  operator?: string
  value?: string | number
  secondOperator?: string
  secondValue?: string | number
  join?: string
  blank?: boolean
  top?: boolean
  percent?: boolean
  iconSet?: string
  iconId?: number
}
export interface XlsxSortKey {
  column?: number
  descending?: boolean
}
export interface XlsxFilter {
  range: string
  columns?: Array<XlsxFilterColumn>
  sort?: Array<XlsxSortKey>
}
export interface XlsxProtection {
  spinCount?: number

  password?: string
  allowed?: Array<string>
  editableRanges?: Array<XlsxEditableRange>
}
export interface XlsxEditableRange {
  name: string
  range: string
  password?: string
}
export interface XlsxMargins {
  left?: number
  right?: number
  top?: number
  bottom?: number
  header?: number
  footer?: number
}
export interface XlsxHeaders {
  oddHeader?: string
  evenHeader?: string
  firstHeader?: string
  oddFooter?: string
  evenFooter?: string
  firstFooter?: string
  differentFirst?: boolean
  differentOddEven?: boolean
}
export interface XlsxView {
  showZeros?: boolean

  showRuler?: boolean

  showHeadings?: boolean

  mode?: 'normal' | 'pageBreakPreview' | 'pageLayout'

  activeCell?: string
  selection?: string
  topLeft?: string
  paneTopLeft?: string
  splitX?: number
  splitY?: number
  zoom?: number
  normalZoom?: number
  rightToLeft?: boolean
  state?: string
  activePane?: string
}
export interface XlsxBookView {
  x?: number
  y?: number
  width?: number
  height?: number
  firstTab?: number
  visibility?: string
}
export interface XlsxCalculation {
  iterateDelta?: number

  iterateCount?: number

  iterate?: boolean

  mode?: string
  fullCalcOnLoad?: boolean
  forceFullCalc?: boolean
}
export interface XlsxCoreProperties {
  title?: string
  subject?: string
  creator?: string
  lastModifiedBy?: string
  description?: string
  keywords?: string
  category?: string
  status?: string
  identifier?: string
  language?: string
  revision?: string
  version?: string
  created?: Date
  modified?: Date
  lastPrinted?: Date
  company?: string
  manager?: string
}
export interface XlsxChartAxis {
  type?: "category"|"date"|"value"|"series"
  baseTimeUnit?: "days"|"months"|"years"
  majorTimeUnit?: "days"|"months"|"years"
  minorTimeUnit?: "days"|"months"|"years"
  min?: number
  max?: number
  majorUnit?: number
  minorUnit?: number
  logBase?: number
  reverse?: boolean
  title?: string
  numberFormat?: string
}
export interface XlsxTrendline {
  type?: string
  order?: number
  period?: number
}
export interface XlsxLabel {
  value?: boolean
  category?: boolean
  series?: boolean
  percentage?: boolean
  position?: string
  numberFormat?: string
}
export interface XlsxWriteOptions {
  spoolDirectory?: XlsxPath
  sheetRanges?:Readonly<Record<string,string>>
  externalLinks?: "preserve"|"remove"
  formulas?: "preserve"|"cachedValues"
  activeTab?: string
  selectedTabs?: readonly string[]
  definedNames?: readonly XlsxDefinedName[]
  customProperties?: Record<string,string|number|boolean|Date|XlsxPropertyNumber|XlsxLinkedProperty>
  calculation?: XlsxCalculation
  view?: XlsxBookView
  protection?: XlsxWorkbookProtection | null
  extendedProperties?: XlsxExtendedProperties
  privacy?: boolean
  theme?: Uint8Array
  defaultStyle?: XlsxStyle
  namedStyles?: Record<string,XlsxStyle>
  properties?: XlsxCoreProperties

  dateSystem?: "1900"|"1904"
  coercion?: XlsxCoercion

  strings?: 'inline'|'shared'
  compression?: number
  dateStorage?: 'serial'|'iso'
  zip64?: 'auto'|'always'|'never'
  spool?: 'auto'|'memory'|'disk'
}
export interface XlsxProjection {
  leapDay1900?: "convert" | "number" | "temporalNumber"
  invalidDates?: "raise"|"error"|"serial"|"invalidDate"
  dateFields?: "utc"|"local"

  width?: "ragged"|"declared"

  durations?: 'serial' | 'nativeDate'

  isoTimeAnchor?: 'workbook' | '1899-12-31'

  dateEpoch?: 'excel' | 'linear1900'

  precision?: 'millisecond' | 'microsecond' | 'jsMillisecond' | 'sheetjsMillisecond'

  dates?: 'serial'|'native'|'number'
  dateFormat?: string
  numbers?: 'native'|'text'|'token'
  text?: "preserve"|"trim"
  richText?: 'runs'|'text'
  errors?: 'preserve'|'null'
  blanks?: 'preserve'|'null'
  visibleOnly?: boolean
  displayFormat?: 'excel'|'numeric'
  formulas?: 'formula'|'cached'
  range?: string
  emptyRows?: boolean
}
export interface XlsxRecordOptions {
  valuePolicy?: "native"|"sheetjs"
  fallback?: XlsxScalar

  headerMode?: 'disambiguate' | 'sheetjs' | 'letters'

  headerRow?: number
  headers?: Array<string>
  aliases?: Record<string,string>
  missing?: "omit"|"null"
  blanks?: "omit"|"null"
  duplicateHeaders?: string
  rowNumbers?: boolean
  projection?: XlsxProjection
  range?: string
  visibleOnly?: boolean
}
export interface XlsxCoercion {
  legacyArrayFormulas?: boolean
  dynamicFunctions?: "preserve"|"detect"
  futureFunctions?: "preserve"|"expand"
  dateFields?: "utc"|"local"

  appendAfter?: 'value' | 'stored' | 'declared'

  hyperlinkStyle?: boolean

  formulaCache?: XlsxScalar

  xmlCharacters?: 'preserve' | 'strip' | 'stripDiscouraged'

  nulls?: 'skip' | 'clear' | 'error' | 'stub'

  oneBasedRows?: boolean

  emptyString?: string
  stringsToNumbers?: boolean
  stringsToFormulas?: boolean
  stringsToUrls?: boolean
  nonFinite?: "reject"|"error"|"nativeError"
  largeIntegers?: string
  timezone?: string
  longText?: "reject"|"truncate"|"truncateUtf16"
  dateFormat?: string
}
export interface XlsxDefinedName {
  hidden?: boolean
  name: string
  formula: string
  comment?: string
  sheet?: string
}
export interface XlsxIgnoredError {
  range: string
  types: Array<string>
}
export interface XlsxFormulaGroup {
  master: string
  range: string
  kind: string
  formula?: string
  input1?: string
  input2?: string
  rowInput?: boolean
  twoDimensional?: boolean
  deleted1?: boolean
  deleted2?: boolean
}
export interface XlsxStoredCell {
  readonly sharedStringIndex?: number
  styleName?: string

  address: string
  index: number
  column: number
  value: XlsxValue
  formulaGroup?: XlsxFormulaGroup
  style?: XlsxStyle
  link?: XlsxLink
  note?: XlsxNote
}
export interface XlsxCellWrite {
  spanBorders?: "anchor"|"copy"
  height?:number

  rowSpan?:number
  columnSpan?:number

  value?: XlsxValue
  style?: XlsxStyle
  styleName?: string
  link?: XlsxLink
  note?: XlsxNote
  skip?: boolean
}
export interface XlsxRowWrite {
  values: Array<XlsxInputCell>
  index?: number
  layout?: XlsxAxisLayout
}
export interface XlsxNoteBox {
  anchor?: XlsxAnchor
  width?: number
  height?: number
  margins?: XlsxMargins
  locked?: boolean
  lockText?: boolean
  positioning?: string
}
export interface XlsxTab {
  visibility: "visible"|"hidden"|"veryHidden"

  id: number
  name: string
  kind: string
}
export interface XlsxPoint {
  row?: number
  column?: number
}
export interface XlsxStreamSheet {
  formulaGroups?:readonly XlsxFormulaGroup[]
  visibility?: "visible"|"hidden"|"veryHidden"
  objects?:readonly XlsxObject[]

  finish?: (lastRow:number) => readonly XlsxRule[] | XlsxSheetEnd

  rules?: XlsxRule[]

  name: string
  layout?: XlsxLayout
  merges?: Array<string>
  columns?: Array<XlsxColumnSpan>
  styles?: Record<string,XlsxStyle>
}
export interface XlsxColumnSpan {
  first: number
  last: number
  layout: XlsxAxisLayout
}
export interface XlsxScanOptions {
  spool?: 'auto'|'memory'|'disk'
  active?: boolean

  sheet?: string | number
  exactName?: boolean
  range?: string
  formulas?: 'formula'|'cached'
  emptyRows?: boolean
  projection?: XlsxProjection
  metadata?: boolean
  limits?: XlsxLimits
}
export interface XlsxTableEdit {
  append?: boolean

  index?: number
  deleteCount?: number
  rows?: Array<XlsxInputRow>
  columns?: Array<XlsxTableColumn>
}
export interface XlsxTextBox {
  textRef?: string
  link?: XlsxLink
  kind: "textBox"
  name: string
  anchor: string | XlsxAnchor
  text: string
  runs?: Array<XlsxRun>
  style?: XlsxStyle
}
export interface XlsxSparkline {
  negativeColor?: string

  highlightNegative?: boolean

  kind: "sparkline"
  name: string
  range?: string
  targets: Array<string>
  sources: Array<string>
  type?: string
  color?: string
}
export interface XlsxChartCache {
  name: string
  categories?: Array<XlsxScalar>
  values?: Array<XlsxScalar>
  xValues?: Array<XlsxScalar>
}
export interface XlsxReadOptions {
  limits?: XlsxLimits
  opaque?: Array<string>
  spool?: 'auto'|'memory'|'disk'
}
export type XlsxAddress = string | readonly [number, number]
export type XlsxInputCell = XlsxValue | XlsxCellWrite | undefined
export type XlsxInputRow = readonly XlsxInputCell[] | XlsxRowWrite
export interface XlsxColumn<T> {key: string; header?: string | XlsxCellWrite; width?: number; cell?: (record:T,index:number)=>XlsxInputCell}
export interface XlsxRecord {index: number; values: Record<string,XlsxValue>}
export interface XlsxRecordWrite<T> {keys?:readonly string[]; start?: XlsxAddress; columns?: readonly XlsxColumn<T>[]; header?: boolean; coercion?: XlsxCoercion}
export interface XlsxChartSheet {readonly id:number; name:string; chart:XlsxChart; readonly cache:readonly XlsxChartCache[]}
export interface XlsxScannedSheet {mergeRanges():AsyncIterableIterator<string>; readonly declaredRange:string|null; tab:XlsxTab; dateSystem:'1900'|'1904'; rows:AsyncIterableIterator<XlsxRow>; records(options?: XlsxRecordOptions):AsyncIterableIterator<XlsxRecord>}
export interface XlsxScannedSheetSync {mergeRanges():IterableIterator<string>; readonly declaredRange:string|null; tab:XlsxTab; dateSystem:'1900'|'1904'; rows:IterableIterator<XlsxRow>; records(options?: XlsxRecordOptions):IterableIterator<XlsxRecord>}
/** Inspect tab metadata without decoding sheet cells. */
export declare function inspectXlsx(source:XlsxSource|Blob|XlsxStream, options?:XlsxReadOptions):Promise<XlsxInfo>
export declare function inspectXlsxSync(source:XlsxSource, options?:XlsxReadOptions):XlsxInfo
/** Enumerate worksheets and pull annotated rows or records from each. */
export declare function scanXlsxSheets(source:XlsxSource|Blob|XlsxStream, options?:XlsxScanOptions):Promise<AsyncIterableIterator<XlsxScannedSheet>>
export declare function scanXlsxSheetsSync(source:XlsxSource, options?:XlsxScanOptions):IterableIterator<XlsxScannedSheetSync>
export interface XlsxDeclareSheet {declare:XlsxStreamSheet|XlsxStreamChartSheet}
export interface XlsxAsyncDeclareSheet {declare:XlsxAsyncStreamSheet|XlsxStreamChartSheet}
export interface XlsxChainEntry {sheetId:number; address:string; newLevel?:boolean; childChain?:boolean; newThread?:boolean; array?:boolean}
export interface XlsxRowEvent {sheet:string; row:XlsxInputRow}
/** Demultiplex interleaved rows into ordered sheet spools and encode them. */
export declare function streamXlsxEvents(sheets:readonly (XlsxAsyncStreamSheet|XlsxStreamChartSheet)[], rows:AsyncIterable<XlsxRowEvent|XlsxAsyncDeclareSheet>|Iterable<XlsxRowEvent|XlsxAsyncDeclareSheet>, options?:XlsxWriteOptions):Promise<ReadableStream<Uint8Array>>
export declare function streamXlsxEventsSync(sheets:readonly (XlsxStreamSheet|XlsxStreamChartSheet)[], rows:Iterable<XlsxRowEvent|XlsxDeclareSheet>, options?:XlsxWriteOptions):IterableIterator<Uint8Array>
export interface XlsxFailure extends Error {code:string; reason?:string; sheet?:string; address?:string; requested?:string|number; available?:string[]}


export interface XlsxPageBreak {after:number; first?:number; last?:number}
export interface XlsxDateGroup {unit:'year'|'month'|'day'|'hour'|'minute'|'second'; year:number; month?:number; day?:number; hour?:number; minute?:number; second?:number}
export interface XlsxHeaderImage {section:'left'|'center'|'right'; page:'oddHeader'|'evenHeader'|'firstHeader'|'oddFooter'|'evenFooter'|'firstFooter'; data:Uint8Array; mediaType:string; width?:number; height?:number}
export interface XlsxChartMarker {symbol:string; size?:number; fill?:string; border?:string}
export interface XlsxErrorBars {axis:'x'|'y'; type:'standardError'|'standardDeviation'|'percentage'|'fixed'|'custom'; direction?:'both'|'plus'|'minus'; value?:number; plus?:string; minus?:string}
export interface XlsxNoteEntry {author:string; text:string; runs?:XlsxRun[]}
export interface XlsxNumberToken {readonly numberText:string}
export interface XlsxLinkedProperty {linkTarget:string; cached?:string|number|boolean|Date|XlsxPropertyNumber}
export interface XlsxPropertyNumber {type:'i4'|'r8'; value:number}
export interface XlsxExtendedProperties {application?:string; appVersion?:string; sharedDoc?:boolean; linksUpToDate?:boolean; hyperlinksChanged?:boolean; scaleCrop?:boolean; docSecurity?:number}
export interface XlsxWorkbookProtection {lockStructure?:boolean; lockWindows?:boolean; password?:string}
export interface XlsxInfo {tabs:readonly XlsxTab[]; activeTab:string; dateSystem:'1900'|'1904'; properties:XlsxCoreProperties; extendedProperties:XlsxExtendedProperties; customProperties:Readonly<Record<string,string|number|boolean|Date|XlsxPropertyNumber|XlsxLinkedProperty>>}

/** QName paths are relative to the root element of the selected model. */
export interface XlsxXml {
  read(path:string):string|null
  nodes(path:string):readonly string[]
  set(path:string, value:string|null):void
  append(parent:string, xml:string):void
  replace(path:string, xml:string|null):void
  related(id:string):XlsxXml
  attach(type:string, mediaType:string, data:Uint8Array):string
}

export interface XlsxSheetEnd {columns?:readonly XlsxColumnSpan[]; formulaGroups?:readonly XlsxFormulaGroup[]; layout?:XlsxLayout; definedNames?:readonly XlsxDefinedName[]; autoFilter?:string; rules?:readonly XlsxRule[]; objects?:readonly XlsxObject[]}
export interface XlsxPointLabel {cell: string; cached?: string; position?: string}
export interface XlsxSeriesPoint {index:number; label?:XlsxPointLabel; fill?:string; border?:string}
export type XlsxScalarOptions = Pick<XlsxProjection,'range'|'dateFormat'|'text'|'blanks'|'visibleOnly'|'precision'|'dateEpoch'|'isoTimeAnchor'|
  'width'|'dateFields'|'leapDay1900'> & {invalidDates?:'raise'|'invalidDate'; numbers?:'native'; dates?:'native'; richText?:'text'; errors?:'null'; formulas?:'cached'; durations?:'nativeDate'; displayFormat?:never}

