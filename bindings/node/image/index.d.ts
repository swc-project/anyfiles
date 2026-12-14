// The public type definitions of @swc/anyfiles-image. See index.js.

/// <reference types="node" />

import type { ReadableStream } from 'node:stream/web'

// Only the declarations with `export` are part of the API.
export {}

/**
 * A Buffer that this package returns. It is backed by an ArrayBuffer, never a
 * SharedArrayBuffer, so web APIs such as Blob accept it. With older
 * @types/node versions, this is Buffer.
 */
type OwnedBuffer = ReturnType<typeof Buffer.alloc>

/** The identifier of an image format, as `detect` returns it. */
export type ImageFormat =
  | 'png'
  | 'jpeg'
  | 'gif'
  | 'webp'
  | 'avif'
  | 'heic'
  | 'jxl'
  | 'tiff'
  | 'bmp'
  | 'ico'
  | 'qoi'

/** The `code` of an error of this package. */
export type ImageErrorCode =
  | 'ERR_UNSUPPORTED_FORMAT'
  | 'ERR_IMAGE_DECODE'
  | 'ERR_IMAGE_ENCODE'
  | 'ERR_IMAGE_LIMIT'
  | 'ERR_INVALID_IMAGE'
  | 'ERR_IMAGE_SIZE_MISMATCH'
  | 'ERR_INVALID_ARG_VALUE'
  | 'ERR_INVALID_ARG_TYPE'
  | 'ERR_IMAGE_QUALITY'

/**
 * An error of this package. The functions do not export a class: check
 * `code` to find the kind of error.
 */
export interface ImageError extends Error {
  code: ImageErrorCode
  /** The format that the error is about, when it is known. */
  format?: ImageFormat
  /** The input of `compareImages` or `ssim` that caused the error. */
  input?: 'a' | 'b'
  /** ERR_IMAGE_SIZE_MISMATCH: the size of `a`. */
  expected?: { width: number; height: number }
  /** ERR_IMAGE_SIZE_MISMATCH: the size of `b`. */
  actual?: { width: number; height: number }
  /** The index of the input in an array of images that caused the error. */
  index?: number
  /** ERR_IMAGE_QUALITY: the quality that the result reached. */
  quality?: number
  /** ERR_IMAGE_QUALITY: the `quality.min` option. */
  qualityMin?: number
}

/** A format identified by `detect`. */
export interface DetectedFormat {
  /** The stable lowercase identifier of the format, for example `"png"`. */
  format: ImageFormat
  /** The most common MIME type of the format. */
  mimeType: string
}

/**
 * Identifies the image format of `data` from its leading bytes, on the thread
 * pool. Copies only the leading bytes that `detectPrefixLenSync` asks for, so
 * the caller can change `data` after the call.
 *
 * Returns `null` when the format is not recognized.
 */
export declare function detect(data: Uint8Array): Promise<DetectedFormat | null>
/** The synchronous form of `detect`. */
export declare function detectSync(data: Uint8Array): DetectedFormat | null

/**
 * The number of leading bytes that `detect` needs to give its final result
 * for this input. The value can grow when more bytes are available. The
 * maximum value is 16 MiB.
 */
export declare function detectPrefixLenSync(data: Uint8Array): number

/**
 * Identifies the image format of the file at `path` on the thread pool. Reads
 * only the leading bytes that `detectPrefixLenSync` asks for.
 *
 * Returns `null` when the format is not recognized. Rejects with an `Error`
 * whose `code` is the errno name, for example `ENOENT`, when the file cannot
 * be read.
 */
export declare function detectFile(path: string | URL): Promise<DetectedFormat | null>

/**
 * Identifies the image format of the file at `path`. Reads only the leading
 * bytes that `detectPrefixLenSync` asks for.
 *
 * Returns `null` when the format is not recognized.
 */
export declare function detectFileSync(path: string | URL): DetectedFormat | null

/** The result of `detectStream`. */
export interface DetectStreamResult {
  /** True when detection read the entire input. */
  complete: boolean
  /** The format, or `null` when the format is not recognized. */
  result: DetectedFormat | null
  /** A stream that gives all of the bytes of the input. */
  stream: ReadableStream<Uint8Array>
}

/**
 * Identifies the image format of a stream. Reads chunks until it has the
 * bytes that `detectPrefixLenSync` asks for or the input ends.
 * Complete mode buffers the entire input up to `maxInputBytes`.
 *
 * The returned `stream` gives all of the bytes of the input, including the
 * bytes that the function read. Use it in place of the input stream.
 */
export declare function detectStream(
  stream: ReadableStream<Uint8Array> | AsyncIterable<Uint8Array>,
  options?: import('@swc/anyfiles-utils').StreamDetectionOptions | null,
): Promise<DetectStreamResult>

/** Returns the identifiers of every format that `detect` can return. */
export declare function supportedFormats(): ImageFormat[]

/** The operations that are available for a format. */
export interface FormatSupport {
  readonly format: ImageFormat
  readonly mimeType: string
  /** `readImageInfo` can read files of the format. */
  readonly readInfo: boolean
  /** `decode` can decode files of the format. */
  readonly decode: boolean
  /** `encode` can encode files of the format. */
  readonly encode: boolean
}

/** The operations that are available for each format that `detect` identifies. */
export declare const formatSupport: readonly FormatSupport[]

/**
 * The layout of the pixels. `'rgba8'` is 8-bit RGBA, non-premultiplied,
 * row-major, with no padding between rows.
 */
export type PixelFormat = 'rgba8'

/**
 * A decoded image: pixels in memory, not an encoded file. A pngjs `PNG`
 * object and an `ImageData` object match this interface.
 */
export interface RawImage<D extends Uint8Array | Uint8ClampedArray = Uint8Array | Uint8ClampedArray> {
  /** An integer from 1 to 2^31 - 1. */
  width: number
  /** An integer from 1 to 2^31 - 1. */
  height: number
  /** Default: 'rgba8'. */
  pixelFormat?: PixelFormat | undefined
  /** Raw pixels cannot use an array of palette indices. */
  palette?: boolean | undefined
  /** `width * height * 4` bytes for 'rgba8'. */
  data: D
}

/** A raw image that a function of this package returns. */
export interface RawImageBuffer extends RawImage<OwnedBuffer> {
  pixelFormat: PixelFormat
}

interface ImageInfoBase {
  format: ImageFormat
  mimeType: string
  /** The width that the file stores, before the orientation is applied. */
  width: number
  /** The height that the file stores, before the orientation is applied. */
  height: number
  /** True when the image has an alpha channel or a transparency flag. */
  hasAlpha: boolean
  /** The number of frames, pages, or sub-images. 1 for a still image. */
  frameCount: number
  /** The EXIF orientation from 1 to 8. 1 when the file has no orientation. */
  orientation: number
  /** True when the file contains an ICC profile. */
  hasIccProfile: boolean
}

export type PngColorType = 'gray' | 'gray-alpha' | 'rgb' | 'rgba' | 'indexed'

/** The info of a PNG file. */
export interface PngInfo extends ImageInfoBase {
  format: 'png'
  /** The bit depth of each sample: 1, 2, 4, 8, or 16. */
  bitDepth: number
  colorType: PngColorType
  interlaced: boolean
  /** The value of the gAMA chunk, or null when there is none or its value is 0. */
  gamma: number | null
}

export type JpegColorSpace = 'gray' | 'ycbcr' | 'rgb' | 'cmyk' | 'ycck'

/** The info of a JPEG file. */
export interface JpegInfo extends ImageInfoBase {
  format: 'jpeg'
  /** True when the file uses progressive coding. */
  progressive: boolean
  /** The color space of the samples in the file. */
  colorSpace: JpegColorSpace
}

/** The info of a format that has no format-specific fields yet. */
export interface OtherImageInfo extends ImageInfoBase {
  format: Exclude<ImageFormat, 'png' | 'jpeg'>
}

/** The header and the metadata of an encoded image. `format` selects the type. */
export type ImageInfo = PngInfo | JpegInfo | OtherImageInfo

export interface ReadImageInfoOptions {
  /** Accept only these formats. Default: every format that readImageInfo can read. */
  formats?: readonly ImageFormat[] | null | undefined
}

/**
 * Parses the header and the metadata of an encoded image. Does not decompress
 * the pixel data.
 */
export declare function readImageInfo(data: Uint8Array, options?: ReadImageInfoOptions | null): Promise<ImageInfo>
/** The synchronous form of `readImageInfo`. */
export declare function readImageInfoSync(data: Uint8Array, options?: ReadImageInfoOptions | null): ImageInfo
/**
 * Reads the header and the metadata of the image in the file at `path` on the
 * thread pool. Reads only the byte ranges that it needs. For PNG, it stops at
 * the first `IDAT` chunk. For JPEG, it stops at the end of the first `SOS`
 * header.
 *
 * Rejects with an `Error` whose `code` is the errno name, for example
 * `ENOENT`, when the file cannot be read, and with the error of
 * `readImageInfo` for a format error.
 */
export declare function readImageInfoFile(path: string | URL, options?: ReadImageInfoOptions | null): Promise<ImageInfo>
/** The synchronous form of `readImageInfoFile`. */
export declare function readImageInfoFileSync(path: string | URL, options?: ReadImageInfoOptions | null): ImageInfo

export interface DecodeOptions {
  /**
   * Accept only these formats. A file of another format fails with
   * ERR_UNSUPPORTED_FORMAT. Default: every format that has a decoder.
   */
  formats?: readonly ImageFormat[] | null | undefined
  /**
   * The maximum value of width * height. A larger image fails with
   * ERR_IMAGE_LIMIT. Default: 268435456 (16384 * 16384).
   */
  maxPixels?: number | null | undefined
  /**
   * 'apply' rotates and flips the pixels as the EXIF orientation tells, as
   * browsers do. 'ignore' returns the pixels as the file stores them.
   * Default: 'apply'.
   */
  orientation?: 'apply' | 'ignore' | null | undefined
  /** Default: 'rgba8'. */
  pixelFormat?: PixelFormat | null | undefined
  /** Options for PNG files. */
  png?: {
    /**
     * true: reject a bad CRC in IHDR, PLTE, or IDAT, and ignore an ancillary
     * chunk with a bad CRC. false: use every chunk without a CRC check.
     * Default: true.
     */
    checkCrc?: boolean | null | undefined
  } | null | undefined
}

export interface DecodedImage extends RawImageBuffer {
  /** The metadata of the file. */
  info: ImageInfo
}

/** Decodes an encoded image. Detects the format with `detect`. */
export declare function decode(data: Uint8Array, options?: DecodeOptions | null): Promise<DecodedImage>
/** The synchronous form of `decode`. */
export declare function decodeSync(data: Uint8Array, options?: DecodeOptions | null): DecodedImage
/**
 * Decodes the image in the file at `path` on the thread pool. Gives the
 * result of `decode` on the bytes of the file. Reads the whole file only when
 * the format has a decoder and is in `options.formats`, and the image has no
 * more pixels than `options.maxPixels`.
 *
 * Rejects with an `Error` whose `code` is the errno name, for example
 * `ENOENT`, when the file cannot be read, and with the error of `decode` for
 * a format error.
 */
export declare function decodeFile(path: string | URL, options?: DecodeOptions | null): Promise<DecodedImage>
/** The synchronous form of `decodeFile`. */
export declare function decodeFileSync(path: string | URL, options?: DecodeOptions | null): DecodedImage

interface EncodeOptionsBase {
  /**
   * The background color for an output without alpha. The encoder blends each
   * pixel with this color. Default: [255, 255, 255].
   */
  background?: readonly [number, number, number] | null | undefined
}

export interface PngEncodeOptions extends EncodeOptionsBase {
  format: 'png'
  /**
   * 'auto' reduces the color type and keeps every pixel unchanged; the file
   * is not always smaller. 'rgb', 'gray', and 'gray-alpha' can lose data.
   * 'indexed': write PLTE (and tRNS when a color has alpha; tRNS ends at the
   * last palette color with alpha below 255) with 1, 2, 4, or 8 bits for
   * each index, by the palette size. For an indexed image, the palette order
   * is kept. For a raw image, the colors are in the order of first
   * appearance, and an image with more than 256 colors fails with
   * ERR_IMAGE_ENCODE. Default (when not set): 'indexed' for an indexed image
   * and for the output of `applyPalette` and `quantize`; 'rgba' otherwise.
   */
  colorType?: 'rgba' | 'rgb' | 'gray' | 'gray-alpha' | 'auto' | 'indexed' | null | undefined
  /** Default: 'balanced'. */
  compression?: 'none' | 'fastest' | 'fast' | 'balanced' | 'high' | null | undefined
  /** The scanline filter. Default: the filter that suits the compression level. */
  filter?: 'adaptive' | 'none' | 'sub' | 'up' | 'average' | 'paeth' | null | undefined
}

export interface JpegEncodeOptions extends EncodeOptionsBase {
  format: 'jpeg'
  /** The quality, an integer from 1 to 100. Default: 80. */
  quality?: number | null | undefined
  /** Use progressive coding. Default: false. */
  progressive?: boolean | null | undefined
  /** The chroma subsampling. The encoder ignores it for 'gray'. Default: '4:2:0'. */
  chromaSubsampling?: '4:4:4' | '4:2:2' | '4:2:0' | null | undefined
  /** Default: 'rgb'. The file stores YCbCr samples for 'rgb'. */
  colorType?: 'rgb' | 'gray' | null | undefined
}

/** Encode options. `format` selects the output format. */
export type EncodeOptions = PngEncodeOptions | JpegEncodeOptions

/**
 * Encodes a raw image or an indexed image in the format that
 * `options.format` selects. An object with a `palette` is an indexed image.
 * An object with a boolean `palette`, or with `width * height * 4` bytes of
 * `data`, is a raw image. The result of pngjs `PNG.sync.read` is a raw image.
 */
export declare function encode(image: RawImage | IndexedImage<ColorInput>, options: EncodeOptions): Promise<OwnedBuffer>
/** The synchronous form of `encode`. */
export declare function encodeSync(image: RawImage | IndexedImage<ColorInput>, options: EncodeOptions): OwnedBuffer

/** A raw image or an encoded file. */
export type ImageInput = RawImage | Uint8Array

export interface CompareOptions {
  /** The pixelmatch version whose results to reproduce. Default: 'pixelmatch8'. */
  algorithm?: 'pixelmatch8' | 'pixelmatch7' | 'pixelmatch6' | null | undefined
  /** From 0 to 1. Default: 0.1. */
  threshold?: number | null | undefined
  /** Count anti-aliased pixels as differences. Default: false. */
  includeAA?: boolean | null | undefined
  /** The opacity of unchanged pixels in the diff image, from 0 to 1. Default: 0.1. */
  alpha?: number | null | undefined
  /** Default: [255, 255, 0]. */
  aaColor?: readonly [number, number, number] | null | undefined
  /** Default: [255, 0, 0]. */
  diffColor?: readonly [number, number, number] | null | undefined
  /** The color of pixels that are darker in the second image. Default: diffColor. */
  diffColorAlt?: readonly [number, number, number] | null | undefined
  /** Draw the diff on a transparent background. Default: false. */
  diffMask?: boolean | null | undefined
  /** Ignored by 'pixelmatch6'. Default: true. */
  checkerboard?: boolean | null | undefined
  /** Also calculate the largest diff count in any N x N window. Default: null. */
  windowSize?: number | null | undefined
  /** One byte for each pixel. The comparison skips pixels with a non-zero value. */
  ignoreMask?: Uint8Array | Uint8ClampedArray | null | undefined
  /** The decode options for inputs that are encoded files. */
  decode?: DecodeOptions | null | undefined
  /**
   * The diff output. 'raw' returns the diff image in `diffImage`. Encode
   * options return an encoded file in `diffEncoded`. Default: null.
   */
  diff?: 'raw' | EncodeOptions | null | undefined
  /**
   * Return the decoded pixels of the inputs that are encoded files in
   * `decodedA` and `decodedB`. Default: false.
   */
  decoded?: boolean | null | undefined
}

/** A rectangle in pixels. */
export interface Rect {
  x: number
  y: number
  width: number
  height: number
}

export interface CompareResult {
  width: number
  height: number
  /** The number of different pixels. The return value of pixelmatch without windowSize. */
  diffPixels: number
  /** The number of different pixels that the comparison ignored as anti-aliasing. */
  antialiasedPixels: number
  /**
   * The largest number of different pixels in any windowSize x windowSize
   * window. The return value of pixelmatch with windowSize. null when
   * windowSize is not set.
   */
  windowDiffPixels: number | null
  /** The smallest rectangle that contains all different pixels, or null. */
  diffBounds: Rect | null
  /** The diff image when `diff` is 'raw'. Otherwise null. */
  diffImage: RawImageBuffer | null
  /** The encoded diff image when `diff` is encode options. Otherwise null. */
  diffEncoded: OwnedBuffer | null
  /**
   * The decoded pixels of input a when `decoded` is true and input a is an
   * encoded file. Otherwise null.
   */
  decodedA: RawImageBuffer | null
  /**
   * The decoded pixels of input b when `decoded` is true and input b is an
   * encoded file. Otherwise null.
   */
  decodedB: RawImageBuffer | null
}

/** The result of a comparison with `diff: 'raw'`. */
export interface CompareResultWithImage extends CompareResult {
  diffImage: RawImageBuffer
  diffEncoded: null
}

/** The result of a comparison with encode options in `diff`. */
export interface CompareResultWithEncoded extends CompareResult {
  diffImage: null
  diffEncoded: OwnedBuffer
}

/**
 * Compares two images pixel by pixel with the algorithm of pixelmatch. Each
 * input is a raw image or an encoded file. The function copies the input
 * buffers before it starts, so the caller can change them after the call.
 */
export declare function compareImages(
  a: ImageInput,
  b: ImageInput,
  options: CompareOptions & { diff: 'raw' },
): Promise<CompareResultWithImage>
export declare function compareImages(
  a: ImageInput,
  b: ImageInput,
  options: CompareOptions & { diff: EncodeOptions },
): Promise<CompareResultWithEncoded>
export declare function compareImages(a: ImageInput, b: ImageInput, options?: CompareOptions | null): Promise<CompareResult>
/** The synchronous form of `compareImages`. */
export declare function compareImagesSync(
  a: ImageInput,
  b: ImageInput,
  options: CompareOptions & { diff: 'raw' },
): CompareResultWithImage
export declare function compareImagesSync(
  a: ImageInput,
  b: ImageInput,
  options: CompareOptions & { diff: EncodeOptions },
): CompareResultWithEncoded
export declare function compareImagesSync(a: ImageInput, b: ImageInput, options?: CompareOptions | null): CompareResult

export interface SsimOptions {
  /** Return the SSIM map, a raw 'rgba8' image with gray pixels, in `map`. Default: false. */
  map?: boolean | null | undefined
  /** The decode options for inputs that are encoded files. */
  decode?: DecodeOptions | null | undefined
}

export interface SsimResult {
  /** The mean SSIM, from -1 to 1. Images with identical luma give 1. */
  ssim: number
  /**
   * A raw 'rgba8' image of the same size as the inputs, where each pixel is
   * round(clamp(ssim, 0, 1) * 255) in R, G, and B, and 255 in A. null unless
   * `map` is true.
   */
  map: RawImageBuffer | null
}

/** The result of `ssim` with `map: true`. */
export interface SsimResultWithMap extends SsimResult {
  map: RawImageBuffer
}

/**
 * Calculates the structural similarity (SSIM) of two images. Each input is a
 * raw image or an encoded file. The function compares the luma of the images
 * over white with the settings of scikit-image's `structural_similarity`
 * with Gaussian weights. The images must have the same size, and each side
 * must be 11 pixels or more. The function copies the input buffers before it
 * starts, so the caller can change them after the call.
 */
export declare function ssim(a: ImageInput, b: ImageInput, options: SsimOptions & { map: true }): Promise<SsimResultWithMap>
export declare function ssim(a: ImageInput, b: ImageInput, options?: SsimOptions | null): Promise<SsimResult>
/** The synchronous form of `ssim`. */
export declare function ssimSync(a: ImageInput, b: ImageInput, options: SsimOptions & { map: true }): SsimResultWithMap
export declare function ssimSync(a: ImageInput, b: ImageInput, options?: SsimOptions | null): SsimResult

/**
 * The output of a function that makes an image. 'raw' returns a raw image.
 * Encode options return an encoded file.
 */
export type ImageOutput = 'raw' | EncodeOptions

/** Default decode limit in pixels. */
export declare const DEFAULT_MAX_PIXELS: number
/** Calculate the output dimensions without allocating or decoding pixels. */
export declare function resizeDimensionsSync(
  sourceWidth: number, sourceHeight: number,
  options: ({ width: number } | { height: number }) & { width?: number | null, height?: number | null, fit?: ResizeFit | null },
): { width: number, height: number }
export declare function resizeDimensions(
  ...args: Parameters<typeof resizeDimensionsSync>
): Promise<{ width: number, height: number }>

/**
 * The resampling filter of `resize`.
 *
 * - 'box': area average. Each channel of a target pixel, alpha too, is the
 *   mean of the source pixels that the target pixel covers, rounded half up.
 *   The channels are not premultiplied. When the target is larger than the
 *   source, each target pixel takes one source pixel.
 * - 'nearest': each target pixel takes the source pixel nearest to its
 *   center.
 * - 'jimp': the default resizer of jimp 0.22 (area average), which
 *   node-vibrant uses.
 */
export type ResizeFilter = 'box' | 'nearest' | 'jimp'

/**
 * How `resize` uses `width` and `height` when both are set.
 *
 * - 'fill': use both. The aspect ratio can change.
 * - 'inside': keep the aspect ratio. The result is as large as possible, but
 *   not wider than `width` or higher than `height`.
 * - 'outside': keep the aspect ratio. The result is as small as possible, but
 *   not narrower than `width` or lower than `height`.
 */
export type ResizeFit = 'fill' | 'inside' | 'outside'

export type ResizeOptions = ({ width: number } | { height: number }) & {
  /**
   * The target width, an integer from 1 to 2^31 - 1. Set `width`, `height`,
   * or both. When only one is set, the other keeps the aspect ratio.
   */
  width?: number | null | undefined
  /** The target height, an integer from 1 to 2^31 - 1. */
  height?: number | null | undefined
  /** Default: 'fill'. */
  fit?: ResizeFit | null | undefined
  /** Default: 'box'. */
  filter?: ResizeFilter | null | undefined
  /** The decode options for an input that is an encoded file. */
  decode?: DecodeOptions | null | undefined
  /** Default: 'raw'. */
  output?: ImageOutput | null | undefined
}

/**
 * Resizes an image. The input is a raw image or an encoded file. The result
 * is a raw image, or an encoded file when `output` is encode options. An
 * image that already has the target size gives a copy of its pixels.
 */
export declare function resize(image: ImageInput, options: ResizeOptions & { output: EncodeOptions }): Promise<OwnedBuffer>
export declare function resize(image: ImageInput, options: ResizeOptions & { output?: 'raw' | null | undefined }): Promise<RawImageBuffer>
export declare function resize(image: ImageInput, options: ResizeOptions): Promise<RawImageBuffer | OwnedBuffer>
/** The synchronous form of `resize`. */
export declare function resizeSync(image: ImageInput, options: ResizeOptions & { output: EncodeOptions }): OwnedBuffer
export declare function resizeSync(image: ImageInput, options: ResizeOptions & { output?: 'raw' | null | undefined }): RawImageBuffer
export declare function resizeSync(image: ImageInput, options: ResizeOptions): RawImageBuffer | OwnedBuffer

export interface CropOptions {
  /** The decode options for an input that is an encoded file. */
  decode?: DecodeOptions | null | undefined
  /** Default: 'raw'. */
  output?: ImageOutput | null | undefined
}

/**
 * Copies the pixels in `rect` to a new image. The input is a raw image or an
 * encoded file. `rect` must be inside the image, and its width and height
 * must be 1 or more. The result of `alphaBounds` is a valid `rect`.
 */
export declare function crop(
  image: ImageInput,
  rect: Rect,
  options: CropOptions & { output: EncodeOptions },
): Promise<OwnedBuffer>
export declare function crop(image: ImageInput, rect: Rect, options?: CropOptions & { output?: 'raw' | null | undefined } | null): Promise<RawImageBuffer>
export declare function crop(image: ImageInput, rect: Rect, options?: CropOptions | null): Promise<RawImageBuffer | OwnedBuffer>
/** The synchronous form of `crop`. */
export declare function cropSync(image: ImageInput, rect: Rect, options: CropOptions & { output: EncodeOptions }): OwnedBuffer
export declare function cropSync(image: ImageInput, rect: Rect, options?: CropOptions & { output?: 'raw' | null | undefined } | null): RawImageBuffer
export declare function cropSync(image: ImageInput, rect: Rect, options?: CropOptions | null): RawImageBuffer | OwnedBuffer

export interface AlphaBoundsOptions {
  /** An integer from 0 to 255. Default: 255. */
  minAlpha?: number | null | undefined
  /** The decode options for an input that is an encoded file. */
  decode?: DecodeOptions | null | undefined
}

/**
 * Returns the smallest rectangle that contains every pixel whose alpha is
 * `minAlpha` or more. Returns `null` when there is no such pixel. The input
 * is a raw image or an encoded file.
 */
export declare function alphaBounds(image: ImageInput, options?: AlphaBoundsOptions | null): Promise<Rect | null>
/** The synchronous form of `alphaBounds`. */
export declare function alphaBoundsSync(image: ImageInput, options?: AlphaBoundsOptions | null): Rect | null

/**
 * The algorithm of `hashImage`: the name of the function of the Python
 * package imagehash.
 */
export type HashAlgorithm =
  | 'average_hash'
  | 'phash'
  | 'phash_simple'
  | 'dhash'
  | 'dhash_vertical'
  | 'whash'
  | 'colorhash'

/** The wavelet of 'whash'. */
export type HashWavelet = 'haar' | 'db4'

interface HashSizeOption {
  /**
   * The number of rows and columns of the hash, an integer from 2 to 256.
   * Default: 8.
   */
  hashSize?: number | null | undefined
}

/**
 * The options of every algorithm, absent. Each member of `HashSpec` omits
 * the options of its algorithm from this type, so that an object with the
 * option of another algorithm does not type-check.
 */
interface NoHashOptions {
  hashSize?: null | undefined
  highFreqFactor?: null | undefined
  imageScale?: null | undefined
  wavelet?: null | undefined
  removeMaxHaarLL?: null | undefined
  binBits?: null | undefined
}

/** The algorithm and the options of one hash, without `decode`. */
type HashAlgorithmOptions =
  | ({ algorithm: 'average_hash' | 'dhash' | 'dhash_vertical' } & HashSizeOption & Omit<NoHashOptions, 'hashSize'>)
  | ({
      algorithm: 'phash' | 'phash_simple'
      /**
       * The image has `hashSize * highFreqFactor` pixels on each side before
       * the DCT. Default: 4. 'phash_simple' needs 2 or more.
       */
      highFreqFactor?: number | null | undefined
    } & HashSizeOption &
      Omit<NoHashOptions, 'hashSize' | 'highFreqFactor'>)
  | ({
      algorithm: 'whash'
      /**
       * The image size before the wavelet transform, a power of 2 from
       * `hashSize` to 4096. Default: the largest power of 2 that is not more
       * than the shorter side, or `hashSize` when that power of 2 is smaller.
       */
      imageScale?: number | null | undefined
      /** Default: 'haar'. */
      wavelet?: HashWavelet | null | undefined
      /** Remove the lowest Haar frequency first. Default: true. */
      removeMaxHaarLL?: boolean | null | undefined
    } & HashSizeOption &
      Omit<NoHashOptions, 'hashSize' | 'imageScale' | 'wavelet' | 'removeMaxHaarLL'>)
  | ({
      algorithm: 'colorhash'
      /** The bits of each of the 14 bins, from 1 to 16. Default: 3. */
      binBits?: number | null | undefined
    } & Omit<NoHashOptions, 'binBits'>)

interface HashDecodeOption {
  /** The decode options for an input that is an encoded file. */
  decode?: DecodeOptions | null | undefined
}

/**
 * The algorithm and the options of one hash in `hashes`. The decode options
 * are at the top level of `HashImageManyOptions`, not in each hash.
 */
export type HashSpec = HashAlgorithmOptions & { decode?: null | undefined; hashes?: null | undefined }

/** The options of `hashImage` for one hash. */
export type HashImageOptions = HashAlgorithmOptions & HashDecodeOption & { hashes?: null | undefined }

/**
 * The options of `hashImage` for several hashes. The options of each hash
 * are in its `HashSpec`, not at the top level.
 */
export interface HashImageManyOptions extends HashDecodeOption, NoHashOptions {
  /** The hashes to compute. The result has the hashes in the same order. */
  hashes: readonly HashSpec[]
  algorithm?: null | undefined
}

/** A perceptual hash: a matrix of bits. */
export interface ImageHash {
  /** The algorithm that made the hash. */
  algorithm: HashAlgorithm
  /** The number of rows of the bit matrix. */
  rows: number
  /** The number of columns of the bit matrix. */
  columns: number
  /**
   * The hexadecimal form: the same string as `str()` of an imagehash
   * `ImageHash`.
   */
  hex: string
}

/** A hash for `hashDistanceSync`. An `ImageHash` matches it. */
export interface ImageHashInput {
  hex: string
  rows: number
  columns: number
  algorithm?: HashAlgorithm | null | undefined
}

/**
 * Computes the perceptual hash of an image with the same result as the
 * Python package imagehash, or several hashes with `hashes`. The input is a
 * raw image or an encoded file.
 */
export declare function hashImage(image: ImageInput, options: HashImageManyOptions): Promise<ImageHash[]>
export declare function hashImage(image: ImageInput, options: HashImageOptions): Promise<ImageHash>
export declare function hashImage(
  image: ImageInput,
  options: HashImageOptions | HashImageManyOptions,
): Promise<ImageHash | ImageHash[]>
/** The synchronous form of `hashImage`. */
export declare function hashImageSync(image: ImageInput, options: HashImageManyOptions): ImageHash[]
export declare function hashImageSync(image: ImageInput, options: HashImageOptions): ImageHash
export declare function hashImageSync(
  image: ImageInput,
  options: HashImageOptions | HashImageManyOptions,
): ImageHash | ImageHash[]

/**
 * Returns the number of bits that differ between two hashes: the Hamming
 * distance, as `a - b` in imagehash. Each hash is an `ImageHash` or its
 * hexadecimal form.
 */
export declare function hashDistanceSync(a: ImageHashInput | string, b: ImageHashInput | string): number

/** A color with 8-bit sRGB channels, integers from 0 to 255. */
export interface Rgba {
  r: number
  g: number
  b: number
  /** The alpha. 255 is opaque. Default: 255. */
  a?: number | null | undefined
}

/**
 * A color that the caller gives: an object with `r`, `g`, `b`, and an
 * optional `a`, or an array of 3 or 4 integers. A `PaletteColor` is also
 * valid. A channel that is not an integer from 0 to 255 fails with
 * ERR_INVALID_ARG_VALUE.
 */
export type ColorInput = Rgba | readonly number[]

/**
 * A color of a palette that a function of this package returns. Results
 * (`PaletteColor`, `Swatch`, `Swatches`, and the palette of an
 * `IndexedImageBuffer`) are plain objects with own enumerable data
 * properties, so `JSON.stringify`, `structuredClone`, and `postMessage` keep
 * every field.
 */
export interface PaletteColor {
  r: number
  g: number
  b: number
  /** The alpha. 255 unless the palette has alpha. */
  a: number
  /** `[r, g, b]`. The form of colorthief `array()`, node-vibrant `rgb`, and a gifenc palette entry. */
  rgb: [number, number, number]
  /** `[r, g, b, a]`. */
  rgba: [number, number, number, number]
  /** `'#rrggbb'` in lowercase. Leaves out the alpha. */
  hex: string
  /**
   * `[h, s, l]`, not rounded: the hue in degrees from 0 up to 360 (0 for a
   * gray), and the saturation and the lightness from 0 to 1. The channels are
   * divided by 255 first, and the hue is computed as in node-vibrant and
   * colorthief `rgbToHsl` (the sector divided by 6) and then multiplied by
   * 360, so `Math.round(h)` equals their rounded hue. With `d = max − min`
   * of the divided channels, l is `(max + min) / 2` and s is
   * `l > 0.5 ? d / (2 − max − min) : d / (max + min)` (0 for a gray), as in
   * node-vibrant and colorthief, so `Math.round(s * 100)` and
   * `Math.round(l * 100)` equal colorthief's s and l. Test vector:
   * (36, 36, 234) gives s = 0.8249999999999997. node-vibrant
   * gives the hue from 0 to 1; colorthief gives s and l from 0 to 100;
   * colorgram.py gives each channel from 0 to 255.
   */
  hsl: [number, number, number]
  /**
   * The number of pixels that the color represents. `extractPalette`: the
   * sampled pixels. `applyPalette` and `quantize`: the pixels of the result
   * that use the color. 0 for a color that no pixel uses, for example an
   * empty MMCQ box or padding.
   */
  population: number
  /**
   * `population` divided by the sum of the populations of the returned
   * colors, from 0 to 1. 0 when the sum is 0.
   */
  proportion: number
}

/**
 * The 226 colors of the Pillow WEB palette, in Pillow's order: 10 black
 * entries, then the 6x6x6 cube of the values 0, 51, 102, 153, 204, and 255
 * with red changing fastest.
 */
export declare const webPalette: readonly (readonly [number, number, number])[]

/**
 * The algorithm that builds a palette: a name, or an object with the name and
 * the options of the algorithm. See "Algorithms" in section 5. An option of
 * an algorithm object that does not apply to the other options (for example
 * `oneBitAlpha: 128` without `alpha: true`) fails with
 * ERR_INVALID_ARG_VALUE. `null`, `undefined`, `false`, and a value equal to
 * the default (for example `clearAlphaThreshold: 0`) never fail, so gifenc
 * options that are chosen at run time can stay in the object.
 */
export type PaletteAlgorithm =
  | 'wu'
  | 'mmcq'
  | 'neuquant'
  | 'neuquant-float'
  | 'rgbquant'
  | 'pnn'
  | 'median-cut'
  | 'max-coverage'
  | 'octree'
  | 'exact'
  | 'colorgram'
  | 'extcolors'
  | WuOptions
  | MmcqOptions
  | RgbQuantOptions
  | PnnOptions
  | ExtcolorsOptions

/** Xiaolin Wu's quantizer, as image-q `WuQuant`. */
export interface WuOptions {
  name: 'wu'
  /**
   * The significant bits of each channel, from 1 to 8. jimp uses 4. The
   * tables need about `6 * 8 * (2^bits + 1)^4` bytes with alpha and
   * `6 * 8 * (2^bits + 1)^3` bytes without alpha (f64 moments, as image-q).
   * More than 4 GiB fails with ERR_IMAGE_LIMIT: with alpha, 7 and 8 bits
   * fail. Default: 5.
   */
  bits?: number | null | undefined
}

/** Modified median cut quantization. `colors` must be from 2 to 256. */
export interface MmcqOptions {
  name: 'mmcq'
  /**
   * - 'colorthief': quantize 1.4.0, as colorthief 2.6 and later, and
   *   colorthief 2.2.1–2.4.0 installed with quantize 1.4.0. With `colors` or
   *   fewer distinct r, g, b values, it returns them in the order of first
   *   appearance. With 'oklch', this test is on r, g, b before the
   *   conversion, and MMCQ on the OKLCH values has no short cut, as in
   *   colorthief 3.5.
   * - 'colorthief-legacy': quantize 1.2.0 (git) and 1.3.0, as colorthief
   *   2.2.1–2.4.0 with a lockfile from before 2024-10-04: the 'colorthief'
   *   rules without the distinct-color short cut, and a one-cell box gives
   *   `(r1 << 3) + 4` (the center of the cell), not `r1 << 3`.
   * - 'colorthief-py': colorthief 0.2.1 on PyPI (color-thief-py) and
   *   quantize 1.0.2. It can return one color more or fewer than `colors`.
   * - 'node-vibrant': the quantizer of node-vibrant 3.2 and 4. It usually
   *   returns `ceil(0.75 * colors)` colors.
   *
   * Default: 'colorthief'.
   */
  variant?: 'colorthief' | 'colorthief-legacy' | 'colorthief-py' | 'node-vibrant' | null | undefined
  /** Only with 'colorthief'. 'oklch' is the colorthief 3 default. Default: 'rgb'. */
  colorSpace?: 'rgb' | 'oklch' | null | undefined
}

/** RgbQuant, as image-q `RGBQuant`. */
export interface RgbQuantOptions {
  name: 'rgbquant'
  /** Default: 'min-pop'. */
  histogram?: 'min-pop' | 'top-pop' | null | undefined
}

/** Pairwise nearest neighbor, as gifenc `quantize`. */
export interface PnnOptions {
  name: 'pnn'
  /**
   * The bins of the histogram without alpha. With `alpha: true`, the bins
   * are always gifenc's 'rgba4444': 'rgb444' fails, and 'rgb565' (the
   * default) is ignored. Default: 'rgb565'.
   */
  bins?: 'rgb565' | 'rgb444' | null | undefined
  /**
   * Weight the bins by the square root of their counts, as gifenc `useSqrt`.
   * As in gifenc, the weight is off anyway when `colors^2` divided by the
   * number of non-empty bins (of all images together) is less than 0.022.
   * Default: true.
   */
  sqrt?: boolean | null | undefined
  /**
   * Only with `alpha: true`. `true` or a threshold from 0 to 255: an alpha
   * at or below the threshold becomes 0, and a larger alpha becomes 255.
   * `true` means 127. 0 is a real threshold here; gifenc reads 0 as off.
   * Default: false.
   */
  oneBitAlpha?: boolean | number | null | undefined
  /**
   * Only with `alpha: true`. From 0 to 255. After `oneBitAlpha`, a palette
   * color with alpha at or below this value becomes `clearAlphaColor` with
   * alpha 0, and duplicates are merged. This step is gifenc's
   * `clearAlpha: true`, which is always on; it is not the sample option
   * `clearTransparent`. Default: 0.
   */
  clearAlphaThreshold?: number | null | undefined
  /** Only with `alpha: true`. The r, g, and b of a cleared color, from 0 to 255. Default: 0. */
  clearAlphaColor?: number | null | undefined
}

/** The tolerance grouping of extcolors 1.0. */
export interface ExtcolorsOptions {
  name: 'extcolors'
  /** The CIE76 tolerance in Lab, from 0 to 100. 0 gives every distinct color. Default: 32. */
  tolerance?: number | null | undefined
}

/**
 * A preset sets the defaults of the other options so that the result is the
 * same as the result of a package. An option that the caller sets replaces
 * the value of the preset. See "Presets" in section 5.
 */
export type Preset =
  | 'colorthief3'
  | 'colorthief2'
  | 'colorthief-py'
  | 'node-vibrant'
  | 'image-q'
  | 'gifenc'
  | 'pillow'
  | 'colorgram'
  | 'extcolors'

/**
 * The color distance formula. The names and the formulas are those of
 * image-q 4. 'pngquant' is image-q's formula of that name; it does not
 * reproduce pngquant or libimagequant.
 */
export type ColorDistance =
  | 'euclidean'
  | 'euclidean-bt709'
  | 'euclidean-bt709-noalpha'
  | 'manhattan'
  | 'manhattan-bt709'
  | 'manhattan-nommyde'
  | 'cie94-textiles'
  | 'cie94-graphic-arts'
  | 'ciede2000'
  | 'color-metric'
  | 'pngquant'

/** A rectangle as fractions of the width and the height of an image, from 0 to 1. */
export interface FractionRect {
  x: number
  y: number
  width: number
  height: number
}

/** Which pixels the palette functions sample, in the order of the steps. */
export interface SampleOptions {
  /**
   * 1. Sample only the pixels in this rectangle: integers `x`, `y`,
   * `width`, `height` in pixels of the image (after the orientation of
   * `decode`). Not a Pillow box `(left, top, right, bottom)`, and not
   * fractions: a value that is not an integer fails with
   * ERR_INVALID_ARG_VALUE and a hint to use `regionFraction`. The part
   * outside the image is cut off; a rectangle with no pixel inside the image
   * fails. Default: the whole image.
   */
  region?: Rect | null | undefined
  /**
   * 1. The rectangle as fractions of the width and the height, from 0 to 1,
   * converted with the rounding and clamping of colorthief 3
   * (`regionToPixelRect`). It fails as colorthief `validateRegion` does: a
   * value that is not finite or is outside 0–1, a width or height of 0, or
   * `x` or `y` equal to 1. Cannot be used with `region`.
   */
  regionFraction?: FractionRect | null | undefined
  /**
   * 2. Resize the region with the area average of the jimp 0.22 resizer (as
   * node-vibrant) to `Math.round(w * (1 / downscale)) || 1` by
   * `Math.round(h * (1 / downscale)) || 1`, in double precision. 1 or less
   * does not resize. Default: 1.
   */
  downscale?: number | null | undefined
  /**
   * 2. When greater than 0 and smaller than the long side, resize with the
   * same resizer so that the long side is this number:
   * `ratio = maxDimension / max(w, h)`, then `Math.round(w * ratio) || 1`.
   * When greater than 0, `downscale` is ignored, as in node-vibrant.
   * Default: 0.
   */
  maxDimension?: number | null | undefined
  /**
   * 3. Round the channels to multiples of a step before the palette and the
   * remap: `min(255, round(v / step) * step)`. This is gifenc `prequantize`,
   * except that gifenc does not clamp (a value that rounds above 255 spills
   * into the next byte there; for alpha there is no next byte, so gifenc
   * drops the overflow: with its default step 10, alpha 255 becomes 4). The
   * alpha step is applied before `oneBitAlpha`, as in gifenc.
   */
  posterize?: {
    /** The step of r, g, and b. gifenc's default is 5. Default: 1 (no change). */
    rgb?: number | null | undefined
    /** The step of the alpha. gifenc's default is 10. Default: 1 (no change). */
    alpha?: number | null | undefined
    /**
     * `true` or a threshold, as `PnnOptions.oneBitAlpha`, but it needs no
     * `alpha: true` and also works in `applyPalette`. With
     * `clearTransparent`, a pixel that it makes transparent is cleared too.
     * Default: false.
     */
    oneBitAlpha?: boolean | number | null | undefined
  } | null | undefined
  /**
   * 4. Treat every pixel with alpha 0 as `(0, 0, 0, 0)`, so that the r, g,
   * and b that a transparent pixel hides do not make palette colors. It also
   * applies to the remap and to the quality: a pixel with alpha 0 maps to the
   * palette color nearest `(0, 0, 0, 0)`, and it neither gets nor passes on
   * dither error. This is not gifenc's `clearAlpha` (that is
   * `PnnOptions.clearAlphaThreshold`); gifenc users who pass
   * `clearAlpha: false` to keep transparent pixels transparent want
   * `clearTransparent: true`. Default: true when `alpha` is true; the
   * presets 'image-q', 'gifenc', and 'pillow' set false.
   */
  clearTransparent?: boolean | null | undefined
  /**
   * 5. Sample every `step`-th pixel of the region in row-major order, from
   * its top-left pixel. colorthief calls this `quality`. An integer of 1 or
   * more; colorthief replaces a value that is not valid with 10, this
   * package fails. Default: 1.
   */
  step?: number | null | undefined
  /**
   * 6. Skip a pixel whose alpha is less than this value, from 0 to 256.
   * Default: 125 when `alpha` is false, 0 when `alpha` is true.
   */
  minAlpha?: number | null | undefined
  /**
   * 6. Skip a pixel whose r, g, and b are all greater than this value, from
   * 0 to 255. 255 keeps every pixel. Default: 255.
   */
  whiteThreshold?: number | null | undefined
  /**
   * 6. Skip a pixel whose r, g, and b are all less than this value, from 0
   * to 255. 0 keeps every pixel. Default: 0.
   */
  blackThreshold?: number | null | undefined
  /** 6. Skip a pixel whose HSV saturation is less than this value, from 0 to 1. Default: 0. */
  minSaturation?: number | null | undefined
}

export interface PaletteOptions extends SampleOptions {
  /** Sets the defaults of the other options. Default: null (the defaults in this file). */
  preset?: Preset | null | undefined
  /**
   * The number of colors to build, an integer of 1 or more. A value above
   * 2^31 - 1 acts as 2^31 - 1. Each algorithm has its own limit (section 5):
   * 'mmcq', 'median-cut', 'max-coverage', and 'octree' accept at most 256,
   * and 'neuquant', 'neuquant-float', and 'rgbquant' accept at most 65536;
   * a larger value fails with ERR_INVALID_ARG_VALUE. The other algorithms
   * accept any value and can return fewer colors. 'neuquant' and
   * 'neuquant-float' return exactly `colors` entries; 'rgbquant' with
   * 'top-pop' and more `colors` than the colors that exist can return
   * duplicates, as image-q does; 'wu' and 'pnn' build at most one color for
   * each non-empty histogram cell; 'exact', 'colorgram', and 'extcolors'
   * return at most the colors that exist. Memory does not grow with
   * `colors` beyond these limits. Default: 10.
   */
  colors?: number | null | undefined
  /** Default: 'wu'. */
  algorithm?: PaletteAlgorithm | null | undefined
  /**
   * Quantize the alpha channel too. 'wu', 'neuquant', 'neuquant-float',
   * 'rgbquant', 'pnn', 'octree', and 'exact' support it. Default: false.
   */
  alpha?: boolean | null | undefined
  /** The distance formula of 'wu', 'neuquant', 'neuquant-float', and 'rgbquant'. Default: 'euclidean'. */
  distance?: ColorDistance | null | undefined
  /**
   * Colors that the palette must contain. They come first, in this order,
   * and no sort moves them. A sample equal to a fixed color counts for it and
   * is removed before the algorithm builds `colors - fixedColors.length`
   * more colors from the other samples. Default: none.
   */
  fixedColors?: readonly ColorInput[] | null | undefined
  /**
   * Refine the palette with k-means, as Pillow: 0 does not refine; N repeats
   * until N - 1 or fewer samples change their color. Fixed colors do not
   * move. Pillow's 'octree' ignores it. Default: 0.
   */
  kmeans?: number | null | undefined
  /**
   * 'population' sorts by population, largest first, and keeps the order of
   * the algorithm for equal populations. 'none' keeps the order of the
   * algorithm. Default: 'population'.
   */
  sort?: 'none' | 'population' | null | undefined
  /**
   * What to do when no pixel passes the filters. 'none' returns no color.
   * 'colorthief' does what colorthief 2.7 and 3 do: try again without the
   * white filter, then also without the alpha filter; when still no pixel
   * passes, return one color, the rounded average of r, g, and b of every
   * `step`-th pixel of the region before the filters, with population 1.
   * Default: 'none'.
   */
  fallback?: 'none' | 'colorthief' | null | undefined
  /**
   * The decode options for an input that is an encoded file. A preset sets
   * `orientation: 'ignore'` when this object does not set `orientation`.
   */
  decode?: DecodeOptions | null | undefined
}

/**
 * Builds a palette from one image or from several images. The inputs are
 * raw images or encoded files, and they can have different sizes. The
 * samples of all images go into one histogram. Returns an empty array when
 * no pixel passes the filters (with `fallback: 'none'`).
 */
export declare function extractPalette(
  images: ImageInput | readonly ImageInput[],
  options?: PaletteOptions | null,
): Promise<PaletteColor[]>
/** The synchronous form of `extractPalette`. */
export declare function extractPaletteSync(
  images: ImageInput | readonly ImageInput[],
  options?: PaletteOptions | null,
): PaletteColor[]

/** The result of `nearestColorSync`. */
export interface NearestColorResult {
  /** The index of the nearest palette color. A tie goes to the lowest index. */
  index: number
  /**
   * The raw value of the distance formula, as image-q `calculateRaw`: for
   * 'euclidean', the square root of the sum of squared differences of r, g,
   * b, and a. gifenc gives the squared value.
   */
  distance: number
}

/**
 * Finds the palette color nearest to `color`. `palette` has 1 or more
 * colors. A color with 3 channels has alpha 255, and the distance always
 * includes alpha (except 'euclidean-bt709-noalpha'). gifenc ignores alpha for
 * an `[r, g, b]` color; pass `palette.map((c) => c.rgb)` for its result.
 */
export declare function nearestColorSync(
  palette: readonly ColorInput[],
  color: ColorInput,
  options?: { distance?: ColorDistance | null | undefined } | null,
): NearestColorResult

/** The roles of `extractSwatches`, with the names of node-vibrant and colorthief. */
export type SwatchRole = 'Vibrant' | 'DarkVibrant' | 'LightVibrant' | 'Muted' | 'DarkMuted' | 'LightMuted'

/**
 * The roles in the key order of `Swatches`: the order of node-vibrant 3.2
 * and 4. node-vibrant 3.1 iterates in the selection order (section 5).
 */
export declare const swatchRoles: readonly SwatchRole[]

/** A color that was selected for a role. */
export interface Swatch extends PaletteColor {
  /**
   * The color for title text on this color. 'node-vibrant': `'#fff'` or
   * `'#000'`. 'colorthief3': `'#ffffff'` or `'#000000'`.
   */
  titleTextColor: string
  /** The color for body text on this color, in the same form. */
  bodyTextColor: string
  /**
   * True when node-vibrant derived the swatch from another role because no
   * palette color fit. A derived swatch has population 0 and proportion 0,
   * and its channels are integers as in node-vibrant's `hex` (section 5);
   * its `hsl` and text colors
   * come from the unrounded channels, as in node-vibrant.
   */
  derived: boolean
  /**
   * `population` divided by the sum of the populations of the palette that
   * the roles were selected from.
   */
  proportion: number
}

/**
 * The swatches. The keys are in the order of `swatchRoles`. A role is null
 * when no color fits it and none can be derived.
 */
export type Swatches = { [R in SwatchRole]: Swatch | null }

/**
 * The targets and weights of the node-vibrant generator. The defaults are
 * those of node-vibrant 4. `targetMutesSaturation` is also the lightness of
 * derived muted swatches, as in node-vibrant.
 */
export interface SwatchTargets {
  targetDarkLuma?: number | null | undefined
  maxDarkLuma?: number | null | undefined
  minLightLuma?: number | null | undefined
  targetLightLuma?: number | null | undefined
  minNormalLuma?: number | null | undefined
  targetNormalLuma?: number | null | undefined
  maxNormalLuma?: number | null | undefined
  targetMutesSaturation?: number | null | undefined
  maxMutesSaturation?: number | null | undefined
  targetVibrantSaturation?: number | null | undefined
  minVibrantSaturation?: number | null | undefined
  weightSaturation?: number | null | undefined
  weightLuma?: number | null | undefined
  weightPopulation?: number | null | undefined
}

export interface SelectSwatchesOptions {
  /**
   * - 'node-vibrant': the default generator of node-vibrant 4, including
   *   the derivation of empty roles. node-vibrant 3.2 differs only for
   *   palette colors or weights of 0 (section 5).
   * - 'colorthief3': `classifySwatches` of colorthief 3.5.
   *
   * Default: 'node-vibrant'.
   */
  generator?: 'node-vibrant' | 'colorthief3' | null | undefined
  /** Only with 'node-vibrant'. */
  targets?: SwatchTargets | null | undefined
}

/**
 * A palette color for `selectSwatchesSync`. A `PaletteColor` is valid. The
 * channels are finite numbers from 0 to 255 and can have fractions, as the
 * colors of a custom node-vibrant quantizer.
 */
export interface SwatchSource {
  r: number
  g: number
  b: number
  population: number
}

/**
 * Selects the swatches from a palette that the caller has. An empty palette
 * gives `null` for every role, as node-vibrant. A selected source with
 * fractional channels gives the channels of node-vibrant's `hex` (section
 * 5), and `hsl` and text colors from the source values. `population` is any
 * finite number of 0 or more and is returned as given.
 */
export declare function selectSwatchesSync(
  palette: readonly SwatchSource[],
  options?: SelectSwatchesOptions | null,
): Swatches

/**
 * The options of `extractSwatches`. The palette options default to the
 * preset of the generator: 'node-vibrant', or 'colorthief3' with 16 colors.
 */
export interface SwatchOptions extends PaletteOptions, SelectSwatchesOptions {}

/**
 * Builds a palette and selects the swatches: `extractPalette` and then
 * `selectSwatchesSync`. With the defaults, gives the same swatches as
 * node-vibrant 4 `Vibrant.from(png).getPalette()`.
 */
export declare function extractSwatches(
  images: ImageInput | readonly ImageInput[],
  options?: SwatchOptions | null,
): Promise<Swatches>
/** The synchronous form of `extractSwatches`. */
export declare function extractSwatchesSync(
  images: ImageInput | readonly ImageInput[],
  options?: SwatchOptions | null,
): Swatches

/** The dithering. The kernels and the defaults are those of image-q 4. */
export type DitherKernel =
  | 'none'
  | 'floyd-steinberg'
  | 'false-floyd-steinberg'
  | 'stucki'
  | 'atkinson'
  | 'jarvis'
  | 'burkes'
  | 'sierra'
  | 'two-sierra'
  | 'sierra-lite'
  | 'riemersma'

/**
 * A kernel and its options. An option that does not apply to the kernel
 * fails with ERR_INVALID_ARG_VALUE.
 */
export interface DitherOptions {
  kernel: DitherKernel
  /**
   * Multiply the diffused error by this value, from 0 to 1, for every
   * kernel except 'none'. This is not the curve of imagequant
   * `dithering_level`; for about its result, pass
   * `(1 - (1 - level) ** 2) * 15 / 16`. Default: 1.
   */
  strength?: number | null | undefined
  /**
   * `serpentine`, `minDistance`, and `gimpError` apply to every kernel
   * except 'none' and 'riemersma' (image-q `ErrorDiffusionArray`).
   * Alternate the scan direction of rows. Default: true.
   */
  serpentine?: boolean | null | undefined
  /**
   * Every kernel except 'none' and 'riemersma': do not diffuse the error of a pixel whose
   * distance to its palette color is less than this value. The distance is
   * between the original pixel and its palette color, divided by the
   * distance from (0, 0, 0, 0) to (255, 255, 255, 255): from 0 to 1, as
   * image-q `minimumColorDistanceToDither`. Default: 0.
   */
  minDistance?: number | null | undefined
  /** Every kernel except 'none' and 'riemersma': compute the error as GIMP does (image-q `calculateErrorLikeGIMP`). Default: false. */
  gimpError?: boolean | null | undefined
  /** 'riemersma' only. An integer from 2 to 1048576. Default: 16. */
  queueSize?: number | null | undefined
  /** 'riemersma' only. A finite number of 0 or more. Default: 1. */
  propagation?: number | null | undefined
}

/**
 * An image whose pixels are palette indices. Functions return it, and
 * `encode` accepts it. A caller can make one: `palette` can then be any
 * `ColorInput` array. An index that is not less than the palette length
 * fails with ERR_INVALID_IMAGE.
 */
export interface IndexedImage<P = PaletteColor> {
  width: number
  height: number
  /** 1 to 256 colors. For a returned image, `population` counts the pixels of this image. */
  palette: P[]
  /** `width * height` bytes, row-major: the palette index of each pixel. */
  data: Uint8Array
}

/** An indexed image that a function of this package returns. */
export interface IndexedImageBuffer extends IndexedImage<PaletteColor> {
  data: OwnedBuffer
  /** The palette as bytes: r, g, b, a for each color. */
  paletteData: OwnedBuffer
  /** The quality from 0 to 100 (section 5) when `quantize` has a `quality` option. Otherwise null. */
  quality: number | null
}

/**
 * Reorders the palette of an indexed image, as Pillow `remap_palette`:
 * `order[newIndex] = oldIndex`. Entries that are not less than the palette
 * length are allowed only after the last valid entry, and are ignored (so
 * `list(range(256))` is the identity); in another position they fail with
 * ERR_INVALID_ARG_VALUE, because Pillow then gives indices that do not match
 * the palette. A duplicate entry repeats the color, with the pixels at the
 * last position, as in Pillow. At most 256 entries. The colors that `order`
 * leaves out are dropped; a pixel that uses one fails with
 * ERR_INVALID_ARG_VALUE (Pillow maps it to index 0). A caller-made
 * `IndexedImage` gets populations counted from its pixels.
 */
export declare function remapPaletteSync<P>(image: IndexedImage<P>, order: readonly number[]): IndexedImageBuffer

/**
 * The output of `applyPalette` and `quantize`. 'indexed' returns an
 * `IndexedImageBuffer`, 'raw' returns a raw RGBA image, and encode options
 * return an encoded file. A PNG file is indexed in palette order unless
 * `colorType` is set.
 */
export type PaletteOutput = 'indexed' | ImageOutput

export interface ApplyPaletteOptions {
  /** Sets the defaults of `dither`, `distance`, `clearTransparent`, and `decode.orientation`. Default: null. */
  preset?: Preset | null | undefined
  /** A kernel name, or the kernel with options. Default: 'none'. */
  dither?: DitherKernel | DitherOptions | null | undefined
  /** The formula that finds the nearest palette color. Default: 'euclidean'. */
  distance?: ColorDistance | null | undefined
  /**
   * As `SampleOptions.clearTransparent`. Default: true when the palette has a
   * color with alpha below 255. image-q does not clear: pass false or its
   * preset for its pixels. gifenc does not clear either, but its remap
   * differs anyway (section 5 "Remapping"): for GIF transparency, keep the
   * default without a preset, or pass true (the preset 'gifenc' sets
   * false). For a GIF transparent index, give that palette entry
   * alpha 0 (`[0, 0, 0, 0]`, not `[0, 0, 0]`): an opaque entry gets no
   * transparent pixels, and the default is then false.
   */
  clearTransparent?: boolean | null | undefined
  /** The posterize step of `SampleOptions`, before the remap. */
  posterize?: SampleOptions['posterize']
  /** The decode options for an input that is an encoded file. */
  decode?: DecodeOptions | null | undefined
  /** Default: 'indexed'. */
  output?: PaletteOutput | null | undefined
}

/**
 * Maps each pixel of an image to a color of `palette`, and keeps the order
 * of `palette`. The input is a raw image or an encoded file. `palette` has
 * 1 or more colors, and 256 or fewer for 'indexed' output and indexed PNG
 * files.
 */
export declare function applyPalette(
  image: ImageInput,
  palette: readonly ColorInput[],
  options: ApplyPaletteOptions & { output: 'raw' },
): Promise<RawImageBuffer>
export declare function applyPalette(
  image: ImageInput,
  palette: readonly ColorInput[],
  options: ApplyPaletteOptions & { output: EncodeOptions },
): Promise<OwnedBuffer>
export declare function applyPalette(
  image: ImageInput,
  palette: readonly ColorInput[],
  options?: (ApplyPaletteOptions & { output?: 'indexed' | null | undefined }) | null,
): Promise<IndexedImageBuffer>
export declare function applyPalette(
  image: ImageInput,
  palette: readonly ColorInput[],
  options?: ApplyPaletteOptions | null,
): Promise<IndexedImageBuffer | RawImageBuffer | OwnedBuffer>
/** The synchronous form of `applyPalette`. */
export declare function applyPaletteSync(
  image: ImageInput,
  palette: readonly ColorInput[],
  options: ApplyPaletteOptions & { output: 'raw' },
): RawImageBuffer
export declare function applyPaletteSync(
  image: ImageInput,
  palette: readonly ColorInput[],
  options: ApplyPaletteOptions & { output: EncodeOptions },
): OwnedBuffer
export declare function applyPaletteSync(
  image: ImageInput,
  palette: readonly ColorInput[],
  options?: (ApplyPaletteOptions & { output?: 'indexed' | null | undefined }) | null,
): IndexedImageBuffer
export declare function applyPaletteSync(
  image: ImageInput,
  palette: readonly ColorInput[],
  options?: ApplyPaletteOptions | null,
): IndexedImageBuffer | RawImageBuffer | OwnedBuffer

export interface QualityOptions {
  /**
   * Fail with ERR_IMAGE_QUALITY when the quality of the result is less than
   * this value, from 0 to 100. Default: 0.
   */
  min?: number | null | undefined
  /**
   * Use the fewest colors, up to `colors`, whose quality reaches this value,
   * from 0 to 100. Must not be less than `min`. With 100 and no preset,
   * an image whose distinct colors that are not equal to a fixed color, plus the fixed colors, number `colors` or fewer keeps its colors exactly, for every algorithm (section 5).
   * Default: 100.
   */
  target?: number | null | undefined
}

export interface QuantizeOptions extends Omit<PaletteOptions, 'sort' | 'fallback'>, ApplyPaletteOptions {
  /**
   * The number of colors, including fixed colors: from 1 to 256 for
   * 'indexed' output and indexed PNG files, otherwise up to 2^31 - 1, and
   * the limit of the algorithm (see `PaletteOptions.colors` for the limits
   * and the duplicates of each algorithm). Without a preset and with
   * `quality.target` 100 (the default), an image whose distinct colors that are not equal to a fixed color, plus the fixed colors, number `colors` or fewer keeps its colors exactly, for
   * every algorithm (section 5), so 'neuquant' can return fewer entries.
   * Default: 256.
   */
  colors?: number | null | undefined
  /**
   * The order of the palette, after the fixed colors. 'none' keeps the order
   * of the algorithm. 'population' sorts by population, largest first.
   * 'transparent-first' puts the colors with alpha below 255 first and sorts
   * each group by population, as libimagequant does; it makes the tRNS chunk
   * of a PNG short. Default: 'none' with a preset, otherwise
   * 'transparent-first'.
   */
  sort?: 'none' | 'population' | 'transparent-first' | null | undefined
  /** Default: true when the algorithm supports alpha, otherwise false. */
  alpha?: boolean | null | undefined
  /**
   * 'nearest' maps each pixel to the nearest color. 'algorithm' uses the
   * mapping of 'median-cut', 'max-coverage', and 'octree' as Pillow
   * `Image.quantize` does; for the other algorithms it is 'nearest'.
   * 'algorithm' needs every pixel in the histogram and no dither. These
   * options conflict with it: a dither other than 'none', `region`,
   * `regionFraction`, `downscale > 1`, `maxDimension > 0`, `step > 1`,
   * `minAlpha > 0`, `whiteThreshold < 255`, `blackThreshold > 0`,
   * `minSaturation > 0`, and `fixedColors`. When a preset sets 'algorithm',
   * a conflicting option changes the mapping to 'nearest'; when the caller
   * sets 'algorithm', a conflicting option fails. `dither: 'none'` never
   * conflicts. With 'algorithm', `minAlpha` defaults to 0.
   * Default: 'nearest'.
   */
  mapping?: 'nearest' | 'algorithm' | null | undefined
  /** Quality limits. The quality is defined in section 5. */
  quality?: QualityOptions | null | undefined
}

/**
 * Reduces the colors of an image: builds a palette and maps the pixels to it,
 * with one decode. The palette order follows `sort`: the order of the
 * algorithm with a preset or `sort: 'none'`, otherwise 'transparent-first'.
 * Without a preset and with `quality.target` 100 (the default),
 * an image whose distinct colors that are not equal to a fixed color, plus the fixed colors, number `colors` or fewer keeps its colors, for every algorithm; a preset turns this off.
 * The sample
 * options apply only to the palette, except `clearTransparent` and `posterize`;
 * every pixel is mapped. `distance` applies to both steps.
 */
export declare function quantize(image: ImageInput, options: QuantizeOptions & { output: 'raw' }): Promise<RawImageBuffer>
export declare function quantize(image: ImageInput, options: QuantizeOptions & { output: EncodeOptions }): Promise<OwnedBuffer>
export declare function quantize(
  image: ImageInput,
  options?: (QuantizeOptions & { output?: 'indexed' | null | undefined }) | null,
): Promise<IndexedImageBuffer>
export declare function quantize(
  image: ImageInput,
  options?: QuantizeOptions | null,
): Promise<IndexedImageBuffer | RawImageBuffer | OwnedBuffer>
/** The synchronous form of `quantize`. */
export declare function quantizeSync(image: ImageInput, options: QuantizeOptions & { output: 'raw' }): RawImageBuffer
export declare function quantizeSync(image: ImageInput, options: QuantizeOptions & { output: EncodeOptions }): OwnedBuffer
export declare function quantizeSync(
  image: ImageInput,
  options?: (QuantizeOptions & { output?: 'indexed' | null | undefined }) | null,
): IndexedImageBuffer
export declare function quantizeSync(image: ImageInput, options?: QuantizeOptions | null): IndexedImageBuffer | RawImageBuffer | OwnedBuffer
