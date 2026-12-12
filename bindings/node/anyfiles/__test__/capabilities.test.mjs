import assert from 'node:assert/strict'
import { test } from 'node:test'
import { formatCapabilitiesSync, supportedFormats } from '../index.js'

test('query the processor, not just the detector', () => {
  assert.equal(new Set(supportedFormats.map(f => f.format)).size, supportedFormats.length)
  const archive = { supportedFormats: () => ['zip', 'gzip'], openArchive() {} }
  const gzip = formatCapabilitiesSync(archive, 'gzip')
  assert.equal(gzip.detect, true)
  assert.equal(gzip.readInfo, false)
  assert.deepEqual(gzip.sources, [])
  const tar = formatCapabilitiesSync(archive, 'tar.gz')
  assert.equal(tar.detect, false)
  assert.equal(tar.create, true)
  assert.ok(Object.isFrozen(tar) && Object.isFrozen(tar.sources))
  assert.equal(formatCapabilitiesSync(archive, 'xlsx'), null)
  assert.equal(formatCapabilitiesSync(archive, 'unknown'), null)
  const image = { supportedFormats: () => ['png'], formatSupport: [{ format: 'png', readInfo: true, decode: true }] }
  assert.ok(formatCapabilitiesSync(image, 'png').decode)
  assert.ok(!formatCapabilitiesSync(image, 'png').encode)
  const pdf = { isPdf() {}, readPdfInfo() {} }
  assert.ok(formatCapabilitiesSync(pdf, 'pdf').edit)
  const video = { supportedFormats: () => ['mp4', 'avi'] }
  assert.ok(!formatCapabilitiesSync(video, 'mp4').readInfo)
  video.readVideoInfo = () => {}
  assert.ok(formatCapabilitiesSync(video, 'mp4').readInfo)
  assert.ok(!formatCapabilitiesSync(video, 'avi').readInfo)
})
