import { formatCapabilitiesSync } from '../index.js'

declare const processor: object
const result = formatCapabilitiesSync(processor, 'pdf')
if (result?.family === 'pdf') {
  const id: 'pdf' = result.format
  // @ts-expect-error The result cannot be changed.
  result.sources.push('bytes')
}
