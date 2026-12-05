'use strict'

// Helpers that every anyformat Node.js package shares.

const { fileFunction, fileFunctionSync, streamFunction, toPath } = require('./input.js')

module.exports = { fileFunction, fileFunctionSync, streamFunction, toPath }
