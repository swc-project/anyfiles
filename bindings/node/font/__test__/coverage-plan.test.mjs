import assert from 'node:assert/strict'
import { test } from 'node:test'
import { openFont, planFontCoverage, planFontCoverageSync } from '../index.js'

const fixture = new URL('../../../../crates/anyfiles_font/tests/fixtures/web.ttf', import.meta.url)

test('plan nominal coverage and pass the missing sample to another font', async () => {
  const sample = { text: '한😄A?A😄' }
  const plan = await planFontCoverage(await openFont(fixture), sample)
  assert.deepEqual(plan, {
    ranges: [[65, 65], [0xd55c, 0xd55c]], unicodeRange: 'U+0041, U+D55C',
    missingCodePoints: [63, 0x1f604], fallbackText: '😄?😄',
  })
  assert.deepEqual(planFontCoverageSync(fixture, sample), plan)
  assert.equal(planFontCoverageSync(fixture, { text: plan.fallbackText }).unicodeRange, null)
  await assert.rejects(planFontCoverage(fixture, {}), TypeError)
  assert.throws(() => planFontCoverageSync(fixture, { text: '\ud800' }), RangeError)
})
