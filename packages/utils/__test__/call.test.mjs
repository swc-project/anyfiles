import assert from 'node:assert/strict'
import { test } from 'node:test'

import { wrap } from '../index.js'

test('an asynchronous wrapper keeps the error stack when there are no frames', async () => {
  const limit = Error.stackTraceLimit
  Error.stackTraceLimit = 0
  try {
    const wrapped = wrap(async () => {
      throw new Error('invalid data')
    }, true)
    await assert.rejects(wrapped(), (error) => {
      assert.equal(error.stack, 'Error: invalid data')
      assert.equal(error.message, 'invalid data')
      return true
    })
  } finally {
    Error.stackTraceLimit = limit
  }
})

test('an asynchronous wrapper gives the error the frames of the call', async () => {
  const wrapped = wrap(async () => {
    throw new Error('invalid data')
  }, true)
  async function callerOfWrapped() {
    await wrapped()
  }
  await assert.rejects(callerOfWrapped(), (error) => {
    assert.ok(error.stack.startsWith('Error: invalid data\n'))
    assert.ok(error.stack.includes('callerOfWrapped'))
    assert.equal(error.message, 'invalid data')
    return true
  })
})

test('a synchronous wrapper does not change the error', () => {
  const failure = new Error('invalid data')
  const stack = failure.stack
  const wrapped = wrap(() => {
    throw failure
  }, false)
  assert.throws(wrapped, (error) => error === failure && error.stack === stack)
})
