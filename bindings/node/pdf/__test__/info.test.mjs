import assert from 'node:assert/strict'
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { after, test } from 'node:test'
import { pathToFileURL } from 'node:url'

import { parsePageRanges, readPdfInfo, readPdfInfoSync } from '../index.js'
import { makeEncryptedPdf, makePdf, pageNumbers } from './build-pdf.mjs'

const dir = mkdtempSync(join(tmpdir(), 'anyfiles-pdf-info-'))
after(() => rmSync(dir, { recursive: true, force: true }))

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

// Calls the synchronous and the asynchronous form, and checks that they
// give the same result.
async function both(sync, async, ...args) {
  const promise = async(...args)
  assert.ok(promise instanceof Promise)
  const result = await promise
  assert.deepEqual(sync(...args), result)
  return result
}

// Checks that the synchronous form throws and the asynchronous form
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

const INVALID_TYPE = { name: 'TypeError', code: 'ERR_INVALID_ARG_TYPE' }
const INVALID_VALUE = { code: 'ERR_INVALID_ARG_VALUE' }

test('readPdfInfo reads the version, the pages, and their boxes', async () => {
  const data = makePdf(3, { version: '1.6', rotations: [90, undefined, -90], heights: [200, 50, 300] })
  const info = await both(readPdfInfoSync, readPdfInfo, data)
  assert.equal(info.version, '1.6')
  assert.equal(info.pageCount, 3)
  assert.equal(info.pages.length, 3)
  assert.equal(info.encrypted, false)
  assert.equal(info.repaired, false)
  assert.deepEqual(pageNumbers(info), [0, 1, 2])
  const box = { x: 0, y: 0, width: 100, height: 200 }
  assert.deepEqual(info.pages[0], {
    width: 200,
    height: 100,
    rotation: 90,
    mediaBox: box,
    cropBox: box,
    bleedBox: box,
    trimBox: box,
    artBox: box,
    userUnit: 1,
    definedBoxes: ['media'],
  })
  assert.equal(info.pages[1].width, 101)
  assert.equal(info.pages[1].height, 50)
  assert.equal(info.pages[1].rotation, 0)
  assert.equal(info.pages[2].rotation, 270)
})

test('readPdfInfo reads a document with no pages', async () => {
  const info = await both(readPdfInfoSync, readPdfInfo, makePdf(0))
  assert.equal(info.pageCount, 0)
  assert.deepEqual(info.pages, [])
})

test('readPdfInfo accepts each kind of source', async () => {
  const data = makePdf(2)
  const path = join(dir, 'two.pdf')
  writeFileSync(path, data)
  const copy = new Uint8Array(data)
  const arrayBuffer = data.buffer.slice(data.byteOffset, data.byteOffset + data.length)
  for (const source of [data, copy, arrayBuffer, path, pathToFileURL(path)]) {
    const info = await both(readPdfInfoSync, readPdfInfo, source)
    assert.equal(info.pageCount, 2)
  }
  await inDirectory(dir, async () => {
    assert.equal(readPdfInfoSync('two.pdf').pageCount, 2)
    assert.equal((await readPdfInfo('./two.pdf')).pageCount, 2)
  })
})

test('readPdfInfo reads a view of a part of a buffer', async () => {
  const data = makePdf(1)
  const padded = new Uint8Array(data.length + 20)
  padded.set(data, 10)
  const view = padded.subarray(10, 10 + data.length)
  assert.equal(readPdfInfoSync(view).pageCount, 1)
  assert.equal((await readPdfInfo(view)).pageCount, 1)
})

test('the asynchronous form copies the buffer before it returns', async () => {
  const data = makePdf(2)
  const promise = readPdfInfo(data)
  data.fill(0)
  assert.equal((await promise).pageCount, 2)
  const arrayBuffer = makePdf(3).buffer
  const view = new Uint8Array(arrayBuffer)
  const fromArrayBuffer = readPdfInfo(arrayBuffer)
  view.fill(0)
  assert.equal((await fromArrayBuffer).pageCount, 3)
})

test('a string that is not a path fails with a hint', async () => {
  const cases = [
    ['%PDF-1.7\n...', /fs\.readFile/],
    ['JVBERi0xLjcK', /Buffer\.from\(text, 'base64'\)/],
    ['data:application/pdf;base64,JVBERi0x', /text\.indexOf\(','\)/],
    ['DATA:application/pdf;base64,JVBERi0x', /text\.indexOf\(','\)/],
    ['http://example.com/a.pdf', /fetch\(url\)/],
    ['https://example.com/a.pdf', /fetch\(url\)/],
  ]
  for (const [text, hint] of cases) {
    await bothFail(readPdfInfoSync, readPdfInfo, [text], { ...INVALID_VALUE, message: hint })
    await bothFail(readPdfInfoSync, readPdfInfo, [text], { message: /pathToFileURL/ })
  }
})

test('./ or a file URL passes a path that starts with a rejected prefix', { skip: process.platform === 'win32' }, async () => {
  const data = makePdf(1)
  for (const name of ['%PDF-a.pdf', 'JVBER.pdf', 'data:a.pdf']) {
    writeFileSync(join(dir, name), data)
    await inDirectory(dir, async () => {
      assert.equal(readPdfInfoSync(`./${name}`).pageCount, 1)
      assert.equal((await readPdfInfo(`./${name}`)).pageCount, 1)
    })
    assert.equal(readPdfInfoSync(pathToFileURL(join(dir, name))).pageCount, 1)
  }
  mkdirSync(join(dir, 'http:'), { recursive: true })
  writeFileSync(join(dir, 'http:', 'a.pdf'), data)
  await inDirectory(dir, async () => {
    assert.equal(readPdfInfoSync('./http://a.pdf').pageCount, 1)
  })
})

test('a URL with another scheme fails with ERR_INVALID_URL_SCHEME', async () => {
  for (const url of ['https://example.com/a.pdf', 'data:application/pdf;base64,JVBERi0x']) {
    await bothFail(readPdfInfoSync, readPdfInfo, [new URL(url)], { code: 'ERR_INVALID_URL_SCHEME' })
  }
})

test('a source of a wrong type fails with ERR_INVALID_ARG_TYPE', async () => {
  for (const value of [undefined, null, 42, true, {}, [], new Uint16Array(4), new DataView(new ArrayBuffer(4))]) {
    await bothFail(readPdfInfoSync, readPdfInfo, [value], INVALID_TYPE)
  }
})

test('a file that cannot be read fails with its errno name and path', async () => {
  const path = join(dir, 'missing.pdf')
  await bothFail(readPdfInfoSync, readPdfInfo, [path], { code: 'ENOENT', path })
  await bothFail(readPdfInfoSync, readPdfInfo, [''], { code: 'ENOENT' })
  const error = await readPdfInfo(path).catch((error) => error)
  assert.equal(error.input, undefined)
  // The stack of a rejection shows the call.
  assert.match(error.stack, /info\.test\.mjs/)
})

test('a directory fails with EISDIR', { skip: process.platform === 'win32' }, async () => {
  await bothFail(readPdfInfoSync, readPdfInfo, [dir], { code: 'EISDIR', path: dir })
})

test('data that is not a PDF file fails with ERR_PDF_PARSE', async () => {
  for (const data of [Buffer.from('plain text'), new Uint8Array(), Buffer.from('%PDF-1.7\nbroken')]) {
    await bothFail(readPdfInfoSync, readPdfInfo, [data], { code: 'ERR_PDF_PARSE' })
  }
  const error = await readPdfInfo(Buffer.from('x')).catch((error) => error)
  assert.ok(error instanceof Error)
  assert.equal(error.input, undefined)
})

test('readPdfInfo opens an encrypted file with a password', async () => {
  const data = makeEncryptedPdf(2, { user: 'secret', owner: 'boss' })
  await bothFail(readPdfInfoSync, readPdfInfo, [data], { code: 'ERR_PDF_PASSWORD' })
  await bothFail(readPdfInfoSync, readPdfInfo, [data, { password: 'wrong' }], { code: 'ERR_PDF_PASSWORD' })
  for (const password of ['secret', 'boss', Buffer.from('secret'), new TextEncoder().encode('boss')]) {
    const info = await both(readPdfInfoSync, readPdfInfo, data, { password })
    assert.equal(info.encrypted, true)
    assert.equal(info.pageCount, 2)
  }
  // A file with only an owner password opens without a password.
  const ownerOnly = makeEncryptedPdf(1)
  assert.equal(readPdfInfoSync(ownerOnly).encrypted, true)
  // A password for a file that is not encrypted is ignored.
  assert.equal(readPdfInfoSync(makePdf(1), { password: 'x' }).encrypted, false)
})

test('the example: ask for a password only when the file needs one', async () => {
  const data = makeEncryptedPdf(1, { user: 'secret' })
  const ask = async () => 'secret'
  let password
  try {
    await readPdfInfo(data)
  } catch (e) {
    if (e.code !== 'ERR_PDF_PASSWORD') throw e
    password = await ask()
  }
  assert.equal(password, 'secret')
  assert.equal((await readPdfInfo(data, { password })).pageCount, 1)
})

test('readPdfInfo checks its options', async () => {
  const data = makePdf(1)
  for (const options of [undefined, null, {}, { password: null }, { password: undefined }, { unknown: 1 }]) {
    assert.equal(readPdfInfoSync(data, options).pageCount, 1)
  }
  await bothFail(readPdfInfoSync, readPdfInfo, [data, 'secret'], INVALID_TYPE)
  await bothFail(readPdfInfoSync, readPdfInfo, [data, { password: 42 }], {
    ...INVALID_TYPE,
    message: /"options\.password" property/,
  })
  await bothFail(readPdfInfoSync, readPdfInfo, [data, { password: new ArrayBuffer(2) }], INVALID_TYPE)
})

test('parsePageRanges gives the compact results of the specification', () => {
  const cases = {
    3: [2],
    z: [-1],
    N: [-1],
    r2: [-2],
    '2-5': [{ start: 1, end: 5 }],
    '2 to 5': [{ start: 1, end: 5 }],
    '1to3': [{ start: 0, end: 3 }],
    '5-2': [{ start: 4, end: 0, step: -1 }],
    '3-1': [{ start: 2, end: null, step: -1 }],
    '3-': [{ start: 2 }],
    '3-z': [{ start: 2 }],
    '-4': [{ end: 4 }],
    'z-1': [{ start: -1, end: null, step: -1 }],
    'z-3': [{ start: -1, end: 1, step: -1 }],
    'r3-r1': [{ start: -3 }],
    'r1-r3': [{ start: -1, end: -4, step: -1 }],
    '1-r2': [{ start: 0, end: -1 }],
    'r2-1': [{ start: -2, end: null, step: -1 }],
    all: [{}],
    ALL: [{}],
    '1-z': [{ start: 0 }],
    '1-z:odd': [{ step: 2 }],
    '1-z:even': [{ start: 1, step: 2 }],
    'z-1:even': [{ start: -2, end: null, step: -2 }],
    'r1-z:even': [],
    '1-10,x3-4': [{ start: 0, end: 2 }, { start: 4, end: 10 }],
    '1-9,3:even': [{ start: 1, end: 9, step: 2 }, 2],
    '1-z,x3-4': [{ start: 0, end: 2 }, { start: 4 }],
    '1-z,xr1': [{ start: 0, end: -1 }],
    '1-3, 5, 8-': [{ start: 0, end: 3 }, 4, { start: 7 }],
    '1-1000000000,x5': [{ start: 0, end: 4 }, { start: 5, end: 1000000000 }],
  }
  for (const [text, expected] of Object.entries(cases)) {
    assert.deepEqual(parsePageRanges(text), expected, text)
    assert.deepEqual(parsePageRanges(text, null), expected, text)
    assert.deepEqual(parsePageRanges(text, {}), expected, text)
  }
})

test('parsePageRanges with pageCount gives the pages of qpdf', () => {
  assert.deepEqual(parsePageRanges('5,7-9,12:odd', { pageCount: 15 }), [4, 7, 11])
  assert.deepEqual(parsePageRanges('4-10,x7-9,12-8,xr5', { pageCount: 15 }), [3, 4, 5, 9, 11, 9, 8, 7])
  assert.deepEqual(parsePageRanges('all', { pageCount: 0 }), [])
  assert.deepEqual(parsePageRanges('1-z,x5-r2', { pageCount: 5 }), [0, 1, 2])
  assert.deepEqual(parsePageRanges('3-r2', { pageCount: 6 }), [2, 3, 4])
  const result = parsePageRanges('1-3', { pageCount: 3 })
  assert.ok(Array.isArray(result))
  assert.ok(result.every((item) => typeof item === 'number'))
})

test('parsePageRanges keeps repeated groups in order and bounds their total length', () => {
  assert.deepEqual(parsePageRanges('all,all', { pageCount: 3 }), [0, 1, 2, 0, 1, 2])
  assert.throws(() => parsePageRanges(Array(5000).fill('all').join(','), { pageCount: 2 ** 20 }), INVALID_VALUE)
  assert.throws(() => parsePageRanges(Array(5).fill('all').join(','), { pageCount: 2 ** 20 }), INVALID_VALUE)
  // The error does not change the result of a small selection in the same process.
  assert.deepEqual(parsePageRanges('2,all', { pageCount: 3 }), [1, 0, 1, 2])
  assert.throws(() => parsePageRanges('all,all,13', { pageCount: 12 }), { code: 'ERR_PDF_PAGE_INDEX', page: 12 })
})

test('parsePageRanges reports a page outside the document', () => {
  assert.throws(() => parsePageRanges('13', { pageCount: 12 }), {
    code: 'ERR_PDF_PAGE_INDEX',
    page: 12,
    pageCount: 12,
  })
  assert.throws(() => parsePageRanges('r20', { pageCount: 15 }), {
    code: 'ERR_PDF_PAGE_INDEX',
    page: -20,
    pageCount: 15,
  })
})

test('parsePageRanges rejects text that is not valid', () => {
  for (const text of ['', '   ', '1,,3', '1,3,', '1:odd,3', 'x3', '0', 'r0', '1-0', 'abc', '1:', '1:odd:even']) {
    assert.throws(() => parsePageRanges(text), INVALID_VALUE, JSON.stringify(text))
  }
})

test('parsePageRanges asks for pageCount when the result depends on it', () => {
  for (const text of ['3-r2', '1-z,x5-r2', '1-z,3:odd']) {
    assert.throws(() => parsePageRanges(text), INVALID_VALUE, text)
    assert.doesNotThrow(() => parsePageRanges(text, { pageCount: 10 }), text)
  }
})

test('parsePageRanges checks its arguments', () => {
  for (const text of [undefined, null, 3, ['1'], Buffer.from('1')]) {
    assert.throws(() => parsePageRanges(text), INVALID_TYPE)
  }
  assert.throws(() => parsePageRanges('1', 10), INVALID_TYPE)
  assert.throws(() => parsePageRanges('1', { pageCount: '10' }), INVALID_TYPE)
  for (const pageCount of [-1, 1.5, NaN, Infinity, 2 ** 20 + 1]) {
    assert.throws(() => parsePageRanges('1', { pageCount }), INVALID_VALUE, String(pageCount))
  }
  assert.deepEqual(parsePageRanges('1', { pageCount: 2 ** 20 }), [0])
  assert.deepEqual(parsePageRanges('1', { pageCount: null }), [0])
})
