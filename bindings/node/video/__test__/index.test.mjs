import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { open } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { Readable } from 'node:stream'
import { ReadableStream } from 'node:stream/web'
import { describe, test } from 'node:test'
import { fileURLToPath, pathToFileURL } from 'node:url'

import {
  DEFAULT_MAX_HEADER_BYTES,
  DEFAULT_PROBE_SIZE,
  detect,
  detectSync,
  formatSupport,
  readVideoInfo,
  readVideoInfoFile,
  readVideoInfoFileSync,
  readVideoInfoSource,
  readVideoInfoStream,
  readVideoInfoSync,
  supportedFormats,
} from '../index.js'

const encoder = new TextEncoder()

test('detects a webm header', () => {
  const data = Buffer.from('\x1a\x45\xdf\xa3\x9f\x42\x82\x84webm', 'latin1')
  assert.deepEqual(detectSync(data), { format: 'webm', mimeType: 'video/webm' })
})

test('accepts a Uint8Array', () => {
  const data = new Uint8Array(Buffer.from('\x1a\x45\xdf\xa3\x9f\x42\x82\x84webm', 'latin1'))
  assert.equal(detectSync(data)?.format, 'webm')
})

test('returns null for unknown data', () => {
  assert.equal(detectSync(encoder.encode('plain text')), null)
  assert.equal(detectSync(new Uint8Array()), null)
})

test('detect gives the result of detectSync on the thread pool', async () => {
  const data = Buffer.from('\x1a\x45\xdf\xa3\x9f\x42\x82\x84webm', 'latin1')
  const promise = detect(data)
  assert.ok(promise instanceof Promise)
  assert.deepEqual(await promise, detectSync(data))
  assert.equal(await detect(encoder.encode('plain text')), null)
  assert.equal(await detect(new Uint8Array()), null)
})

test('detect copies the input before it returns', async () => {
  const data = Buffer.from('\x1a\x45\xdf\xa3\x9f\x42\x82\x84webm', 'latin1')
  const promise = detect(data)
  data.fill(0)
  assert.equal((await promise)?.format, 'webm')
})

test('detect rejects an argument of a wrong type', async () => {
  const promise = detect('text')
  assert.ok(promise instanceof Promise)
  await assert.rejects(promise)
})

test('lists supported formats', () => {
  assert.ok(supportedFormats().includes('webm'))
})

// ---------------------------------------------------------------------------
// readVideoInfo
// ---------------------------------------------------------------------------

// The fixtures are 1-second clips of the FFmpeg 7.0.2 `testsrc` (160x120,
// 25 fps) and `sine` (440 Hz, 48 kHz) sources:
//
//   -c:v libx264 -preset veryfast -b:v 200k -pix_fmt yuv420p
//   -c:a aac -b:a 64k -ac 2
//
// - h264-aac.mp4: with `-movflags +faststart -metadata title="anyfiles sample"
//   -metadata creation_time=2024-05-06T07:08:09.123Z`.
// - fragmented.mp4: with `-g 10 -movflags frag_keyframe+empty_moov+default_base_moof`.
// - vp9-opus.webm: `-c:v libvpx-vp9 -pix_fmt yuv420p -b:v 200k -deadline
//   realtime -cpu-used 8 -c:a libopus -b:a 48k` (the audio is mono).
// - h264-aac.m2ts: with `-f mpegts -mpegts_m2ts_mode 1`.
//
// The expected values are the values of `ffprobe -show_streams -show_format`
// and, for `variableFrameRate`, of MediaInfo 26.

const fixture = (name) => new URL(`fixtures/${name}`, import.meta.url)
const fixturePath = (name) => fileURLToPath(fixture(name))
const fixtureData = (name) => readFileSync(fixture(name))

const PNG = Buffer.from('89504e470d0a1a0a0000000d494844520000000100000001080600000000', 'hex')
const FLAC = Buffer.from('fLaC\x00\x00\x00\x22', 'latin1')
const UNKNOWN = Buffer.from('plain text that is not a video file')

const DETECTED_PNG = { family: 'image', format: 'png', mimeType: 'image/png' }

// A source that reads `data`, and counts its reads.
function bufferSource(data, extra = {}) {
  const source = {
    size: data.length,
    reads: 0,
    read(offset, length) {
      source.reads++
      return data.subarray(offset, offset + length)
    },
    ...extra,
  }
  return source
}

// An async iterable of chunks of `data`. `state.returned` becomes true when
// the reader calls `return()`.
function chunks(data, size, state = {}) {
  return {
    [Symbol.asyncIterator]() {
      let offset = 0
      return {
        async next() {
          if (offset >= data.length) return { done: true, value: undefined }
          const value = data.subarray(offset, offset + size)
          offset += size
          return { done: false, value }
        },
        async return() {
          state.returned = true
          return { done: true, value: undefined }
        },
      }
    },
  }
}

// Every read function, as a function of the bytes of a file. `name` is the
// name of a fixture or of a file in the temporary directory.
const READERS = {
  readVideoInfo: (data, options) => readVideoInfo(data, options),
  readVideoInfoSync: async (data, options) => readVideoInfoSync(data, options),
  readVideoInfoSource: (data, options) => readVideoInfoSource(bufferSource(data), options),
  'readVideoInfoSource (Blob)': (data, options) => readVideoInfoSource(new Blob([data]), options),
  'readVideoInfoStream (ReadableStream)': (data, options) => readVideoInfoStream(new Blob([data]).stream(), options),
  'readVideoInfoStream (Readable)': (data, options) => readVideoInfoStream(Readable.from([data]), options),
}

test('lists the format support', () => {
  assert.ok(Object.isFrozen(formatSupport))
  assert.deepEqual(
    formatSupport.map((support) => support.format),
    ['mp4', 'mov', '3gp', 'webm', 'mkv', 'avi', 'flv', 'ts', 'mpg'],
  )
  for (const support of formatSupport) {
    assert.ok(Object.isFrozen(support))
    assert.deepEqual(Object.keys(support), ['format', 'mimeType', 'longName', 'readInfo'])
    assert.equal(typeof support.readInfo, 'boolean')
    assert.ok(support.longName.length > 0)
  }
  const mov = formatSupport.find((support) => support.format === 'mov')
  assert.deepEqual(mov, { format: 'mov', mimeType: 'video/quicktime', longName: 'QuickTime / MOV', readInfo: mov.readInfo })
  assert.equal(formatSupport.find((support) => support.format === 'ts').longName, 'MPEG-TS (MPEG-2 Transport Stream)')
})

test('exports the default limits', () => {
  assert.equal(DEFAULT_MAX_HEADER_BYTES, 268435456)
  assert.equal(DEFAULT_PROBE_SIZE, 5000000)
})

for (const [name, read] of Object.entries(READERS)) {
  test(`${name} rejects a file of another family with its detected format`, async () => {
    await assert.rejects(read(PNG), (error) => {
      assert.ok(error instanceof Error)
      assert.equal(error.code, 'ERR_UNSUPPORTED_FORMAT')
      assert.deepEqual(error.detected, DETECTED_PNG)
      assert.equal('format' in error, false)
      return true
    })
    await assert.rejects(read(FLAC), {
      code: 'ERR_UNSUPPORTED_FORMAT',
      detected: { family: 'audio', format: 'flac', mimeType: 'audio/flac' },
    })
  })

  test(`${name} rejects unknown data with detected null`, async () => {
    await assert.rejects(read(UNKNOWN), { code: 'ERR_UNSUPPORTED_FORMAT', detected: null })
    await assert.rejects(read(new Uint8Array(0)), { code: 'ERR_UNSUPPORTED_FORMAT', detected: null })
  })

  test(`${name} rejects a video format that is not in formats`, async () => {
    await assert.rejects(read(fixtureData('h264-aac.mp4'), { formats: ['webm'] }), {
      code: 'ERR_UNSUPPORTED_FORMAT',
      format: 'mp4',
      detected: null,
    })
  })
}

test('the file functions reject a file of another family', async () => {
  const path = fileURLToPath(new URL('../package.json', import.meta.url))
  await assert.rejects(readVideoInfoFile(path), { code: 'ERR_UNSUPPORTED_FORMAT', detected: null })
  assert.throws(() => readVideoInfoFileSync(pathToFileURL(path)), { code: 'ERR_UNSUPPORTED_FORMAT', detected: null })
})

test('the file functions report errors of the file system', async () => {
  const missing = fileURLToPath(new URL('fixtures/missing.mp4', import.meta.url))
  await assert.rejects(readVideoInfoFile(missing), { code: 'ENOENT', path: missing })
  assert.throws(() => readVideoInfoFileSync(missing), { code: 'ENOENT', path: missing })
})

// Windows does not open a directory as a file: it reports EACCES.
test('the file functions report a directory', { skip: process.platform === 'win32' }, async () => {
  await assert.rejects(readVideoInfoFile(tmpdir()), { code: 'EISDIR' })
  assert.throws(() => readVideoInfoFileSync(tmpdir()), { code: 'EISDIR' })
})

test('the file functions reject a URL that is not a file: URL', async () => {
  const url = new URL('https://example.com/video.mp4')
  await assert.rejects(readVideoInfoFile(url), { name: 'TypeError', code: 'ERR_INVALID_ARG_VALUE' })
  assert.throws(() => readVideoInfoFileSync(url), { name: 'TypeError', code: 'ERR_INVALID_ARG_VALUE' })
  await assert.rejects(readVideoInfoFile(url.href), { name: 'TypeError', code: 'ERR_INVALID_ARG_VALUE' })
  assert.throws(() => readVideoInfoFileSync('HTTP://example.com/a.mp4'), { code: 'ERR_INVALID_ARG_VALUE' })
})

test('readVideoInfo copies the input before it returns', async () => {
  const data = Buffer.from(PNG)
  const promise = readVideoInfo(data)
  data.fill(0)
  await assert.rejects(promise, { code: 'ERR_UNSUPPORTED_FORMAT', detected: DETECTED_PNG })
})

test('the errors of the async functions have the stack frames of the call', async () => {
  const error = await readVideoInfo(PNG).catch((error) => error)
  assert.match(error.stack, /index\.test\.mjs/)
})

const TYPE_ERROR = { name: 'TypeError', code: 'ERR_INVALID_ARG_TYPE' }
const VALUE_ERROR = { code: 'ERR_INVALID_ARG_VALUE' }

test('the read functions reject an input of a wrong type', async () => {
  assert.throws(() => readVideoInfoSync('text'), TYPE_ERROR)
  assert.throws(() => readVideoInfoSync(new ArrayBuffer(8)), TYPE_ERROR)
  await assert.rejects(readVideoInfo('text'), TYPE_ERROR)
  assert.throws(() => readVideoInfoFileSync(1), TYPE_ERROR)
  await assert.rejects(readVideoInfoFile(null), TYPE_ERROR)
  await assert.rejects(readVideoInfoSource(null), TYPE_ERROR)
  await assert.rejects(readVideoInfoSource({ size: 10 }), TYPE_ERROR)
  await assert.rejects(readVideoInfoSource(PNG), TYPE_ERROR)
  await assert.rejects(readVideoInfoStream(PNG), TYPE_ERROR)
  await assert.rejects(readVideoInfoStream({}), TYPE_ERROR)
})

test('the read functions reject options of a wrong type or value', async () => {
  const cases = [
    ['options', 'text', TYPE_ERROR],
    ['formats', { formats: 'mp4' }, TYPE_ERROR],
    ['formats', { formats: ['mp5'] }, VALUE_ERROR],
    ['tags', { tags: 1 }, TYPE_ERROR],
    ['chapters', { chapters: 'yes' }, TYPE_ERROR],
    ['attachmentData', { attachmentData: 1 }, TYPE_ERROR],
    ['firstPackets', { firstPackets: 0 }, TYPE_ERROR],
    ['scan', { scan: 'true' }, TYPE_ERROR],
    ['probeSize', { probeSize: '1' }, TYPE_ERROR],
    ['probeSize', { probeSize: -1 }, VALUE_ERROR],
    ['probeSize', { probeSize: 1.5 }, VALUE_ERROR],
    ['maxHeaderBytes', { maxHeaderBytes: Number.NaN }, VALUE_ERROR],
    ['maxHeaderBytes', { maxHeaderBytes: 2 ** 60 }, VALUE_ERROR],
  ]
  for (const [, options, expected] of cases) {
    assert.throws(() => readVideoInfoSync(PNG, options), expected)
    assert.throws(() => readVideoInfoFileSync(fixturePath('h264-aac.mp4'), options), expected)
    await assert.rejects(readVideoInfo(PNG, options), expected)
    await assert.rejects(readVideoInfoFile(fixturePath('h264-aac.mp4'), options), expected)
    await assert.rejects(readVideoInfoSource(bufferSource(PNG), options), expected)
    await assert.rejects(readVideoInfoSource(new Blob([PNG]), options), expected)
    await assert.rejects(readVideoInfoStream(chunks(PNG, 4), options), expected)
  }
  await assert.rejects(readVideoInfo(PNG, { signal: 'abort' }), TYPE_ERROR)
  // Null options have their default values.
  await assert.rejects(readVideoInfo(PNG, { formats: null, probeSize: null, signal: null }), {
    code: 'ERR_UNSUPPORTED_FORMAT',
  })
})

test('readVideoInfoSource checks the size and the block size of a source', async () => {
  const read = () => PNG
  await assert.rejects(readVideoInfoSource({ size: '10', read }), TYPE_ERROR)
  await assert.rejects(readVideoInfoSource({ blockSize: '10', read }), TYPE_ERROR)
  await assert.rejects(readVideoInfoSource({ size: -1, read }), VALUE_ERROR)
  await assert.rejects(readVideoInfoSource({ size: 1.5, read }), VALUE_ERROR)
  await assert.rejects(readVideoInfoSource({ blockSize: 0, read }), VALUE_ERROR)
  await assert.rejects(readVideoInfoSource({ blockSize: 2 ** 40, read }), VALUE_ERROR)
  await assert.rejects(readVideoInfoSource({ size: null, blockSize: 4096, read }), {
    code: 'ERR_UNSUPPORTED_FORMAT',
    detected: DETECTED_PNG,
  })
})

test('readVideoInfoSource accepts a synchronous or an asynchronous read that returns more bytes', async () => {
  const data = Buffer.concat([PNG, Buffer.alloc(100)])
  const sync = { read: () => data }
  const async = { size: data.length, read: async (offset) => data.subarray(offset) }
  for (const source of [sync, async]) {
    await assert.rejects(readVideoInfoSource(source), { code: 'ERR_UNSUPPORTED_FORMAT', detected: DETECTED_PNG })
  }
})

test('readVideoInfoSource asks for aligned blocks of blockSize', async () => {
  const calls = []
  const source = {
    blockSize: 8192,
    read(offset, length) {
      calls.push([offset, length])
      return PNG.subarray(offset, offset + length)
    },
  }
  await assert.rejects(readVideoInfoSource(source), { code: 'ERR_UNSUPPORTED_FORMAT' })
  assert.ok(calls.length > 0)
  for (const [offset, length] of calls) {
    assert.equal(offset % 8192, 0)
    assert.ok(length >= 8192)
  }
})

test('an error of source.read passes through unchanged', async () => {
  const error = new TypeError('the network is down')
  await assert.rejects(
    readVideoInfoSource({
      read() {
        throw error
      },
    }),
    (thrown) => thrown === error && thrown.code === undefined,
  )
  await assert.rejects(readVideoInfoSource({ read: async () => Promise.reject(error) }), (thrown) => thrown === error)
  // A value that is not an Error also passes through.
  await assert.rejects(readVideoInfoSource({ read: () => Promise.reject('text') }), (thrown) => thrown === 'text')
  const stack = error.stack
  await readVideoInfoSource({ read: () => Promise.reject(error) }).catch(() => {})
  assert.equal(error.stack, stack)
})

test('readVideoInfoSource rejects a read result that is not a Uint8Array', async () => {
  await assert.rejects(readVideoInfoSource({ read: () => 'text' }), TYPE_ERROR)
  await assert.rejects(readVideoInfoSource({ read: async () => new ArrayBuffer(8) }), TYPE_ERROR)
})

test('an error of the stream passes through unchanged', async () => {
  const error = new Error('the upload was cut')
  async function* broken() {
    yield PNG.subarray(0, 4)
    throw error
  }
  await assert.rejects(readVideoInfoStream(broken()), (thrown) => thrown === error)
  const stream = new ReadableStream({
    start(controller) {
      controller.error(error)
    },
  })
  await assert.rejects(readVideoInfoStream(stream), (thrown) => thrown === error)
})

test('readVideoInfoStream rejects chunks that are not Uint8Array objects', async () => {
  await assert.rejects(readVideoInfoStream(Readable.from(['text'], { objectMode: true })), TYPE_ERROR)
})

test('readVideoInfoStream stops reading a stream when it has the result', async () => {
  // A stream that does not end.
  let pulls = 0
  let canceled = false
  const stream = new ReadableStream({
    pull(controller) {
      pulls++
      controller.enqueue(pulls === 1 ? PNG : new Uint8Array(1024))
    },
    cancel() {
      canceled = true
    },
  })
  await assert.rejects(readVideoInfoStream(stream), { code: 'ERR_UNSUPPORTED_FORMAT', detected: DETECTED_PNG })
  await new Promise((resolve) => setImmediate(resolve))
  assert.ok(canceled)
  assert.ok(pulls < 1000)

  const state = {}
  await assert.rejects(readVideoInfoStream(chunks(PNG, 3, state)), { code: 'ERR_UNSUPPORTED_FORMAT' })
  await new Promise((resolve) => setImmediate(resolve))
  assert.equal(state.returned, true)
})

test('the async functions reject with the reason of an aborted signal', async () => {
  const reason = new Error('stop')
  const signal = AbortSignal.abort(reason)
  const isReason = (thrown) => thrown === reason
  await assert.rejects(readVideoInfo(PNG, { signal }), isReason)
  await assert.rejects(readVideoInfoFile(fixturePath('h264-aac.mp4'), { signal }), isReason)
  await assert.rejects(readVideoInfoSource(bufferSource(PNG), { signal }), isReason)
  await assert.rejects(readVideoInfoSource(new Blob([PNG]), { signal }), isReason)
  const state = {}
  await assert.rejects(readVideoInfoStream(chunks(PNG, 4, state), { signal }), isReason)
})

test('an abort stops a pending read of a source', async () => {
  const controller = new AbortController()
  let calls = 0
  const promise = readVideoInfoSource(
    {
      read() {
        calls++
        controller.abort()
        // A read that never ends.
        return new Promise(() => {})
      },
    },
    { signal: controller.signal },
  )
  await assert.rejects(promise, { name: 'AbortError' })
  assert.equal(calls, 1)
})

test('an abort fails a read that the native code sends after the abort', async () => {
  const data = fixtureData('h264-aac.mp4')
  const controller = new AbortController()
  let lateReads = 0
  let calls = 0
  const source = {
    size: data.length,
    blockSize: 4096,
    read(offset, length) {
      calls++
      if (controller.signal.aborted) {
        lateReads++
        // A read that never ends.
        return new Promise(() => {})
      }
      if (calls === 1) {
        // Abort after the native thread got the first block and sent the
        // next read, but before that read gets to JavaScript.
        let next = Promise.resolve()
        for (let i = 0; i < 10; i++) next = next.then(() => {})
        next.then(() => {
          const end = Date.now() + 200
          while (Date.now() < end) {}
          controller.abort()
        })
        return data.subarray(offset, offset + length)
      }
      return new Promise(() => {})
    },
  }
  await assert.rejects(readVideoInfoSource(source, { signal: controller.signal }), { name: 'AbortError' })
  await new Promise((resolve) => setTimeout(resolve, 50))
  assert.equal(lateReads, 0)
})

test('an abort stops a pending read of a stream and cancels the stream', async () => {
  let canceled = false
  const stream = new ReadableStream({
    pull() {
      // A stream that never gives a chunk.
      return new Promise(() => {})
    },
    cancel() {
      canceled = true
    },
  })
  const promise = readVideoInfoStream(stream, { signal: AbortSignal.timeout(50) })
  await assert.rejects(promise, { name: 'TimeoutError' })
  await new Promise((resolve) => setImmediate(resolve))
  assert.ok(canceled)
})

test('a read that uses the thread pool does not block the parser', async () => {
  // The parser runs on its own thread. Many reads at once that use the
  // thread pool (`fs`) end even when they are more than the pool threads.
  const handle = await open(fixturePath('h264-aac.mp4'))
  try {
    const { size } = await handle.stat()
    const source = {
      size,
      async read(offset, length) {
        const buffer = Buffer.alloc(Math.min(length, size - offset))
        await handle.read(buffer, 0, buffer.length, offset)
        return buffer
      },
    }
    const results = await Promise.allSettled(
      Array.from({ length: 16 }, () => readVideoInfoSource(source, { formats: ['webm'] })),
    )
    for (const result of results) {
      assert.equal(result.status, 'rejected')
      assert.equal(result.reason.code, 'ERR_UNSUPPORTED_FORMAT')
    }
  } finally {
    await handle.close()
  }
})

test('an abort during a read of a fixture rejects with the reason', async () => {
  const data = fixtureData('h264-aac.mp4')
  const controller = new AbortController()
  const source = {
    size: data.length,
    async read(offset, length) {
      controller.abort()
      return data.subarray(offset, offset + length)
    },
  }
  await assert.rejects(readVideoInfoSource(source, { signal: controller.signal }), { name: 'AbortError' })
})

// ---------------------------------------------------------------------------
// readVideoInfo with demuxers
//
// These tests read the fixtures. They need the demuxers of the formats.
// ---------------------------------------------------------------------------

const rational = (numerator, denominator) => ({ numerator, denominator })

// Checks that `actual` has the values of `expected`. Other keys of `actual`
// are not checked.
function assertFields(actual, expected, path = 'info') {
  for (const [key, value] of Object.entries(expected)) {
    if (value !== null && typeof value === 'object' && !Array.isArray(value)) {
      assert.ok(actual[key] !== null && typeof actual[key] === 'object', `${path}.${key} is an object`)
      assertFields(actual[key], value, `${path}.${key}`)
    } else if (typeof value === 'number' && !Number.isInteger(value)) {
      assert.ok(Math.abs(actual[key] - value) < 1e-6, `${path}.${key}: ${actual[key]} != ${value}`)
    } else {
      assert.deepEqual(actual[key], value, `${path}.${key}`)
    }
  }
}

const STREAM_KEYS = [
  'index',
  'id',
  'kind',
  'codec',
  'codecLongName',
  'codecTag',
  'codecString',
  'profile',
  'level',
  'levelIdc',
  'timeBase',
  'startTime',
  'startPts',
  'duration',
  'durationTs',
  'bitrate',
  'frameCount',
  'size',
  'language',
  'languageTag',
  'title',
  'disposition',
  'encrypted',
  'attachment',
  'tags',
]
const VIDEO_KEYS = [
  'width',
  'height',
  'displayWidth',
  'displayHeight',
  'sampleAspectRatio',
  'displayAspectRatio',
  'rotation',
  'mirrored',
  'frameRate',
  'frameRateRational',
  'baseFrameRate',
  'guessedFrameRate',
  'variableFrameRate',
  'bitDepth',
  'chromaSubsampling',
  'pixelFormat',
  'colorPrimaries',
  'colorTransfer',
  'colorSpace',
  'colorRange',
  'hdrFormats',
  'masteringDisplay',
  'contentLightLevel',
  'dolbyVision',
  'tier',
  'hasBFrames',
  'interlaced',
  'fieldOrder',
  'hasAlpha',
  'closedCaptions',
  'stereo3d',
  'spherical',
]
const AUDIO_KEYS = ['sampleRate', 'channels', 'channelLayout', 'bitsPerSample']
const INFO_KEYS = [
  'format',
  'formatLongName',
  'mimeType',
  'codecs',
  'size',
  'truncated',
  'duration',
  'durationExact',
  'startTime',
  'bitrate',
  'streams',
  'video',
  'audio',
  'tags',
  'creationTime',
  'modificationTime',
  'location',
  'timecode',
  'chapters',
]
const MP4_KEYS = [
  'majorBrand',
  'minorVersion',
  'compatibleBrands',
  'fastStart',
  'fragmented',
  'allFragmentsRead',
  'timescale',
]
const MATROSKA_KEYS = ['docType', 'docTypeVersion', 'muxingApp', 'writingApp']

// Checks the keys of the result and of its streams: the keys of the types in
// index.d.ts, and no others.
function assertShape(info) {
  const extra = { mp4: MP4_KEYS, mov: MP4_KEYS, '3gp': MP4_KEYS, webm: MATROSKA_KEYS, mkv: MATROSKA_KEYS }
  assert.deepEqual(Object.keys(info).sort(), [...INFO_KEYS, ...(extra[info.format] ?? [])].sort())
  for (const stream of info.streams) {
    const kind = { video: VIDEO_KEYS, audio: AUDIO_KEYS }
    assert.deepEqual(Object.keys(stream).sort(), [...STREAM_KEYS, ...(kind[stream.kind] ?? [])].sort())
    assert.equal(Object.getPrototypeOf(stream.tags), Object.prototype)
  }
  assert.equal(info.video, info.streams.find((stream) => stream === info.video) ?? null)
  assert.equal(info.audio, info.streams.find((stream) => stream === info.audio) ?? null)
  // The result is plain data.
  assert.doesNotThrow(() => JSON.stringify(info))
}

const EXPECTED = {
  'h264-aac.mp4': {
    format: 'mp4',
    formatLongName: 'QuickTime / MOV',
    mimeType: 'video/mp4',
    codecs: 'avc1.64000c,mp4a.40.2',
    size: 18562,
    truncated: false,
    duration: 1,
    durationExact: true,
    startTime: 0,
    bitrate: 148496,
    creationTime: '2024-05-06T07:08:09.000Z',
    modificationTime: '2024-05-06T07:08:09.000Z',
    location: null,
    timecode: null,
    chapters: [],
    majorBrand: 'isom',
    minorVersion: 512,
    compatibleBrands: ['isom', 'iso2', 'avc1', 'mp41'],
    fastStart: true,
    fragmented: false,
    allFragmentsRead: true,
    timescale: 1000,
    tags: {
      major_brand: 'isom',
      minor_version: '512',
      compatible_brands: 'isomiso2avc1mp41',
      creation_time: '2024-05-06T07:08:09.000000Z',
      title: 'anyfiles sample',
      encoder: 'Lavf61.1.100',
    },
    streams: {
      0: {
        index: 0,
        id: 1,
        kind: 'video',
        codec: 'h264',
        codecLongName: 'H.264 / AVC / MPEG-4 AVC / MPEG-4 part 10',
        codecTag: 'avc1',
        codecString: 'avc1.64000c',
        profile: 'High',
        level: '1.2',
        levelIdc: 12,
        timeBase: rational(1, 12800),
        startTime: 0,
        startPts: 0,
        duration: 1,
        durationTs: 12800,
        bitrate: 67816,
        frameCount: 25,
        size: 8477,
        language: 'und',
        languageTag: null,
        title: null,
        encrypted: false,
        attachment: null,
        disposition: { default: true, attachedPicture: false },
        tags: {
          creation_time: '2024-05-06T07:08:09.000000Z',
          language: 'und',
          handler_name: 'VideoHandler',
          vendor_id: '[0][0][0][0]',
          encoder: 'Lavc61.3.100 libx264',
        },
        width: 160,
        height: 120,
        displayWidth: 160,
        displayHeight: 120,
        sampleAspectRatio: rational(1, 1),
        displayAspectRatio: rational(4, 3),
        rotation: 0,
        mirrored: false,
        frameRate: 25,
        frameRateRational: rational(25, 1),
        baseFrameRate: rational(25, 1),
        guessedFrameRate: rational(25, 1),
        variableFrameRate: false,
        bitDepth: 8,
        chromaSubsampling: '4:2:0',
        pixelFormat: 'yuv420p',
        hdrFormats: [],
        masteringDisplay: null,
        contentLightLevel: null,
        dolbyVision: null,
        tier: null,
        hasBFrames: true,
        interlaced: false,
        fieldOrder: 'progressive',
        closedCaptions: false,
        stereo3d: null,
        spherical: null,
      },
      1: {
        index: 1,
        id: 2,
        kind: 'audio',
        codec: 'aac',
        codecLongName: 'AAC (Advanced Audio Coding)',
        codecTag: 'mp4a',
        codecString: 'mp4a.40.2',
        profile: 'LC',
        timeBase: rational(1, 48000),
        startTime: 0,
        startPts: 0,
        duration: 1,
        durationTs: 48000,
        bitrate: 62577,
        frameCount: 48,
        size: 7989,
        language: 'und',
        disposition: { default: true },
        tags: {
          creation_time: '2024-05-06T07:08:09.000000Z',
          language: 'und',
          handler_name: 'SoundHandler',
          vendor_id: '[0][0][0][0]',
        },
        sampleRate: 48000,
        channels: 2,
        channelLayout: 'stereo',
        bitsPerSample: null,
      },
    },
  },
  'fragmented.mp4': {
    format: 'mp4',
    mimeType: 'video/mp4',
    size: 21969,
    duration: 1.08,
    durationExact: true,
    startTime: 0,
    bitrate: 162733,
    majorBrand: 'iso5',
    minorVersion: 512,
    compatibleBrands: ['iso5', 'iso6', 'mp41'],
    fragmented: true,
    allFragmentsRead: true,
    tags: { major_brand: 'iso5', minor_version: '512', compatible_brands: 'iso5iso6mp41', encoder: 'Lavf61.1.100' },
    streams: {
      0: {
        kind: 'video',
        codec: 'h264',
        profile: 'High',
        levelIdc: 12,
        timeBase: rational(1, 12800),
        startTime: 0.08,
        startPts: 1024,
        duration: 1,
        durationTs: 12800,
        bitrate: 91576,
        frameCount: 25,
        size: 11447,
        width: 160,
        height: 120,
        frameRate: 25,
        frameRateRational: rational(25, 1),
        baseFrameRate: rational(25, 1),
        variableFrameRate: false,
      },
      1: {
        kind: 'audio',
        codec: 'aac',
        timeBase: rational(1, 48000),
        duration: 1.08,
        durationTs: 51840,
        bitrate: 59178,
        frameCount: 48,
        size: 7989,
        sampleRate: 48000,
        channels: 2,
      },
    },
  },
  'vp9-opus.webm': {
    format: 'webm',
    formatLongName: 'Matroska / WebM',
    mimeType: 'video/webm',
    size: 22283,
    duration: 1.008,
    durationExact: true,
    startTime: -0.007,
    bitrate: 176849,
    docType: 'webm',
    docTypeVersion: 4,
    muxingApp: 'Lavf61.1.100',
    writingApp: 'Lavf61.1.100',
    tags: { ENCODER: 'Lavf61.1.100' },
    creationTime: null,
    streams: {
      0: {
        index: 0,
        id: 1,
        kind: 'video',
        codec: 'vp9',
        codecLongName: 'Google VP9',
        codecTag: 'V_VP9',
        profile: 'Profile 0',
        timeBase: rational(1, 1000),
        startTime: 0,
        startPts: 0,
        duration: 1,
        language: null,
        languageTag: null,
        tags: { ENCODER: 'Lavc61.3.100 libvpx-vp9', DURATION: '00:00:01.000000000' },
        width: 160,
        height: 120,
        sampleAspectRatio: rational(1, 1),
        displayAspectRatio: rational(4, 3),
        frameRate: 25,
        frameRateRational: rational(25, 1),
        baseFrameRate: rational(25, 1),
        variableFrameRate: false,
        bitDepth: 8,
        chromaSubsampling: '4:2:0',
        pixelFormat: 'yuv420p',
        colorRange: 'tv',
        hasBFrames: false,
        fieldOrder: 'progressive',
      },
      1: {
        index: 1,
        id: 2,
        kind: 'audio',
        codec: 'opus',
        codecTag: 'A_OPUS',
        codecString: 'opus',
        timeBase: rational(1, 1000),
        startTime: -0.007,
        startPts: -7,
        duration: 1.008,
        tags: { ENCODER: 'Lavc61.3.100 libopus', DURATION: '00:00:01.008000000' },
        sampleRate: 48000,
        channels: 1,
        channelLayout: 'mono',
        bitsPerSample: null,
      },
    },
  },
  'h264-aac.m2ts': {
    format: 'ts',
    formatLongName: 'MPEG-TS (MPEG-2 Transport Stream)',
    mimeType: 'video/mp2t',
    size: 24576,
    duration: 1.021333,
    durationExact: false,
    startTime: 1.458667,
    bitrate: 192501,
    streams: {
      0: {
        index: 0,
        id: 0x1011,
        kind: 'video',
        codec: 'h264',
        profile: 'High',
        level: '1.2',
        levelIdc: 12,
        timeBase: rational(1, 90000),
        startTime: 1.48,
        startPts: 133200,
        width: 160,
        height: 120,
        sampleAspectRatio: rational(1, 1),
        frameRate: 25,
        frameRateRational: rational(25, 1),
        baseFrameRate: rational(25, 1),
        // MediaInfo: no container rule; x264 writes fixed_frame_rate_flag 0.
        variableFrameRate: true,
        pixelFormat: 'yuv420p',
        hasBFrames: true,
        fieldOrder: 'progressive',
      },
      1: {
        index: 1,
        id: 0x1100,
        kind: 'audio',
        codec: 'aac',
        profile: 'LC',
        timeBase: rational(1, 90000),
        startTime: 1.458667,
        startPts: 131280,
        sampleRate: 48000,
        channels: 2,
        channelLayout: 'stereo',
      },
    },
  },
}

function assertExpected(info, expected) {
  const { streams, ...fields } = expected
  assertFields(info, fields)
  assert.equal(info.streams.length, Object.keys(streams).length)
  for (const [index, stream] of Object.entries(streams)) {
    assertFields(info.streams[index], stream, `info.streams[${index}]`)
  }
  assertShape(info)
}

// The read functions that read only the first fragment of a fragmented MP4.
const FIRST_FRAGMENT_ONLY = new Set([
  'readVideoInfoSource',
  'readVideoInfoStream (ReadableStream)',
  'readVideoInfoStream (Readable)',
])

describe('with demuxers', () => {
  for (const [name, expected] of Object.entries(EXPECTED)) {
    test(`readVideoInfoFile reads ${name} as ffprobe`, async () => {
      const info = await readVideoInfoFile(fixturePath(name))
      assertExpected(info, expected)
      assert.equal(info.video, info.streams[0])
      assert.equal(info.audio, info.streams[1])
    })

    test(`every read function gives the same result for ${name}`, async () => {
      const data = fixtureData(name)
      const reference = readVideoInfoFileSync(fixture(name))
      for (const [reader, read] of Object.entries(READERS)) {
        const info = await read(data)
        // A source and a stream read only the first fragment of a
        // fragmented MP4 file.
        if (name === 'fragmented.mp4' && FIRST_FRAGMENT_ONLY.has(reader)) {
          assert.equal(info.allFragmentsRead, false, reader)
          continue
        }
        assert.deepEqual(info, reference, reader)
      }
    })
  }

  test('the tags keep the order of the file', () => {
    const info = readVideoInfoFileSync(fixturePath('h264-aac.mp4'))
    assert.deepEqual(Object.keys(info.tags), [
      'major_brand',
      'minor_version',
      'compatible_brands',
      'creation_time',
      'title',
      'encoder',
    ])
    assert.deepEqual(Object.keys(info.streams[0].tags), [
      'creation_time',
      'language',
      'handler_name',
      'vendor_id',
      'encoder',
    ])
  })

  test('tags: false gives empty tags', () => {
    const info = readVideoInfoFileSync(fixturePath('vp9-opus.webm'), { tags: false })
    assert.deepEqual(info.tags, {})
    for (const stream of info.streams) assert.deepEqual(stream.tags, {})
  })

  test('formats accepts the listed formats', () => {
    assert.equal(readVideoInfoFileSync(fixturePath('h264-aac.mp4'), { formats: ['mov', 'mp4'] }).format, 'mp4')
    assert.throws(() => readVideoInfoFileSync(fixturePath('vp9-opus.webm'), { formats: ['mkv'] }), {
      code: 'ERR_UNSUPPORTED_FORMAT',
      format: 'webm',
    })
  })

  test('firstPackets: false keeps the values of the container headers', () => {
    const info = readVideoInfoFileSync(fixturePath('h264-aac.mp4'), { firstPackets: false })
    assertFields(info.streams[0], { width: 160, height: 120, frameRateRational: rational(25, 1), closedCaptions: null })
    const ts = readVideoInfoFileSync(fixturePath('h264-aac.m2ts'), { firstPackets: false })
    assert.equal(ts.streams[0].width, null)
    assert.equal(ts.streams[0].frameRate, null)
  })

  test('scan reads every fragment of a source', async () => {
    const data = fixtureData('fragmented.mp4')
    const info = await readVideoInfoSource(bufferSource(data), { scan: true })
    assert.equal(info.allFragmentsRead, true)
    assert.equal(info.streams[0].frameCount, 25)
  })

  test('a fast-start MP4 file needs few reads of a source', async () => {
    const source = bufferSource(fixtureData('h264-aac.mp4'))
    await readVideoInfoSource(source)
    assert.ok(source.reads >= 1 && source.reads <= 4, `${source.reads} reads`)
  })

  test('readVideoInfoStream skips forward through small chunks and calls return()', async () => {
    for (const name of Object.keys(EXPECTED)) {
      if (name === 'fragmented.mp4') continue
      const state = {}
      const info = await readVideoInfoStream(chunks(fixtureData(name), 1000, state))
      assert.deepEqual(info, readVideoInfoFileSync(fixturePath(name)), name)
      await new Promise((resolve) => setImmediate(resolve))
      assert.equal(state.returned, true, name)
    }
  })
})
