// @swc/anyfiles-pdf against pdf-lib and pdf-merger-js.
//
// The results go to apps/docs/docs/guide/node/migrate-from-pdf-lib.mdx and
// apps/docs/docs/guide/node/migrate-from-pdf-merger-js.mdx.
//
// The pdf-lib cases use the code of the pdf-lib guide. The functions of
// @swc/anyfiles-pdf use their synchronous forms, with buffers as inputs.

import {
  mergePdfsSync,
  readPdfInfoSync,
  rotatePagesSync,
  selectPagesSync,
  splitPdfSync,
} from '@swc/anyfiles-pdf'
import { PDFDocument, degrees } from 'pdf-lib'
import PDFMerger from 'pdf-merger-js'

import { measureAsync, readInput, report, versions } from './measure.mjs'

// Generated PDFs with 501 pages and 123 outline items (book) and 14 pages (paper).
const BOOK = readInput('pdf/synthetic-book.pdf')
const PAPER = readInput('pdf/synthetic-paper.pdf')
const BOOK_PAGES = 501
const PAPER_PAGES = 14
const SELECTED = 10

async function pdfLibInfo(data) {
  const doc = await PDFDocument.load(data)
  return doc.getPages().map((page) => ({ ...page.getSize(), rotation: page.getRotation().angle }))
}

function anyfilesInfo(data) {
  return readPdfInfoSync(data).pages.map((page) => ({
    width: page.mediaBox.width,
    height: page.mediaBox.height,
    rotation: page.rotation,
  }))
}

async function pdfLibMerge(inputs) {
  const merged = await PDFDocument.create()
  for (const data of inputs) {
    const src = await PDFDocument.load(data)
    const pages = await merged.copyPages(src, src.getPageIndices())
    for (const page of pages) merged.addPage(page)
  }
  return merged.save()
}

async function pdfMergerMerge(inputs) {
  const merger = new PDFMerger()
  for (const data of inputs) await merger.add(data)
  return merger.saveAsBuffer()
}

async function pdfLibSelect(data, indices) {
  const src = await PDFDocument.load(data)
  const out = await PDFDocument.create()
  for (const page of await out.copyPages(src, indices)) out.addPage(page)
  return out.save()
}

async function pdfMergerSelect(data, text) {
  const merger = new PDFMerger()
  await merger.add(data, text)
  return merger.saveAsBuffer()
}

async function pdfLibSplit(data) {
  const src = await PDFDocument.load(data)
  const files = []
  for (const i of src.getPageIndices()) {
    const out = await PDFDocument.create()
    const [page] = await out.copyPages(src, [i])
    out.addPage(page)
    files.push(await out.save())
  }
  return files
}

async function pdfLibRotate(data) {
  const doc = await PDFDocument.load(data)
  for (const page of doc.getPages()) {
    page.setRotation(degrees((page.getRotation().angle + 90) % 360))
  }
  return doc.save()
}

/** Check the page count and the rotation of the first page of a file. */
function check(name, bytes, pageCount, rotation = 0) {
  const info = readPdfInfoSync(bytes)
  if (info.pageCount !== pageCount || info.pages[0].rotation !== rotation) {
    throw new Error(`${name}: ${info.pageCount} pages, rotation ${info.pages[0].rotation}`)
  }
}

/** Check that both packages give the same results before the measurement. */
async function checkResults() {
  const expected = JSON.stringify(await pdfLibInfo(BOOK))
  if (JSON.stringify(anyfilesInfo(BOOK)) !== expected) throw new Error('page sizes differ')

  const mergedPages = BOOK_PAGES + PAPER_PAGES
  check('pdf-lib merge', await pdfLibMerge([BOOK, PAPER]), mergedPages)
  check('pdf-merger-js merge', await pdfMergerMerge([BOOK, PAPER]), mergedPages)
  check('mergePdfs', mergePdfsSync([BOOK, PAPER]), mergedPages)

  check('pdf-lib select', await pdfLibSelect(BOOK, [...Array(SELECTED).keys()]), SELECTED)
  check('pdf-merger-js select', await pdfMergerSelect(BOOK, `1-${SELECTED}`), SELECTED)
  check('selectPages', selectPagesSync(BOOK, { end: SELECTED }), SELECTED)
  check('mergePdfs with pages', mergePdfsSync([{ data: BOOK, pages: { end: SELECTED } }]), SELECTED)

  for (const [name, files] of [
    ['pdf-lib split', await pdfLibSplit(PAPER)],
    ['splitPdf', splitPdfSync(PAPER)],
  ]) {
    if (files.length !== PAPER_PAGES) throw new Error(`${name}: ${files.length} files`)
    for (const file of files) check(name, file, 1)
  }

  check('pdf-lib rotate', await pdfLibRotate(BOOK), BOOK_PAGES, 90)
  check('rotatePages', rotatePagesSync(BOOK, 90), BOOK_PAGES, 90)
}

versions('@swc/anyfiles-pdf', 'pdf-lib', 'pdf-merger-js')
await checkResults()

report(
  `Read the page count and the page sizes of the synthetic book (${BOOK_PAGES} pages)`,
  await measureAsync({
    'pdf-lib': () => pdfLibInfo(BOOK),
    readPdfInfoSync: () => anyfilesInfo(BOOK),
  }),
)
report(
  `Merge the synthetic book and paper (${BOOK_PAGES + PAPER_PAGES} pages)`,
  await measureAsync({
    'pdf-lib': () => pdfLibMerge([BOOK, PAPER]),
    'pdf-merger-js': () => pdfMergerMerge([BOOK, PAPER]),
    mergePdfsSync: () => mergePdfsSync([BOOK, PAPER]),
  }),
)
report(
  `Copy the first ${SELECTED} pages of the synthetic book to a new file`,
  await measureAsync({
    'pdf-lib': () => pdfLibSelect(BOOK, [...Array(SELECTED).keys()]),
    'pdf-merger-js': () => pdfMergerSelect(BOOK, `1-${SELECTED}`),
    selectPagesSync: () => selectPagesSync(BOOK, { end: SELECTED }),
    'mergePdfsSync, pages': () => mergePdfsSync([{ data: BOOK, pages: { end: SELECTED } }]),
  }),
)
report(
  `Split the synthetic paper into ${PAPER_PAGES} files`,
  await measureAsync({
    'pdf-lib': () => pdfLibSplit(PAPER),
    splitPdfSync: () => splitPdfSync(PAPER),
  }),
)
report(
  'Rotate all pages of the synthetic book by 90 degrees',
  await measureAsync({
    'pdf-lib': () => pdfLibRotate(BOOK),
    rotatePagesSync: () => rotatePagesSync(BOOK, 90),
  }),
)
