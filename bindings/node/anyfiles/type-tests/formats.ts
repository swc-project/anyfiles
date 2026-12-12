import { supportedFormats } from '../index.js'
const extension: string = supportedFormats[0].extensions[0]
// @ts-expect-error The extensions array is frozen too.
supportedFormats[0].extensions.push(extension)
