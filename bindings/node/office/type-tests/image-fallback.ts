import type { XlsxImage, XlsxObject, XlsxSheet } from '../index.js'

declare const sheet: XlsxSheet
const image: XlsxImage = {
  kind: 'image',
  name: 'logo',
  anchor: 'B2',
  data: new Uint8Array(),
  mediaType: 'image/svg+xml',
  fallbackPng: new Uint8Array(),
}
sheet.putObject(image)
sheet.putImage({
  kind: 'image',
  name: 'logo',
  anchor: 'B2',
  data: new Uint8Array(),
  mediaType: 'image/svg+xml',
  fallbackPng: new Uint8Array(),
})
for (const object of sheet.objects) {
  if (object.kind === 'image') {
    const fallback: Uint8Array | undefined = object.fallbackPng
  }
}
const plain: XlsxObject = {
  kind: 'image',
  name: 'logo',
  anchor: 'B2',
  data: new Uint8Array(),
  mediaType: 'image/png',
}
