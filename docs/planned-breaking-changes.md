# Planned breaking changes

API changes we want but which break semver, collected for a future 0.2
release. Non-breaking improvements do not belong here. Raising the minimum
supported rust version is not considered breaking.

Each entry says what changes and why. "Review" refers to the review of the
pathscale fork (pathscale/ps-less-avc), where several of these came up.

## Errors

- **Mark `Error` `#[non_exhaustive]`.** Without it, any new variant is a
  breaking change, which is what blocks a proper fix for the items below.
- **Replace `DataShapeProblem { msg: &'static str }` with a matchable reason**,
  e.g. `DataShapeProblem { reason: ShapeProblem }` with variants such as
  `ZeroSize`, `StrideTooSmall`, `DataTooShort`, `WidthNotEven`,
  `WidthNotMultipleOf4`, `MixedBitDepths` and `FrameChanged` (today's
  messages, as of 0.1.6). Callers can then react to a specific
  problem without comparing strings.
- **Split `UnsupportedImageSize`.** Since 0.1.6 it covers two unrelated
  causes: an odd color height (which 4:2:0 cropping cannot express) and a
  width or height above `LessEncoder::MAX_DIMENSION` (review P8). Use
  separate variants such as `OddCrop` and `TooLarge` (and `AllocationFailed`,
  if fallible allocation is ever added; see "NAL units").
- **Remove `UnsupportedFormat`.** It is never constructed.
- **Revisit `InconsistentState`.** After the writer rewrite (review P1) it
  only means "an earlier write failed with an I/O error". Rename it to say so
  (e.g. `WriterFailed`) or drop it.

## Images: parse, don't validate

- **Validated image construction.** `YCbCrImage`, `Planes` and `DataPlane`
  have public fields, so every encode must validate again, and nothing stops a
  frame from changing between `new` and `encode` (review P3/P4/P5). Instead,
  build them through constructors that check the geometry once and keep the
  fields private, e.g. `YCbCrImage::mono(plane, width, height) -> Result<Self>`
  and `YCbCrImage::ycbcr420(y, cb, cr, width, height) -> Result<Self>`.
- **Bit depth per image, not per plane.** Holding one `BitDepth` for all
  three planes makes mixed luma/chroma depths unrepresentable (review P4). If
  different luma and chroma depths are supported later (High profiles allow
  it), make that an explicit, separate field.
- **`NonZeroU32` for `width` and `height`.** Zero sizes cannot occur (review
  P5).
- **Struct variant for colour planes:** `Planes::YCbCr { y, cb, cr }` instead
  of a tuple inside a tuple variant.
- **`#[non_exhaustive]` on `BitDepth` and `Planes`**, so 10-bit, 4:2:2 or
  YCbCr 4:4:4 support can be added later without another break. (Lossless
  RGB had to be added in 0.1.6 as a separate `RgbImage` type because
  `Planes` is exhaustive.)
- **One input type for all formats.** 0.1.6 has `YCbCrImage` and `RgbImage`
  and therefore parallel methods: `LessEncoder::new` / `new_rgb`, `encode` /
  `encode_rgb`, `encode_annex_b_into` / `encode_rgb_annex_b_into` and
  `H264Writer::write` / `write_rgb`. Replace them with one image type, e.g.
  an enum with mono, YCbCr 4:2:0 and RGB variants (built by the validating
  constructors above), so each operation has one method. Internally the
  crate already works this way (the private `Frame` and `Format` enums).
- **`BitDepth::num_bits(self) -> u32` as a `const fn`**, taking `self` (it is
  `Copy`) and returning the type the rest of the API uses.

## NAL units

- **Make `RbspData::data` private.** An RBSP must end in
  `rbsp_trailing_bits` (H.264 7.3.2.11), which also means its last byte is
  never `0x00`. If it were, 7.4.1 would require a trailing `0x03`, which the
  EBSP conversion does not append, so the NAL unit would not conform. (The
  buffer size bound of review P9 holds for any input.) With a public
  `Vec<u8>`, any caller can create such an RBSP. Construct it only inside the
  crate, or check the trailing bits in a fallible constructor.
- **Derive `Copy` for `NalRefIdc` and `NalUnitType`.** They are plain
  field-less enums. cargo-semver-checks counts adding `Copy` as breaking
  (closures then capture by reference instead of by move), so 0.1.6 derives
  only `Clone`.
- **`InitialNalUnits::IntoIter = core::array::IntoIter<NalUnit, 3>`**
  instead of `alloc::vec::IntoIter`, so iterating does not allocate.
- **Fallible serialization (review P10): probably not needed.** The
  non-breaking part is done in 0.1.6: `NalUnit::write_annex_b` /
  `write_nal_unit` and `LessEncoder::encode_annex_b_into` append to a
  caller-provided `Vec`, and `max_annex_b_len` / `max_nal_unit_len` say how
  much capacity to obtain (e.g. with `Vec::try_reserve`). With that, callers
  control the large per-frame allocations. What remains infallible:
  `LessEncoder::new` (SPS, PPS, the first picture and the encoder's scratch
  buffer), `encode` (by design), and the encoder's scratch buffer growing on
  the first `encode_annex_b_into`. Only if someone needs those to be fallible
  too: add `try_` variants returning `AllocationFailed` (which needs the
  `#[non_exhaustive]` change above).
- **Consider making the buffer-reusing methods primary**, e.g. renaming
  `encode_annex_b_into` to `encode` and the allocating variants to
  `encode_to_vec` / `to_vec`, once there's experience with the new API.

## Writer and encoder

- **`H264Writer::new(w) -> Self`.** It cannot fail, but returns `Result`.
- **Encoder options, if they become necessary.** The VUI is fixed today:
  full range, and for RGB the identity matrix with colour primaries and
  transfer characteristics "unspecified" (as x264 writes for lossless RGB).
  If callers need to declare known values (e.g. sRGB primaries and transfer
  for a camera documented as sRGB), add a `#[non_exhaustive]` options struct
  with `Default` and typed enums for Tables E-3 and E-4, taken by a new
  constructor. That part is not breaking and can come in any 0.1.x; for 0.2,
  consider making the options the only way to construct an encoder.

## SEI

- **Typed UUID.** Consider a newtype for the 16-byte `uuid` of
  `UserDataUnregistered` instead of a bare `[u8; 16]` public field. Low
  priority.
