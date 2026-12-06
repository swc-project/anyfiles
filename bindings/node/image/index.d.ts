// The public type definitions of @swc/anyformat-image. See index.js.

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
  /** The format, or `null` when the format is not recognized. */
  result: DetectedFormat | null
  /** A stream that gives all of the bytes of the input. */
  stream: ReadableStream<Uint8Array>
}

/**
 * Identifies the image format of a stream. Reads chunks until it has the
 * bytes that `detectPrefixLenSync` asks for or the input ends.
 *
 * The returned `stream` gives all of the bytes of the input, including the
 * bytes that the function read. Use it in place of the input stream.
 */
export declare function detectStream(
  stream: ReadableStream<Uint8Array> | AsyncIterable<Uint8Array>,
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
  /** True when the image has an alpha channel or a tRNS chunk. */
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
 * the format has a decoder and is in `options.formats`.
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
   * Default: 'rgba'. 'auto' reduces the color type and keeps every pixel
   * unchanged; the file is not always smaller. 'rgb', 'gray', and
   * 'gray-alpha' can lose data.
   */
  colorType?: 'rgba' | 'rgb' | 'gray' | 'gray-alpha' | 'auto' | null | undefined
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

/** Encodes a raw image in the format that `options.format` selects. */
export declare function encode(image: RawImage, options: EncodeOptions): Promise<OwnedBuffer>
/** The synchronous form of `encode`. */
export declare function encodeSync(image: RawImage, options: EncodeOptions): OwnedBuffer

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

/**
 * The resampling filter of `resize`.
 *
 * - 'box': area average. Each channel of a target pixel, alpha too, is the
 *   mean of the source pixels that the target pixel covers, rounded half up.
 *   The channels are not premultiplied. When the target is larger than the
 *   source, each target pixel takes one source pixel.
 * - 'nearest': each target pixel takes the source pixel nearest to its
 *   center.
 */
export type ResizeFilter = 'box' | 'nearest'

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

export interface ResizeOptions {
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
export declare function resize(image: ImageInput, options: ResizeOptions): Promise<RawImageBuffer>
/** The synchronous form of `resize`. */
export declare function resizeSync(image: ImageInput, options: ResizeOptions & { output: EncodeOptions }): OwnedBuffer
export declare function resizeSync(image: ImageInput, options: ResizeOptions): RawImageBuffer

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
export declare function crop(image: ImageInput, rect: Rect, options?: CropOptions | null): Promise<RawImageBuffer>
/** The synchronous form of `crop`. */
export declare function cropSync(image: ImageInput, rect: Rect, options: CropOptions & { output: EncodeOptions }): OwnedBuffer
export declare function cropSync(image: ImageInput, rect: Rect, options?: CropOptions | null): RawImageBuffer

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
