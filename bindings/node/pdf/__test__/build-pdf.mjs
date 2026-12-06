// Builders of small PDF files for the tests of the page functions.

import { createCipheriv, createHash } from 'node:crypto'

// Writes a PDF file with a classic cross-reference table. `objects[i]` is
// the text between `obj` and `endobj` of object i + 1. `trailer` holds the
// entries of the trailer other than `/Size`.
export function pdfFile(objects, { version = '1.7', trailer = '/Root 1 0 R' } = {}) {
  const parts = [Buffer.from(`%PDF-${version}\n%\xe2\xe3\xcf\xd3\n`, 'latin1')]
  let length = parts[0].length
  const offsets = []
  objects.forEach((body, index) => {
    offsets.push(length)
    const part = Buffer.concat([Buffer.from(`${index + 1} 0 obj\n`), Buffer.from(body, 'latin1'), Buffer.from('\nendobj\n')])
    parts.push(part)
    length += part.length
  })
  let xref = `xref\n0 ${objects.length + 1}\n0000000000 65535 f \n`
  for (const offset of offsets) xref += `${String(offset).padStart(10, '0')} 00000 n \n`
  xref += `trailer\n<< /Size ${objects.length + 1} ${trailer} >>\nstartxref\n${length}\n%%EOF\n`
  parts.push(Buffer.from(xref))
  return Buffer.concat(parts)
}

// Makes a PDF file with `count` pages. Page i has a media box of width
// `100 + i` (and height 200, or `heights[i]`), so a test can tell the pages
// apart with `readPdfInfo`. `rotations[i]` is the `/Rotate` of page i.
// `title` adds a document information dictionary, and `outline` adds an
// outline item for each page with the title `<outline> <i>`.
export function makePdf(count, { version = '1.7', heights = [], rotations = [], title, outline, trailer = '' } = {}) {
  const objects = []
  const pageIds = []
  for (let index = 0; index < count; index++) pageIds.push(3 + index)
  let next = 3 + count
  const extra = []
  let catalog = '/Type /Catalog /Pages 2 0 R'
  let info = ''
  if (title !== undefined) {
    info = ` /Info ${next} 0 R`
    extra.push(`<< /Title (${title}) >>`)
    next += 1
  }
  if (outline !== undefined && count > 0) {
    const root = next
    const first = root + 1
    catalog += ` /Outlines ${root} 0 R`
    extra.push(`<< /Type /Outlines /First ${first} 0 R /Last ${first + count - 1} 0 R /Count ${count} >>`)
    for (let index = 0; index < count; index++) {
      const id = first + index
      const links = [
        index > 0 ? `/Prev ${id - 1} 0 R` : '',
        index < count - 1 ? `/Next ${id + 1} 0 R` : '',
      ].join(' ')
      extra.push(`<< /Title (${outline} ${index}) /Parent ${root} 0 R ${links} /Dest [${pageIds[index]} 0 R /Fit] >>`)
    }
  }
  objects.push(`<< ${catalog} >>`)
  objects.push(`<< /Type /Pages /Kids [${pageIds.map((id) => `${id} 0 R`).join(' ')}] /Count ${count} >>`)
  for (let index = 0; index < count; index++) {
    const rotate = rotations[index] === undefined ? '' : ` /Rotate ${rotations[index]}`
    objects.push(
      `<< /Type /Page /Parent 2 0 R /MediaBox [0 0 ${100 + index} ${heights[index] ?? 200}]${rotate} >>`,
    )
  }
  objects.push(...extra)
  return pdfFile(objects, { version, trailer: `/Root 1 0 R${info}${trailer}` })
}

// Returns the widths of the pages of `info`, which `makePdf` sets to
// `100 + i` for page i.
export function pageWidths(info) {
  return info.pages.map((page) => page.mediaBox.width)
}

// Returns the page numbers that `makePdf` gave to the pages of `info`.
export function pageNumbers(info) {
  return pageWidths(info).map((width) => width - 100)
}

function sha256(...parts) {
  return createHash('sha256').update(Buffer.concat(parts)).digest()
}

function aes256(key, data, mode) {
  const cipher = createCipheriv(mode, key, mode === 'aes-256-cbc' ? Buffer.alloc(16) : null)
  cipher.setAutoPadding(false)
  return Buffer.concat([cipher.update(data), cipher.final()])
}

// Makes a PDF file with `count` pages that is encrypted with the standard
// security handler, revision 5 (AES-256), with the user password `user` and
// the owner password `owner`. The file has no strings or streams, so only the
// encryption dictionary needs the key.
export function makeEncryptedPdf(count, { user = '', owner = 'owner' } = {}) {
  const fileKey = Buffer.alloc(32, 7)
  const userPassword = Buffer.from(user, 'utf8')
  const ownerPassword = Buffer.from(owner, 'utf8')
  const userSalts = Buffer.from('uvalsaltukeysalt')
  const ownerSalts = Buffer.from('ovalsaltokeysalt')
  const U = Buffer.concat([sha256(userPassword, userSalts.subarray(0, 8)), userSalts])
  const UE = aes256(sha256(userPassword, userSalts.subarray(8)), fileKey, 'aes-256-cbc')
  const O = Buffer.concat([sha256(ownerPassword, ownerSalts.subarray(0, 8), U), ownerSalts])
  const OE = aes256(sha256(ownerPassword, ownerSalts.subarray(8), U), fileKey, 'aes-256-cbc')
  const permissions = -4
  const perms = Buffer.alloc(16)
  perms.writeInt32LE(permissions, 0)
  perms.fill(0xff, 4, 8)
  perms.write('Tadb', 8, 'latin1')
  const Perms = aes256(fileKey, perms, 'aes-256-ecb')
  const hex = (bytes) => `<${bytes.toString('hex')}>`
  const encrypt =
    '<< /Filter /Standard /V 5 /R 5 /Length 256 ' +
    '/CF << /StdCF << /CFM /AESV3 /AuthEvent /DocOpen /Length 32 >> >> /StmF /StdCF /StrF /StdCF ' +
    `/O ${hex(O)} /U ${hex(U)} /OE ${hex(OE)} /UE ${hex(UE)} /Perms ${hex(Perms)} /P ${permissions} >>`
  const plain = makePdf(count)
  // Add the encryption dictionary as a new object after the objects of the
  // plain file.
  const objects = []
  const text = plain.toString('latin1')
  const pattern = /(\d+) 0 obj\n([\s\S]*?)\nendobj\n/g
  for (const match of text.matchAll(pattern)) objects.push(match[2])
  objects.push(encrypt)
  const id = Buffer.alloc(16, 1)
  return pdfFile(objects, {
    trailer: `/Root 1 0 R /Encrypt ${objects.length} 0 R /ID [${hex(id)} ${hex(id)}]`,
  })
}
