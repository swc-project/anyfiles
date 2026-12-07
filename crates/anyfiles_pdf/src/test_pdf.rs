//! Builders of PDF files for the tests.

use std::fmt::Write as _;

/// Writes the text of a PDF file object by object, and computes the offsets
/// of the cross-reference data.
#[derive(Clone)]
pub(crate) struct PdfBuilder {
    version: String,
    /// The object number, the generation, and the bytes between `obj` and
    /// `endobj`.
    objects: Vec<(u32, u16, Vec<u8>)>,
}

impl PdfBuilder {
    /// Starts a file with the header `%PDF-<version>`.
    pub(crate) fn new(version: &str) -> Self {
        Self {
            version: version.to_owned(),
            objects: Vec::new(),
        }
    }

    /// Adds the object `number 0 obj` with the text `body`.
    pub(crate) fn object(self, number: u32, body: &str) -> Self {
        self.object_bytes(number, 0, body.as_bytes().to_vec())
    }

    /// Adds an object with a generation and a body of any bytes.
    pub(crate) fn object_bytes(mut self, number: u32, generation: u16, body: Vec<u8>) -> Self {
        self.objects.push((number, generation, body));
        self
    }

    /// Adds a stream. `dict` holds the entries of its dictionary without
    /// `<<`, `>>`, and `/Length`.
    pub(crate) fn stream(self, number: u32, dict: &str, data: &[u8]) -> Self {
        let mut body = format!("<< {dict} /Length {} >>\nstream\n", data.len()).into_bytes();
        body.extend_from_slice(data);
        body.extend_from_slice(b"\nendstream");
        self.object_bytes(number, 0, body)
    }

    /// Adds an uncompressed object stream with the given members.
    pub(crate) fn object_stream(self, number: u32, members: &[(u32, &str)]) -> Self {
        let (header, data) = object_stream_data(members);
        let dict = format!("/Type /ObjStm /N {} /First {}", members.len(), header);
        self.stream(number, &dict, &data)
    }

    /// Writes the file with a cross-reference table. `trailer` holds the
    /// entries of the trailer dictionary other than `/Size`.
    pub(crate) fn build(&self, trailer: &str) -> Vec<u8> {
        self.build_with_offsets(trailer, |_, offset| offset)
    }

    /// Writes the file with a cross-reference table whose offset of each
    /// object is `offset(number, real offset)`.
    pub(crate) fn build_with_offsets(
        &self,
        trailer: &str,
        offset: impl Fn(u32, usize) -> usize,
    ) -> Vec<u8> {
        let (mut out, offsets) = self.body();
        let size = offsets.keys().next_back().map_or(1, |n| n + 1);
        let xref = out.len();
        let mut table = format!("xref\n0 {size}\n");
        for number in 0..size {
            match offsets.get(&number) {
                Some(&(at, generation)) => {
                    let _ = writeln!(table, "{:010} {generation:05} n ", offset(number, at));
                }
                None => table.push_str("0000000000 65535 f \n"),
            }
        }
        let _ = write!(
            table,
            "trailer\n<< /Size {size} {trailer} >>\nstartxref\n{xref}\n%%EOF\n"
        );
        out.extend_from_slice(table.as_bytes());
        out
    }

    /// Writes the file with a cross-reference stream, object `number`.
    /// `compressed` lists the objects in object streams as (number,
    /// container, index).
    pub(crate) fn build_xref_stream(
        &self,
        number: u32,
        trailer: &str,
        compressed: &[(u32, u32, u16)],
    ) -> Vec<u8> {
        let (mut out, offsets) = self.body();
        let xref = out.len();
        let size = offsets
            .keys()
            .copied()
            .chain(compressed.iter().map(|c| c.0))
            .chain([number])
            .max()
            .unwrap_or(0)
            + 1;
        let mut data = Vec::new();
        for n in 0..size {
            let (kind, field2, field3) = if n == number {
                (1u8, xref as u32, 0u16)
            } else if let Some(&(at, generation)) = offsets.get(&n) {
                (1, at as u32, generation)
            } else if let Some(&(_, container, index)) = compressed.iter().find(|c| c.0 == n) {
                (2, container, index)
            } else {
                (0, 0, 0xFFFF)
            };
            data.push(kind);
            data.extend_from_slice(&field2.to_be_bytes());
            data.extend_from_slice(&field3.to_be_bytes());
        }
        let mut object = format!(
            "{number} 0 obj\n<< /Type /XRef /Size {size} /W [1 4 2] {trailer} /Length {} >>\nstream\n",
            data.len()
        )
        .into_bytes();
        object.extend_from_slice(&data);
        object.extend_from_slice(b"\nendstream\nendobj\n");
        out.extend_from_slice(&object);
        out.extend_from_slice(format!("startxref\n{xref}\n%%EOF\n").as_bytes());
        out
    }

    /// Writes the header and the objects, and returns the offset and the
    /// generation of each object.
    fn body(&self) -> (Vec<u8>, std::collections::BTreeMap<u32, (usize, u16)>) {
        let mut out = format!("%PDF-{}\n%\u{e2}\u{e3}\u{cf}\u{d3}\n", self.version).into_bytes();
        let mut offsets = std::collections::BTreeMap::new();
        for (number, generation, body) in &self.objects {
            offsets.insert(*number, (out.len(), *generation));
            out.extend_from_slice(format!("{number} {generation} obj\n").as_bytes());
            out.extend_from_slice(body);
            out.extend_from_slice(b"\nendobj\n");
        }
        (out, offsets)
    }
}

/// Returns the `/First` offset and the data of an object stream.
pub(crate) fn object_stream_data(members: &[(u32, &str)]) -> (usize, Vec<u8>) {
    let mut header = String::new();
    let mut objects = String::new();
    for (number, body) in members {
        let _ = write!(header, "{number} {} ", objects.len());
        objects.push_str(body);
        objects.push('\n');
    }
    header.push('\n');
    let first = header.len();
    (first, (header + &objects).into_bytes())
}

/// Writes `bytes` as a hexadecimal string, `<...>`.
pub(crate) fn hex(bytes: &[u8]) -> String {
    let mut out = String::from("<");
    for byte in bytes {
        let _ = write!(out, "{byte:02X}");
    }
    out.push('>');
    out
}

/// A one-page file with a page tree of a root and one page.
pub(crate) fn simple_pdf() -> Vec<u8> {
    PdfBuilder::new("1.7")
        .object(1, "<< /Type /Catalog /Pages 2 0 R >>")
        .object(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>")
        .object(
            3,
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 300] /Contents 4 0 R >>",
        )
        .stream(4, "", b"0 0 m 10 10 l S")
        .build("/Root 1 0 R")
}

/// Returns zlib data that inflates to `prefix` followed by spaces, `size`
/// bytes in all. The data is small: it repeats the longest match of
/// DEFLATE. Its checksum is not valid, because the tests stop before it.
pub(crate) fn zlib_spaces(prefix: &[u8], size: usize) -> Vec<u8> {
    struct Bits {
        out: Vec<u8>,
        bit: u32,
    }
    impl Bits {
        /// Writes a Huffman code, its most significant bit first.
        fn code(&mut self, code: u32, len: u32) {
            for i in (0..len).rev() {
                if self.bit == 0 {
                    self.out.push(0);
                }
                if (code >> i) & 1 == 1
                    && let Some(last) = self.out.last_mut()
                {
                    *last |= 1 << self.bit;
                }
                self.bit = (self.bit + 1) % 8;
            }
        }
        /// Writes a literal byte with the fixed Huffman codes.
        fn literal(&mut self, byte: u8) {
            let byte = u32::from(byte);
            if byte < 144 {
                self.code(0x30 + byte, 8);
            } else {
                self.code(0x190 + byte - 144, 9);
            }
        }
    }
    let mut bits = Bits {
        out: vec![0x78, 0x01],
        bit: 0,
    };
    // The final block, with fixed Huffman codes: BFINAL 1, BTYPE 01, least
    // significant bit first.
    bits.code(1, 1);
    bits.code(1, 1);
    bits.code(0, 1);
    for &byte in prefix {
        bits.literal(byte);
    }
    bits.literal(b' ');
    let mut written = prefix.len() + 1;
    while written + 258 <= size {
        // Length 258 (code 285) at distance 1 (distance code 0).
        bits.code(0xC5, 8);
        bits.code(0, 5);
        written += 258;
    }
    while written < size {
        bits.literal(b' ');
        written += 1;
    }
    // End of block.
    bits.code(0, 7);
    bits.out.extend_from_slice(&[0, 0, 0, 0]);
    bits.out
}
