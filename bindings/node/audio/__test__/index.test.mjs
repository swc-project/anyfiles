import assert from 'node:assert/strict'
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { test } from 'node:test'
import { pathToFileURL } from 'node:url'

import {
  DEFAULT_MAX_TAG_BYTES,
  detect,
  detectPrefixLenSync, detectSync,
  formatSupport,
  readAudioInfo,
  readAudioInfoFile,
  readAudioInfoFileSync,
  readAudioInfoSync,
  supportedFormats,
} from '../index.js'

const encoder = new TextEncoder()

test('detects a flac header', () => {
  const data = Buffer.from('fLaC\x00\x00\x00\x22', 'latin1')
  assert.deepEqual(detectSync(data), { format: 'flac', mimeType: 'audio/flac' })
})

test('accepts a Uint8Array', () => {
  const data = new Uint8Array(Buffer.from('fLaC\x00\x00\x00\x22', 'latin1'))
  assert.equal(detectSync(data)?.format, 'flac')
})

test('returns null for unknown data', () => {
  assert.equal(detectSync(encoder.encode('plain text')), null)
  assert.equal(detectSync(new Uint8Array()), null)
})

test('detect gives the result of detectSync on the thread pool', async () => {
  const data = Buffer.from('fLaC\x00\x00\x00\x22', 'latin1')
  const promise = detect(data)
  assert.ok(promise instanceof Promise)
  assert.deepEqual(await promise, detectSync(data))
  assert.equal(await detect(encoder.encode('plain text')), null)
  assert.equal(await detect(new Uint8Array()), null)
})

test('detect copies the input before it returns', async () => {
  const data = Buffer.from('fLaC\x00\x00\x00\x22', 'latin1')
  const promise = detect(data)
  data.fill(0)
  assert.equal((await promise)?.format, 'flac')
})

test('detection rejects non-byte data consistently', async () => {
  const expected = { name: 'TypeError', code: 'ERR_INVALID_ARG_TYPE', message: /"data"/ }
  await assert.rejects(detect('text'), expected)
  assert.throws(() => detectSync('text'), expected)
  assert.throws(() => detectPrefixLenSync('text'), expected)
})

test('lists supported formats', () => {
  assert.ok(supportedFormats().includes('flac'))
})

// ---------------------------------------------------------------------------
// readAudioInfo
// ---------------------------------------------------------------------------

function u32be(n) {
  return [(n >>> 24) & 0xff, (n >>> 16) & 0xff, (n >>> 8) & 0xff, n & 0xff]
}

function synchsafe(n) {
  return [(n >> 21) & 0x7f, (n >> 14) & 0x7f, (n >> 7) & 0x7f, n & 0x7f]
}

// An ID3v2.4 frame with UTF-8 text, or with raw data.
function frame(id, body) {
  const data = typeof body === 'string' ? [3, ...encoder.encode(body)] : body
  return [...encoder.encode(id), ...synchsafe(data.length), 0, 0, ...data]
}

// An MP3 file: an ID3v2.4 tag and 100 frames of MPEG-1 Layer III at
// 128 kbit/s and 44.1 kHz, 417 bytes each.
function mp3File() {
  const apic = [3, ...encoder.encode('image/png'), 0, 3, 0, 0x89, 0x50, 0x4e, 0x47]
  const frames = [
    frame('TIT2', 'Song'),
    frame('TPE1', 'A\0B'),
    frame('TRCK', '3/12'),
    frame('TDRC', '2024-05-01'),
    frame('APIC', apic),
  ].flat()
  const tag = [...encoder.encode('ID3'), 4, 0, 0, ...synchsafe(frames.length), ...frames]
  const audio = new Uint8Array(417 * 100)
  for (let i = 0; i < 100; i++) audio.set([0xff, 0xfb, 0x90, 0x44], i * 417)
  return Buffer.concat([Buffer.from(tag), audio])
}

// A FLAC file: 10 seconds at 44.1 kHz, 2 channels, 16 bits, and a Vorbis
// comment.
function flacFile() {
  const info = [0x10, 0, 0x10, 0, 0, 0, 0, 0, 0, 0, 0x0a, 0xc4, 0x42, 0xf0, ...u32be(441000), ...new Array(16).fill(0xab)]
  const comments = ['TITLE=Flac song', 'GENRE=Jazz'].map((c) => encoder.encode(c))
  const comment = [
    ...[4, 0, 0, 0],
    ...encoder.encode('test'),
    ...[comments.length, 0, 0, 0],
    ...comments.flatMap((c) => [c.length, 0, 0, 0, ...c]),
  ]
  return Buffer.from([
    ...encoder.encode('fLaC'),
    0x00, 0, 0, info.length, ...info,
    0x84, 0, 0, comment.length, ...comment,
    ...new Array(1000).fill(0),
  ])
}

test('readAudioInfoSync reads the stream and the tags of an MP3 file', () => {
  const info = readAudioInfoSync(mp3File())
  assert.equal(info.format, 'mp3')
  assert.equal(info.mimeType, 'audio/mpeg')
  assert.equal(info.codec, 'mp3')
  assert.equal(info.sampleRate, 44100)
  assert.equal(info.channels, 2)
  assert.equal(info.bitrate, 128000)
  assert.equal(info.durationExact, false)
  assert.equal(info.sampleFrames, null)
  assert.ok(Math.abs(info.duration - (41700 * 8) / 128000) < 1e-9)
  assert.equal(info.mpegVersion, '1')
  assert.equal(info.layer, 3)
  assert.equal(info.channelMode, 'joint-stereo')
  assert.equal(info.vbrHeader, null)
  assert.equal('md5' in info, false)
  assert.deepEqual(info.tags, {
    title: ['Song'],
    artist: ['A', 'B'],
    'track-number': ['3'],
    'track-total': ['12'],
    date: ['2024-05-01'],
  })
  assert.deepEqual(Object.keys(info.tags), ['title', 'artist', 'track-number', 'track-total', 'date'])
  assert.equal(info.common.title, 'Song')
  assert.equal(info.common.artist, 'A')
  assert.equal(info.common.trackNumber, 3)
  assert.equal(info.common.year, 2024)
  assert.equal(info.common.album, null)
  assert.deepEqual(info.pictures, [
    { pictureType: 'front-cover', mimeType: 'image/png', description: '', size: 4, data: null },
  ])
  assert.equal(info.tagBlocks.length, 1)
  assert.equal(info.tagBlocks[0].kind, 'id3v2')
  assert.equal(info.tagBlocks[0].version, '2.4')
  assert.deepEqual(info.tagBlocks[0].entries[1], { key: 'TPE1', values: ['A', 'B'] })
})

test('readAudioInfo gives the result of readAudioInfoSync on the thread pool', async () => {
  for (const data of [mp3File(), flacFile()]) {
    const promise = readAudioInfo(data)
    assert.ok(promise instanceof Promise)
    assert.deepEqual(await promise, readAudioInfoSync(data))
  }
})

test('readAudioInfo reads FLAC details', () => {
  const info = readAudioInfoSync(flacFile())
  assert.equal(info.format, 'flac')
  assert.equal(info.duration, 10)
  assert.equal(info.durationExact, true)
  assert.equal(info.sampleFrames, 441000)
  assert.equal(info.bitsPerSample, 16)
  assert.equal(info.md5, 'ab'.repeat(16))
  assert.equal('mpegVersion' in info, false)
  assert.deepEqual(info.tags, { title: ['Flac song'], genre: ['Jazz'] })
})

test('readAudioInfo applies the options', async () => {
  const data = mp3File()
  const selected = await readAudioInfo(data, { tags: false, pictureIndex: 0 })
  assert.deepEqual(selected.tags, {})
  assert.deepEqual(selected.tagBlocks, [])
  assert.deepEqual([...selected.pictures[0].data], [0x89, 0x50, 0x4e, 0x47])
  assert.equal(readAudioInfoSync(data, { pictureIndex: 1 }).pictures[0].data, null)
  for (const pictureIndex of [-1, 0.5, 2 ** 32, NaN]) {
    assert.throws(() => readAudioInfoSync(data, { pictureIndex }), { code: 'ERR_INVALID_ARG_VALUE' })
  }
  const withData = readAudioInfoSync(data, { pictures: 'data' })
  assert.ok(Buffer.isBuffer(withData.pictures[0].data))
  assert.deepEqual([...withData.pictures[0].data], [0x89, 0x50, 0x4e, 0x47])
  assert.deepEqual(readAudioInfoSync(data, { pictures: 'none' }).pictures, [])
  const noTags = readAudioInfoSync(data, { tags: false })
  assert.deepEqual(noTags.tags, {})
  assert.deepEqual(noTags.tagBlocks, [])
  assert.equal(noTags.common.title, null)
  const exact = readAudioInfoSync(data, { duration: 'exact' })
  assert.equal(exact.durationExact, true)
  assert.equal(exact.sampleFrames, 115200)
  // Null and undefined options have their default values.
  assert.deepEqual(readAudioInfoSync(data, { pictures: null, duration: undefined }), readAudioInfoSync(data))
  assert.throws(() => readAudioInfoSync(data, { maxTagBytes: 10 }), { code: 'ERR_AUDIO_LIMIT', format: 'mp3' })
  assert.throws(() => readAudioInfoSync(data, { formats: ['flac'] }), {
    code: 'ERR_UNSUPPORTED_FORMAT',
    format: 'mp3',
  })
  await assert.rejects(readAudioInfo(data, { formats: ['wav'] }), { code: 'ERR_UNSUPPORTED_FORMAT' })
})

test('readAudioInfo checks the arguments', async () => {
  const data = mp3File()
  assert.throws(() => readAudioInfoSync(data, { pictures: 'all' }), {
    code: 'ERR_INVALID_ARG_VALUE',
    message: `options.pictures must be 'none', 'info', or 'data', not "all"`,
  })
  assert.throws(() => readAudioInfoSync(data, { duration: 'slow' }), { code: 'ERR_INVALID_ARG_VALUE' })
  assert.throws(() => readAudioInfoSync(data, { formats: ['mp4'] }), { code: 'ERR_INVALID_ARG_VALUE' })
  assert.throws(() => readAudioInfoSync(data, { maxTagBytes: -1 }), { code: 'ERR_INVALID_ARG_VALUE' })
  assert.throws(() => readAudioInfoSync(data, { maxTagBytes: 1.5 }), { code: 'ERR_INVALID_ARG_VALUE' })
  assert.throws(() => readAudioInfoSync(data, { tags: 'yes' }), { code: 'ERR_INVALID_ARG_TYPE' })
  assert.throws(() => readAudioInfoSync(data, { formats: 'mp3' }), { code: 'ERR_INVALID_ARG_TYPE' })
  assert.throws(() => readAudioInfoSync(data, 'options'), { code: 'ERR_INVALID_ARG_TYPE' })
  assert.throws(() => readAudioInfoSync('data'), { code: 'ERR_INVALID_ARG_TYPE' })
  await assert.rejects(readAudioInfo('data'), { code: 'ERR_INVALID_ARG_TYPE' })
  await assert.rejects(readAudioInfo(data, { pictures: 'all' }), { code: 'ERR_INVALID_ARG_VALUE' })
})

test('readAudioInfo reports files that it cannot read', async () => {
  assert.throws(() => readAudioInfoSync(encoder.encode('plain text')), (error) => {
    assert.equal(error.code, 'ERR_UNSUPPORTED_FORMAT')
    assert.equal(error.format, undefined)
    return true
  })
  assert.throws(() => readAudioInfoSync(Buffer.from('MThd\0\0\0\x06', 'latin1')), {
    code: 'ERR_AUDIO_DECODE',
    format: 'midi',
  })
  const truncated = flacFile().subarray(0, 20)
  await assert.rejects(readAudioInfo(truncated), { code: 'ERR_AUDIO_DECODE', format: 'flac' })
})

test('readAudioInfoFile gives the result of readAudioInfo', async () => {
  const dir = mkdtempSync(join(tmpdir(), 'anyfiles-audio-'))
  try {
    const path = join(dir, 'song.mp3')
    const data = mp3File()
    writeFileSync(path, data)
    const expected = readAudioInfoSync(data)
    assert.deepEqual(await readAudioInfoFile(path), expected)
    assert.deepEqual(readAudioInfoFileSync(pathToFileURL(path)), expected)
    assert.deepEqual(await readAudioInfoFile(path, { tags: false }), readAudioInfoSync(data, { tags: false }))
    const missing = join(dir, 'missing.mp3')
    await assert.rejects(readAudioInfoFile(missing), { code: 'ENOENT', path: missing })
    assert.throws(() => readAudioInfoFileSync(missing), { code: 'ENOENT', path: missing })
    await assert.rejects(readAudioInfoFile(path, { formats: ['flac'] }), { code: 'ERR_UNSUPPORTED_FORMAT' })
    await assert.rejects(readAudioInfoFile(42), { code: 'ERR_INVALID_ARG_TYPE' })
  } finally {
    rmSync(dir, { recursive: true, force: true })
  }
})

test('lists the operations of each format', () => {
  assert.deepEqual(
    formatSupport.map((support) => support.format),
    supportedFormats(),
  )
  const mp3 = formatSupport.find((support) => support.format === 'mp3')
  assert.deepEqual(mp3, { format: 'mp3', mimeType: 'audio/mpeg', readInfo: true, writeTags: false })
  assert.equal(formatSupport.find((support) => support.format === 'midi').readInfo, true)
  assert.ok(Object.isFrozen(formatSupport))
  assert.equal(DEFAULT_MAX_TAG_BYTES, 64 * 1024 * 1024)
})

test('reads ADTS, AMR and MIDI properties without decoding', async () => {
  const aac = await readAudioInfo(Buffer.from('fff15080011ffc00', 'hex'))
  assert.equal(aac.codec, 'aac')
  assert.equal(aac.sampleRate, 44100)
  assert.equal(aac.channels, 2)
  const amr = readAudioInfoSync(Buffer.concat([Buffer.from('#!AMR\n'), Buffer.alloc(13)]))
  assert.equal(amr.codec, 'amr-nb')
  assert.equal(amr.duration, 0.02)
  const midi = readAudioInfoSync(Buffer.from('4d546864000000060000000100604d54726b0000000460ff2f00', 'hex'))
  assert.equal(midi.duration, 0.5)
  assert.equal(midi.codec, null)
})
