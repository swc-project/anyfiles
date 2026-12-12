import { Blob } from 'node:buffer'
import { detect, detectSync } from '../index.js'

void detect(new Blob(['%PDF-1.5']), { families: ['pdf'] })
// @ts-expect-error Blob reads are asynchronous.
detectSync(new Blob([]))
