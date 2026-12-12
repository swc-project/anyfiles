import { formatSupport } from '../index.js'
// @ts-expect-error Each support record is frozen.
formatSupport[0].writeTags = true
