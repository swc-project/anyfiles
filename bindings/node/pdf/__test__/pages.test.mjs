import assert from 'node:assert/strict'
import {
  mkdirSync,
  mkdtempSync,
  readFileSync,
  realpathSync,
  rmSync,
  symlinkSync,
  truncateSync,
  writeFileSync,
} from 'node:fs'
import { writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { basename, join } from 'node:path'
import { after, test } from 'node:test'
import { pathToFileURL } from 'node:url'

import {
  mergePdfs,
  mergePdfsSync,
  parsePageRanges,
  readPdfInfo,
  readPdfInfoSync,
  removePages,
  removePagesSync,
  rotatePages,
  rotatePagesSync,
  selectPageRanges,
  selectPageRangesSync,
  selectPages,
  selectPagesSync,
  splitPdf,
  splitPdfSync,
} from '../index.js'
import { makeEncryptedPdf, makePdf, pageNumbers } from './build-pdf.mjs'

// The real path: on macOS, `tmpdir()` is under the symbolic link `/var`, but
// `process.cwd()` in the directory gives the target under `/private/var`, and
// the tests compare paths after `path.resolve`.
const dir = realpathSync(mkdtempSync(join(tmpdir(), 'anyfiles-pdf-pages-')))
after(() => rmSync(dir, { recursive: true, force: true }))

const INVALID_TYPE = { name: 'TypeError', code: 'ERR_INVALID_ARG_TYPE' }
const INVALID_VALUE = { code: 'ERR_INVALID_ARG_VALUE' }

// Runs `fn` with `directory` as the working directory of the process.
async function inDirectory(directory, fn) {
  const cwd = process.cwd()
  process.chdir(directory)
  try {
    await fn()
  } finally {
    process.chdir(cwd)
  }
}

// The page numbers that `makePdf` gave to the pages of a PDF file.
const pagesOf = (data) => pageNumbers(readPdfInfoSync(data))
const rotationsOf = (data) => readPdfInfoSync(data).pages.map((page) => page.rotation)

// The number of times that `text` occurs in `data`. The tests write the
// outputs without object streams when they search for text.
function occurrences(data, text) {
  return Buffer.from(data).toString('latin1').split(text).length - 1
}

// Calls the synchronous and the asynchronous form, checks that they give
// the same bytes, and returns the result.
async function both(sync, async, ...args) {
  const promise = async(...args)
  assert.ok(promise instanceof Promise)
  const result = await promise
  const expected = sync(...args)
  if (Array.isArray(result)) {
    assert.equal(result.length, expected.length)
    result.forEach((item, index) => assert.ok(Buffer.from(item).equals(Buffer.from(expected[index]))))
  } else {
    assert.ok(Buffer.isBuffer(result))
    assert.ok(result.equals(expected))
  }
  return result
}

// Checks that the synchronous form throws and that the asynchronous form
// rejects, and does not throw, with `expected`.
async function bothFail(sync, async, args, expected) {
  assert.throws(() => sync(...args), expected)
  let promise
  assert.doesNotThrow(() => {
    promise = async(...args)
  })
  assert.ok(promise instanceof Promise)
  await assert.rejects(promise, expected)
}

const FUNCTIONS = {
  selectPages: [selectPagesSync, selectPages],
  removePages: [removePagesSync, removePages],
  rotatePages: [rotatePagesSync, rotatePages],
  splitPdf: [splitPdfSync, splitPdf],
  mergePdfs: [mergePdfsSync, mergePdfs],
}

const doc = makePdf(5, { title: 'Doc', outline: 'O' })
const other = makePdf(2)

// ---------------------------------------------------------------------------
// The examples of the design
// ---------------------------------------------------------------------------

test('example: merge files', async () => {
  writeFileSync(join(dir, 'a.pdf'), doc)
  writeFileSync(join(dir, 'b.pdf'), other)
  await inDirectory(dir, async () => {
    await writeFile('merged.pdf', await mergePdfs(['a.pdf', 'b.pdf']))
    assert.deepEqual(pagesOf(readFileSync('merged.pdf')), [0, 1, 2, 3, 4, 0, 1])
  })
})

test('example: extract pages 1 to 3 and the last page', async () => {
  const data = doc
  const out = await selectPages(data, [{ start: 0, end: 3 }, -1])
  const out2 = await selectPages(data, parsePageRanges('1-3'))
  assert.deepEqual(pagesOf(out), [0, 1, 2, 4])
  assert.deepEqual(pagesOf(out2), [0, 1, 2])
  // The output keeps the document data.
  assert.equal(occurrences(selectPagesSync(data, -1, { objectStreams: false }), '(Doc)'), 1)
})

test('example: insert a file after page 2 of a document', async () => {
  const insert = other
  const out = await mergePdfs([{ data: doc, pages: { end: 2 } }, insert, { data: doc, pages: { start: 2 } }], { base: 0 })
  assert.deepEqual(pagesOf(out), [0, 1, 0, 1, 2, 3, 4])
  const plain = mergePdfsSync([{ data: doc, pages: { end: 2 } }, insert, { data: doc, pages: { start: 2 } }], {
    base: 0,
    objectStreams: false,
  })
  assert.equal(occurrences(plain, '(Doc)'), 1)
  for (let page = 0; page < 5; page++) assert.equal(occurrences(plain, `(O ${page})`), 1)
})

test('example: add a cover page', async () => {
  const cover = makePdf(1, { heights: [500] })
  const out = await mergePdfs([cover, doc], { base: 1 })
  assert.deepEqual(pagesOf(out), [0, 0, 1, 2, 3, 4])
  assert.equal(readPdfInfoSync(out).pages[0].height, 500)
})

test('example: split into one file per page', async () => {
  writeFileSync(join(dir, 'in.pdf'), doc)
  await inDirectory(dir, async () => {
    const files = await splitPdf('in.pdf')
    await Promise.all(files.map((f, i) => writeFile(`page-${i + 1}.pdf`, f)))
    assert.equal(files.length, 5)
    for (let i = 0; i < 5; i++) assert.deepEqual(pagesOf(readFileSync(`page-${i + 1}.pdf`)), [i])
  })
})

test('example: rotate the landscape pages to portrait', async () => {
  const data = makePdf(4, { heights: [50, 300, 60, 400] })
  const info = await readPdfInfo(data)
  const landscape = info.pages.flatMap((p, i) => (p.width > p.height ? [i] : []))
  assert.deepEqual(landscape, [0, 2])
  const out = await rotatePages(data, 90, { pages: landscape })
  assert.deepEqual(rotationsOf(out), [90, 0, 90, 0])
})

test('example: rotate pages by different angles in one pass', async () => {
  const data = doc
  const out = await rotatePages(data, { 0: 90, 3: 180, [-1]: -90 })
  assert.deepEqual(rotationsOf(out), [90, 0, 0, 180, 270])
})

test('example: apply a page range that a person typed', async () => {
  const data = makePdf(16)
  const { pageCount } = await readPdfInfo(data)
  const out = await selectPages(data, parsePageRanges('1-10, x3-4, 15-z', { pageCount }))
  assert.deepEqual(pagesOf(out), [0, 1, 4, 5, 6, 7, 8, 9, 14, 15])
  const odd = await selectPages(data, parsePageRanges('1-z:odd'))
  assert.deepEqual(pagesOf(odd), [0, 2, 4, 6, 8, 10, 12, 14])
})

test('example: remove the last page', async () => {
  const out = await removePages(doc, -1)
  assert.deepEqual(pagesOf(out), [0, 1, 2, 3])
})

test('example: collate the front and back scans of a duplex document', async () => {
  const front = makePdf(3)
  const back = makePdf(3, { heights: [700, 700, 700] })
  const n = (await readPdfInfo(front)).pageCount
  const parts = []
  for (let i = 0; i < n; i++) {
    parts.push({ data: front, pages: i }, { data: back, pages: n - 1 - i })
  }
  const out = await mergePdfs(parts)
  const info = readPdfInfoSync(out)
  assert.deepEqual(pageNumbers(info), [0, 2, 1, 1, 2, 0])
  assert.deepEqual(
    info.pages.map((page) => page.height),
    [200, 700, 200, 700, 200, 700],
  )
})

test('example: merge with a bookmark for each file', async () => {
  const files = [join(dir, 'first.pdf'), join(dir, 'second.pdf')]
  writeFileSync(files[0], doc)
  writeFileSync(files[1], other)
  const out = await mergePdfs(files.map((path) => ({ data: path, outline: basename(path, '.pdf') })))
  assert.deepEqual(pagesOf(out), [0, 1, 2, 3, 4, 0, 1])
  const plain = mergePdfsSync(
    files.map((path) => ({ data: path, outline: basename(path, '.pdf') })),
    { objectStreams: false },
  )
  assert.equal(occurrences(plain, '(first)'), 1)
  assert.equal(occurrences(plain, '(second)'), 1)
})

test('example: ask for a password only when the file needs one', async () => {
  const data = makeEncryptedPdf(3, { user: 'secret' })
  const ask = async () => 'secret'
  let password
  try {
    await readPdfInfo(data)
  } catch (e) {
    if (e.code !== 'ERR_PDF_PASSWORD') throw e
    password = await ask()
  }
  const out = await removePages(data, 0, { password })
  const info = readPdfInfoSync(out)
  assert.equal(info.encrypted, false)
  assert.deepEqual(pageNumbers(info), [1, 2])
})

test('example: keep the document data of a file whose pages all move or go', async () => {
  const data = doc
  const out = await mergePdfs([{ data, pages: [] }, other, { data, pages: [3, 1] }], { base: 0 })
  assert.deepEqual(pagesOf(out), [0, 1, 3, 1])
  const plain = mergePdfsSync([{ data, pages: [] }, other, { data, pages: [3, 1] }], { base: 0, objectStreams: false })
  assert.equal(occurrences(plain, '(Doc)'), 1)
})

test('example: remove the password of a file', async () => {
  const password = 'secret'
  const data = makeEncryptedPdf(2, { user: password })
  const out = await selectPages(data, {}, { password })
  const info = readPdfInfoSync(out)
  assert.equal(info.encrypted, false)
  assert.equal(info.pageCount, 2)
})

// ---------------------------------------------------------------------------
// The functions
// ---------------------------------------------------------------------------

test('selectPageRanges resolves one-based text with the document page count', async () => {
  const result = await both(selectPageRangesSync, selectPageRanges, doc, 'z,1,1,3-r2')
  assert.deepEqual(pagesOf(result), [4, 0, 0, 2, 3])
  assert.throws(() => selectPageRangesSync(doc, [1]), INVALID_TYPE)
  await assert.rejects(selectPageRanges(doc, '0'), INVALID_VALUE)
})

test('selectPages selects, reorders, reverses, and repeats pages', async () => {
  const cases = [
    [{}, [0, 1, 2, 3, 4]],
    [[{}], [0, 1, 2, 3, 4]],
    [{ step: -1 }, [4, 3, 2, 1, 0]],
    [[2, 2, 0], [2, 2, 0]],
    [-2, [3]],
    [{ start: -2 }, [3, 4]],
    [{ start: 1, end: 100 }, [1, 2, 3, 4]],
    [{ start: -Infinity, end: Infinity }, [0, 1, 2, 3, 4]],
    [{ start: Infinity, step: -2 }, [4, 2, 0]],
    [{ start: 1, end: null, step: null }, [1, 2, 3, 4]],
    [[{ start: 3 }, 0], [3, 4, 0]],
  ]
  for (const [pages, expected] of cases) {
    const out = await both(selectPagesSync, selectPages, doc, pages)
    assert.deepEqual(pagesOf(out), expected, JSON.stringify(pages))
  }
})

test('removePages removes the set of the selected pages', async () => {
  assert.deepEqual(pagesOf(await both(removePagesSync, removePages, doc, [0, 0, -1])), [1, 2, 3])
  assert.deepEqual(pagesOf(await both(removePagesSync, removePages, doc, { step: 2 })), [1, 3])
  // A selection that selects no pages changes nothing.
  assert.deepEqual(pagesOf(removePagesSync(doc, [])), [0, 1, 2, 3, 4])
  assert.deepEqual(pagesOf(removePagesSync(doc, { start: 10 })), [0, 1, 2, 3, 4])
  // Removing every page fails.
  await bothFail(removePagesSync, removePages, [doc, {}], INVALID_VALUE)
  await bothFail(removePagesSync, removePages, [doc, [0, 1, 2, 3, 4, 4]], INVALID_VALUE)
})

test('splitPdf splits by page, by ranges, and by a page count', async () => {
  const split = async (options) => (await both(splitPdfSync, splitPdf, doc, options)).map(pagesOf)
  assert.deepEqual(await split(), [[0], [1], [2], [3], [4]])
  assert.deepEqual(await split(null), [[0], [1], [2], [3], [4]])
  assert.deepEqual(await split({ every: 2 }), [[0, 1], [2, 3], [4]])
  assert.deepEqual(await split({ every: 10 }), [[0, 1, 2, 3, 4]])
  assert.deepEqual(await split({ ranges: [[0, 4], { step: -2 }, 1] }), [[0, 4], [4, 2, 0], [1]])
  // documentData keeps the document data in each output.
  const withData = splitPdfSync(doc, { every: 3, documentData: true, objectStreams: false })
  const withoutData = splitPdfSync(doc, { every: 3, objectStreams: false })
  assert.deepEqual(
    withData.map((file) => occurrences(file, '(Doc)')),
    [1, 1],
  )
  assert.deepEqual(
    withoutData.map((file) => occurrences(file, '(Doc)')),
    [0, 0],
  )
})

test('splitPdf checks its options', async () => {
  const fail = (options, expected) => bothFail(splitPdfSync, splitPdf, [doc, options], expected)
  await fail({ ranges: [[0]], every: 2 }, INVALID_VALUE)
  await fail({ every: 0 }, INVALID_VALUE)
  await fail({ every: -1 }, INVALID_VALUE)
  await fail({ every: 1.5 }, INVALID_VALUE)
  await fail({ every: '2' }, INVALID_TYPE)
  await fail({ ranges: [] }, INVALID_VALUE)
  await fail({ ranges: [[0], []] }, INVALID_VALUE)
  await fail({ ranges: [{ start: 9 }] }, INVALID_VALUE)
  await fail({ ranges: [9] }, { code: 'ERR_PDF_PAGE_INDEX', page: 9, pageCount: 5 })
  await fail({ ranges: 0 }, INVALID_TYPE)
  await fail({ ranges: ['1'] }, { ...INVALID_TYPE, message: /options\.ranges\[0\]/ })
  await fail({ documentData: 1 }, INVALID_TYPE)
  // `ranges: null` and `every: undefined` are the defaults.
  assert.equal(splitPdfSync(doc, { ranges: null, every: undefined }).length, 5)
})

test('rotatePages takes each form of angles', async () => {
  const rotate = async (angles, options) => rotationsOf(await both(rotatePagesSync, rotatePages, doc, angles, options))
  assert.deepEqual(await rotate(90), [90, 90, 90, 90, 90])
  assert.deepEqual(await rotate(-90), [270, 270, 270, 270, 270])
  assert.deepEqual(await rotate(720), [0, 0, 0, 0, 0])
  assert.deepEqual(await rotate(180, { pages: [1, 1, { start: -1 }] }), [0, 180, 0, 0, 180])
  // eslint-disable-next-line no-sparse-arrays
  assert.deepEqual(await rotate([90, null, , undefined, 270]), [90, 0, 0, 0, 270])
  assert.deepEqual(await rotate([90]), [90, 0, 0, 0, 0])
  // An array can be longer than the page count with null items.
  assert.deepEqual(await rotate([90, 0, 0, 0, 0, null, undefined]), [90, 0, 0, 0, 0])
  assert.deepEqual(await rotate({ 1: 90, '-1': 180 }), [0, 90, 0, 0, 180])
  assert.deepEqual(
    await rotate(
      new Map([
        [0, 270],
        [-2, 90],
      ]),
    ),
    [270, 0, 0, 90, 0],
  )
  assert.deepEqual(await rotate({}), [0, 0, 0, 0, 0])
  assert.deepEqual(await rotate([]), [0, 0, 0, 0, 0])
})

test('rotatePages adds to the rotation or sets it', async () => {
  const data = makePdf(3, { rotations: [90, 180] })
  assert.deepEqual(rotationsOf(rotatePagesSync(data, 90)), [180, 270, 90])
  assert.deepEqual(rotationsOf(rotatePagesSync(data, 90, { mode: 'add' })), [180, 270, 90])
  assert.deepEqual(rotationsOf(rotatePagesSync(data, 90, { mode: 'set' })), [90, 90, 90])
  assert.deepEqual(rotationsOf(rotatePagesSync(data, { 2: -90 }, { mode: 'set' })), [90, 180, 270])
  await bothFail(rotatePagesSync, rotatePages, [data, 90, { mode: 'replace' }], INVALID_VALUE)
  await bothFail(rotatePagesSync, rotatePages, [data, 90, { mode: 90 }], INVALID_TYPE)
})

test('rotatePages checks the angles', async () => {
  const fail = (angles, options, expected) => bothFail(rotatePagesSync, rotatePages, [doc, angles, options], expected)
  for (const angle of [45, 45.5, NaN, Infinity, -Infinity, 2 ** 70 + 2 ** 20]) {
    await fail(angle, undefined, { ...INVALID_VALUE, message: /multiple of 90/ })
  }
  await fail([0, 45], undefined, INVALID_VALUE)
  await fail({ 0: 30 }, undefined, INVALID_VALUE)
  // A non-number angle.
  for (const angles of [['90'], { 0: '90' }, { 0: null }, new Map([[0, '90']]), [true]]) {
    await fail(angles, undefined, INVALID_TYPE)
  }
  for (const angles of [undefined, null, '90', true, new Uint8Array(2), new ArrayBuffer(2)]) {
    await fail(angles, undefined, INVALID_TYPE)
  }
  // `pages` together with a map or an array.
  await fail([90], { pages: 0 }, { ...INVALID_VALUE, message: /options\.pages/ })
  await fail({ 0: 90 }, { pages: {} }, INVALID_VALUE)
  await fail(new Map([[0, 90]]), { pages: [] }, INVALID_VALUE)
  // `pages: null` is the default.
  assert.deepEqual(rotationsOf(rotatePagesSync(doc, [90], { pages: null })), [90, 0, 0, 0, 0])
  // Keys that are not integers.
  await fail({ a: 90 }, undefined, INVALID_VALUE)
  await fail({ 1.5: 90 }, undefined, INVALID_VALUE)
  await fail({ '01': 90 }, undefined, INVALID_VALUE)
  await fail(new Map([[1.5, 90]]), undefined, INVALID_VALUE)
  await fail(new Map([['0', 90]]), undefined, INVALID_TYPE)
  // A pdf-lib degrees() object.
  await fail({ type: 'degrees', angle: 90 }, undefined, { ...INVALID_VALUE, message: /pass its angle/ })
  // Two keys for the same page.
  await fail({ 0: 90, [-5]: 90 }, undefined, INVALID_VALUE)
  // Pages outside the document.
  await fail({ 5: 90 }, undefined, { code: 'ERR_PDF_PAGE_INDEX', page: 5, pageCount: 5 })
  await fail({ [-6]: 90 }, undefined, { code: 'ERR_PDF_PAGE_INDEX', page: -6, pageCount: 5 })
  await fail([0, 0, 0, 0, 0, null, 90, 90], undefined, { code: 'ERR_PDF_PAGE_INDEX', page: 6, pageCount: 5 })
  await fail(90, { pages: 5 }, { code: 'ERR_PDF_PAGE_INDEX', page: 5, pageCount: 5 })
})

test('mergePdfs copies parts with rotation, outlines, and separate copies', async () => {
  const out = await both(mergePdfsSync, mergePdfs, [
    { data: doc, pages: [0, 1], rotate: 90 },
    { data: other, rotate: -90, rotateMode: 'set' },
    { data: doc, pages: -1, rotate: null, rotateMode: null },
  ])
  assert.deepEqual(pagesOf(out), [0, 1, 0, 1, 4])
  assert.deepEqual(rotationsOf(out), [90, 90, 270, 270, 0])
  const outline = (inputs, options) => mergePdfsSync(inputs, { objectStreams: false, ...options })
  // Parts of one source share one copy of its outline; a separate part has its own.
  assert.equal(occurrences(outline([{ data: doc, pages: 0 }, { data: doc, pages: 0 }]), '(O 0)'), 1)
  assert.equal(occurrences(outline([{ data: doc, pages: 0 }, { data: doc, pages: 0, separate: true }]), '(O 0)'), 2)
  // outlines: false on a part or in the options.
  assert.equal(occurrences(outline([{ data: doc, outlines: false }]), '(O 0)'), 0)
  assert.equal(occurrences(outline([doc], { outlines: false }), '(O 0)'), 0)
  assert.equal(occurrences(outline([{ data: doc, outlines: true }], { outlines: false }), '(O 0)'), 1)
  // An outline item for a part.
  assert.equal(occurrences(outline([{ data: doc, outline: 'Part one' }, other]), '(Part one)'), 1)
})

test('mergePdfs reads the file that a path names through a symbolic link', { skip: process.platform === 'win32' }, async () => {
  const wasi = ['true', 'error'].includes(process.env.NAPI_RS_FORCE_WASI)
  // `link/../input.pdf` is `destination/input.pdf`, not `input.pdf`.
  const root = join(dir, 'symlink')
  mkdirSync(join(root, 'destination', 'nested'), { recursive: true })
  symlinkSync(join(root, 'destination', 'nested'), join(root, 'link'))
  writeFileSync(join(root, 'destination', 'input.pdf'), makePdf(2))
  writeFileSync(join(root, 'input.pdf'), makePdf(3))
  await inDirectory(root, async () => {
    // The WebAssembly runtime removes `..` before it follows a link, so the
    // native code reads `input.pdf` for both names.
    if (!wasi) {
      const inputs = ['link/../input.pdf', 'input.pdf']
      assert.deepEqual(pagesOf(mergePdfsSync(inputs)), [0, 1, 0, 1, 2])
      assert.deepEqual(pagesOf(await mergePdfs(inputs)), [0, 1, 0, 1, 2])
    }
    // The same rule holds for absolute paths, which the WebAssembly build
    // passes on unchanged: `join` would remove the `..` segment, so the
    // path is joined by hand.
    const absolute = [`${root}/link/../input.pdf`, join(root, 'destination', 'input.pdf')]
    const absolutePages = wasi ? [0, 1, 2, 0, 1] : [0, 1, 0, 1]
    assert.deepEqual(pagesOf(mergePdfsSync(absolute)), absolutePages)
    assert.deepEqual(pagesOf(await mergePdfs(absolute)), absolutePages)
    // The same file under two names is still one source.
    const same = ['input.pdf', './input.pdf', 'destination/../input.pdf']
    assert.deepEqual(pagesOf(mergePdfsSync(same)), [0, 1, 2, 0, 1, 2, 0, 1, 2])
    assert.deepEqual(pagesOf(await mergePdfs(same)), [0, 1, 2, 0, 1, 2, 0, 1, 2])
  })
})

test('mergePdfs reads the source of each input once', async () => {
  // Parts of the same buffer object are one source: two different passwords
  // for it fail. Equal bytes in another object are another source.
  const passwords = (a, b) => [
    { data: a, password: 'a' },
    { data: b, password: 'b' },
  ]
  await bothFail(mergePdfsSync, mergePdfs, [passwords(doc, doc)], { ...INVALID_VALUE, input: 1 })
  assert.deepEqual(pagesOf(mergePdfsSync(passwords(doc, new Uint8Array(doc)))).length, 10)
  const arrayBuffer = new Uint8Array(doc).buffer
  await bothFail(mergePdfsSync, mergePdfs, [passwords(arrayBuffer, arrayBuffer)], INVALID_VALUE)
  // A Uint8Array and its ArrayBuffer are different objects.
  assert.equal(pagesOf(mergePdfsSync(passwords(arrayBuffer, new Uint8Array(arrayBuffer)))).length, 10)
  // Paths are the same source after path.resolve.
  const path = join(dir, 'same.pdf')
  writeFileSync(path, doc)
  await inDirectory(dir, async () => {
    await bothFail(mergePdfsSync, mergePdfs, [passwords('same.pdf', './same.pdf')], INVALID_VALUE)
    await bothFail(mergePdfsSync, mergePdfs, [passwords('same.pdf', path)], INVALID_VALUE)
    await bothFail(mergePdfsSync, mergePdfs, [passwords(pathToFileURL(path), 'same.pdf')], INVALID_VALUE)
    assert.equal(pagesOf(mergePdfsSync(passwords('same.pdf', doc))).length, 10)
  })
  // The password of one part applies to the other parts of its source.
  const encrypted = makeEncryptedPdf(2, { user: 's' })
  const out = await mergePdfs([{ data: encrypted, pages: 1 }, other, { data: encrypted, pages: 0, password: 's' }])
  assert.deepEqual(pagesOf(out), [1, 0, 1, 0])
})

test('the asynchronous functions copy each buffer before they return', async () => {
  const expected = mergePdfsSync([doc, { data: other, pages: 0 }, { data: doc, pages: -1 }])
  const a = new Uint8Array(doc)
  const b = new Uint8Array(other).buffer
  const promise = mergePdfs([a, { data: b, pages: 0 }, { data: a, pages: -1 }])
  a.fill(0)
  new Uint8Array(b).fill(0)
  assert.ok((await promise).equals(expected))
  for (const [name, args] of [
    ['selectPages', [{ step: -1 }]],
    ['removePages', [0]],
    ['rotatePages', [90]],
    ['splitPdf', []],
  ]) {
    const [sync, async] = FUNCTIONS[name]
    const data = new Uint8Array(doc)
    const syncResult = sync(data, ...args)
    const promise = async(data, ...args)
    data.fill(0)
    assert.deepEqual(await promise, syncResult, name)
  }
})

test('the output is deterministic', async () => {
  for (const [sync, async] of [
    [() => selectPagesSync(doc, [3, 1]), () => selectPages(doc, [3, 1])],
    [() => mergePdfsSync([doc, other]), () => mergePdfs([doc, other])],
    [() => rotatePagesSync(doc, 90), () => rotatePages(doc, 90)],
    [() => removePagesSync(doc, 0), () => removePages(doc, 0)],
  ]) {
    const first = sync()
    assert.ok(first.equals(sync()))
    assert.ok(first.equals(await async()))
  }
})

test('the functions return Buffers backed by an ArrayBuffer', async () => {
  for (const out of [selectPagesSync(doc, 0), await mergePdfs([doc]), ...splitPdfSync(other)]) {
    assert.ok(Buffer.isBuffer(out))
    assert.ok(out.buffer instanceof ArrayBuffer)
  }
})

// ---------------------------------------------------------------------------
// Documents with no pages and selections with no pages
// ---------------------------------------------------------------------------

test('a document with no pages works with selections that have no page index', async () => {
  const empty = makePdf(0)
  for (const pages of [{}, [{}], [], parsePageRanges('1-z'), { step: -1 }]) {
    assert.equal(readPdfInfoSync(await both(selectPagesSync, selectPages, empty, pages)).pageCount, 0)
    assert.equal(readPdfInfoSync(await both(removePagesSync, removePages, empty, pages)).pageCount, 0)
  }
  assert.deepEqual(await both(splitPdfSync, splitPdf, empty), [])
  assert.deepEqual(splitPdfSync(empty, { every: 3 }), [])
  assert.deepEqual(splitPdfSync(empty, { ranges: [{}] }), [])
  assert.equal(readPdfInfoSync(await both(rotatePagesSync, rotatePages, empty, 90)).pageCount, 0)
  assert.equal(readPdfInfoSync(rotatePagesSync(empty, [])).pageCount, 0)
  assert.equal(readPdfInfoSync(rotatePagesSync(empty, 90, { pages: {} })).pageCount, 0)
  assert.equal(readPdfInfoSync(await both(mergePdfsSync, mergePdfs, [empty, makePdf(0)])).pageCount, 0)
  assert.equal(readPdfInfoSync(mergePdfsSync([empty, makePdf(0)], { base: 1 })).pageCount, 0)
  // A page index fails.
  const pageIndex = { code: 'ERR_PDF_PAGE_INDEX', page: 0, pageCount: 0 }
  await bothFail(selectPagesSync, selectPages, [empty, 0], pageIndex)
  await bothFail(removePagesSync, removePages, [empty, [0]], pageIndex)
  await bothFail(splitPdfSync, splitPdf, [empty, { ranges: [0] }], pageIndex)
  await bothFail(rotatePagesSync, rotatePages, [empty, { 0: 90 }], pageIndex)
  await bothFail(mergePdfsSync, mergePdfs, [[{ data: empty, pages: 0 }]], { ...pageIndex, input: 0 })
})

test('a selection with no pages', async () => {
  await bothFail(selectPagesSync, selectPages, [doc, []], INVALID_VALUE)
  await bothFail(selectPagesSync, selectPages, [doc, { start: 3, end: 1 }], INVALID_VALUE)
  assert.deepEqual(rotationsOf(rotatePagesSync(doc, 90, { pages: [] })), [0, 0, 0, 0, 0])
  // A part with no pages copies nothing.
  assert.deepEqual(pagesOf(mergePdfsSync([{ data: doc, pages: [] }, other])), [0, 1])
  // Inputs that give no pages fail.
  await bothFail(mergePdfsSync, mergePdfs, [[]], INVALID_VALUE)
  await bothFail(mergePdfsSync, mergePdfs, [[{ data: doc, pages: [] }]], INVALID_VALUE)
})

// ---------------------------------------------------------------------------
// Argument checks
// ---------------------------------------------------------------------------

test('a page selection must have integer indices and valid ranges', async () => {
  for (const pages of [NaN, 1.5, Infinity, -Infinity, [0, 0.5]]) {
    await bothFail(selectPagesSync, selectPages, [doc, pages], { ...INVALID_VALUE, message: /integer page index/ })
  }
  for (const pages of [{ start: NaN }, { end: 1.5 }, { start: 0, end: -0.5 }]) {
    await bothFail(selectPagesSync, selectPages, [doc, pages], INVALID_VALUE)
  }
  for (const step of [0, NaN, Infinity, -Infinity, 1.5]) {
    await bothFail(selectPagesSync, selectPages, [doc, { step }], { ...INVALID_VALUE, message: /non-zero integer/ })
  }
  for (const pages of [
    undefined,
    null,
    '1',
    true,
    [[0]],
    ['0'],
    [null],
    new Set([0]),
    new Uint8Array([0]),
    new DataView(new ArrayBuffer(4)),
    new ArrayBuffer(4),
    { start: '0' },
    { end: true },
    { step: '1' },
  ]) {
    await bothFail(selectPagesSync, selectPages, [doc, pages], INVALID_TYPE)
    await bothFail(removePagesSync, removePages, [doc, pages], INVALID_TYPE)
  }
  // Values outside the document are clamped in a range.
  assert.deepEqual(pagesOf(selectPagesSync(doc, { start: -1e300, end: 1e300 })), [0, 1, 2, 3, 4])
  // An index outside the document fails with the index as given.
  await bothFail(selectPagesSync, selectPages, [doc, -20], { code: 'ERR_PDF_PAGE_INDEX', page: -20, pageCount: 5 })
  await bothFail(removePagesSync, removePages, [doc, [0, 5]], { code: 'ERR_PDF_PAGE_INDEX', page: 5, pageCount: 5 })
  const error = selectPages(doc, 7).catch((error) => error)
  assert.equal((await error).input, undefined)
})

test('mergePdfs checks its inputs and names the input of an error', async () => {
  const fail = (inputs, expected, options) => bothFail(mergePdfsSync, mergePdfs, [inputs, options], expected)
  for (const inputs of [undefined, null, doc, 'a.pdf', { data: doc }, new Set([doc])]) {
    await fail(inputs, INVALID_TYPE)
  }
  await fail([doc, 42], { ...INVALID_TYPE, input: 1 })
  await fail([doc, null], { ...INVALID_TYPE, input: 1 })
  await fail([doc, [doc]], { ...INVALID_TYPE, input: 1 })
  await fail([doc, {}], { ...INVALID_TYPE, input: 1, message: /inputs\[1\]\.data/ })
  await fail([doc, { data: 42 }], { ...INVALID_TYPE, input: 1 })
  await fail([doc, 'JVBERi0x'], { ...INVALID_VALUE, input: 1 })
  await fail([doc, { data: 'https://example.com/a.pdf' }], { ...INVALID_VALUE, input: 1 })
  await fail([doc, new URL('https://example.com/a.pdf')], { code: 'ERR_INVALID_URL_SCHEME', input: 1 })
  await fail([doc, { data: doc, pages: '1' }], { ...INVALID_TYPE, input: 1 })
  await fail([doc, { data: doc, pages: 0.5 }], { ...INVALID_VALUE, input: 1 })
  await fail([doc, { data: doc, rotate: '90' }], { ...INVALID_TYPE, input: 1 })
  await fail([doc, { data: doc, rotate: 45 }], { ...INVALID_VALUE, input: 1 })
  await fail([doc, { data: doc, rotate: 22.5 }], { ...INVALID_VALUE, input: 1 })
  await fail([doc, { data: doc, rotateMode: 'replace' }], { ...INVALID_VALUE, input: 1 })
  await fail([doc, { data: doc, rotateMode: 1 }], { ...INVALID_TYPE, input: 1 })
  await fail([doc, { data: doc, password: 1 }], { ...INVALID_TYPE, input: 1 })
  await fail([doc, { data: doc, outline: 1 }], { ...INVALID_TYPE, input: 1 })
  await fail([doc, { data: doc, outlines: 'yes' }], { ...INVALID_TYPE, input: 1 })
  await fail([doc, { data: doc, separate: 1 }], { ...INVALID_TYPE, input: 1 })
  await fail([doc, { data: doc, pages: 9 }], { code: 'ERR_PDF_PAGE_INDEX', input: 1, page: 9, pageCount: 5 })
  await fail([doc, Buffer.from('not a pdf')], { code: 'ERR_PDF_PARSE', input: 1 })
  await fail([doc, makeEncryptedPdf(1, { user: 's' })], { code: 'ERR_PDF_PASSWORD', input: 1 })
  await fail([doc, { data: makeEncryptedPdf(1, { user: 's' }), password: 'x' }], { code: 'ERR_PDF_PASSWORD', input: 1 })
  // A file that cannot be read: the input is the first part of its source.
  const missing = join(dir, 'missing.pdf')
  await fail([doc, missing, { data: missing, pages: 0 }], { code: 'ENOENT', path: missing, input: 1 })
  await fail([doc, pathToFileURL(missing)], { code: 'ENOENT', path: missing, input: 1 })
  // A file over the read budget (1 GiB) fails before it is read. The file is
  // sparse, so it uses no disk space. Windows writes the zeros of a sparse file.
  if (process.platform !== 'win32') {
    const huge = join(dir, 'huge.pdf')
    writeFileSync(huge, '')
    truncateSync(huge, 2 ** 30 + 1)
    await fail([doc, huge], { code: 'EFBIG', path: huge, input: 1 })
    await assert.rejects(selectPages(huge, 0), { code: 'EFBIG', path: huge })
    assert.throws(() => selectPagesSync(huge, 0), { code: 'EFBIG', path: huge })
    // A regular input keeps its result.
    assert.ok((await selectPages(doc, 0)).length > 0)
  }
})

test('mergePdfs checks its options', async () => {
  const fail = (options, expected) => bothFail(mergePdfsSync, mergePdfs, [[doc, other], options], expected)
  await fail('base', INVALID_TYPE)
  await fail({ base: '0' }, INVALID_TYPE)
  await fail({ base: 0.5 }, INVALID_VALUE)
  await fail({ base: NaN }, INVALID_VALUE)
  await fail({ base: 2 }, INVALID_VALUE)
  await fail({ base: -3 }, INVALID_VALUE)
  await fail({ formFields: 'merge' }, INVALID_VALUE)
  await fail({ formFields: true }, INVALID_TYPE)
  await fail({ pageLabels: 'no' }, INVALID_TYPE)
  await fail({ outlines: 0 }, INVALID_TYPE)
  await fail({ objectStreams: 'yes' }, INVALID_TYPE)
  await fail({ version: 1.7 }, INVALID_TYPE)
  await fail({ version: 'abc' }, INVALID_VALUE)
  await fail({ objectStreams: true, version: '1.4' }, INVALID_VALUE)
  // A negative base counts from the end.
  const plain = mergePdfsSync([other, doc], { base: -1, objectStreams: false })
  assert.equal(occurrences(plain, '(Doc)'), 1)
  for (const options of [undefined, null, {}, { base: null, formFields: 'join', pageLabels: false, unknown: 1 }]) {
    assert.equal(pagesOf(mergePdfsSync([doc, other], options)).length, 7)
  }
})

test('the write options set the layout and the version of the output', async () => {
  // Without a base document, the output has object streams by default.
  assert.ok(mergePdfsSync([doc]).includes('/ObjStm'))
  assert.ok(!mergePdfsSync([doc], { objectStreams: false }).includes('/ObjStm'))
  // With a base document, the output keeps the layout of the base document.
  assert.ok(!selectPagesSync(doc, {}).includes('/ObjStm'))
  assert.ok(selectPagesSync(doc, {}, { objectStreams: true }).includes('/ObjStm'))
  const old = selectPagesSync(doc, {}, { version: '1.4' })
  assert.equal(old.subarray(0, 8).toString('latin1'), '%PDF-1.4')
  assert.equal(readPdfInfoSync(old).version, '1.4')
  for (const [name, [sync, async]] of Object.entries(FUNCTIONS)) {
    const args = {
      selectPages: [doc, 0],
      removePages: [doc, 0],
      rotatePages: [doc, 90],
      splitPdf: [doc],
      mergePdfs: [[doc]],
    }[name]
    const withOptions = (options) => [...args, options]
    await bothFail(sync, async, withOptions({ version: '9.9' }), INVALID_VALUE)
    await bothFail(sync, async, withOptions({ objectStreams: 1 }), INVALID_TYPE)
    // mergePdfs takes the passwords in the parts.
    if (name !== 'mergePdfs') await bothFail(sync, async, withOptions({ password: 1 }), INVALID_TYPE)
    await bothFail(sync, async, withOptions(42), INVALID_TYPE)
    await bothFail(sync, async, withOptions([]), INVALID_TYPE)
  }
})

test('the functions that copy pages check formFields, outlines, and pageLabels', async () => {
  for (const [sync, async] of [FUNCTIONS.selectPages, FUNCTIONS.splitPdf]) {
    const args = sync === selectPagesSync ? [doc, 0] : [doc]
    await bothFail(sync, async, [...args, { formFields: 'merge' }], INVALID_VALUE)
    await bothFail(sync, async, [...args, { pageLabels: 1 }], INVALID_TYPE)
    await bothFail(sync, async, [...args, { outlines: 1 }], INVALID_TYPE)
  }
  assert.equal(occurrences(selectPagesSync(doc, {}, { outlines: false, objectStreams: false }), '(O 0)'), 0)
  assert.equal(occurrences(selectPagesSync(doc, {}, { outlines: true, objectStreams: false }), '(O 0)'), 1)
})

test('the page functions check the source and report file errors', async () => {
  const missing = join(dir, 'missing.pdf')
  for (const [name, [sync, async]] of Object.entries(FUNCTIONS)) {
    if (name === 'mergePdfs') continue
    const rest = { selectPages: [0], removePages: [0], rotatePages: [90], splitPdf: [] }[name]
    await bothFail(sync, async, [42, ...rest], INVALID_TYPE)
    await bothFail(sync, async, ['%PDF-1.7', ...rest], INVALID_VALUE)
    await bothFail(sync, async, [new URL('http://example.com/a.pdf'), ...rest], { code: 'ERR_INVALID_URL_SCHEME' })
    await bothFail(sync, async, [missing, ...rest], { code: 'ENOENT', path: missing })
    await bothFail(sync, async, [Buffer.from('nope'), ...rest], { code: 'ERR_PDF_PARSE' })
    await bothFail(sync, async, [makeEncryptedPdf(1, { user: 's' }), ...rest], { code: 'ERR_PDF_PASSWORD' })
    const error = await async(missing, ...rest).catch((error) => error)
    assert.equal(error.input, undefined)
    // Each kind of source.
    const path = join(dir, `${name}.pdf`)
    writeFileSync(path, doc)
    const expected = sync(doc, ...rest)
    for (const source of [path, pathToFileURL(path), new Uint8Array(doc).buffer, new Uint8Array(doc)]) {
      assert.deepEqual(await async(source, ...rest), expected, name)
      assert.deepEqual(sync(source, ...rest), expected, name)
    }
  }
})

test('the functions open an encrypted input with a password', async () => {
  const data = makeEncryptedPdf(3, { user: 'user', owner: 'owner' })
  for (const password of ['user', 'owner', Buffer.from('user')]) {
    assert.deepEqual(pagesOf(await both(selectPagesSync, selectPages, data, [2, 0], { password })), [2, 0])
    assert.deepEqual(pagesOf(await both(removePagesSync, removePages, data, 0, { password })), [1, 2])
    assert.deepEqual(rotationsOf(await both(rotatePagesSync, rotatePages, data, 90, { password })), [90, 90, 90])
    assert.deepEqual((await both(splitPdfSync, splitPdf, data, { password })).map(pagesOf), [[0], [1], [2]])
    assert.deepEqual(pagesOf(await both(mergePdfsSync, mergePdfs, [{ data, password }])), [0, 1, 2])
  }
  await bothFail(selectPagesSync, selectPages, [data, 0, { password: 'wrong' }], { code: 'ERR_PDF_PASSWORD' })
  await bothFail(splitPdfSync, splitPdf, [data, { password: new Uint8Array([1]) }], { code: 'ERR_PDF_PASSWORD' })
})

test('invalid page range objects cannot silently select every page', async () => {
  for (const pages of [{ from: 1, to: 2 }, { page: 1 }, { start: 1, stop: 2 }, [{ typo: 0 }]]) {
    await bothFail(selectPagesSync, selectPages, [doc, pages], INVALID_VALUE)
    await bothFail(removePagesSync, removePages, [doc, pages], INVALID_VALUE)
  }
  await bothFail(selectPagesSync, selectPages, [doc, new Date()], INVALID_TYPE)
  assert.deepEqual(pagesOf(selectPagesSync(doc, {})), [0, 1, 2, 3, 4])
  assert.deepEqual(pagesOf(selectPagesSync(doc, { __proto__: null, end: 2 })), [0, 1])
})
