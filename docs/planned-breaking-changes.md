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
  `StrideTooSmall`, `TooFewRows`, `WidthNotEven`, `WidthNotMultipleOf4`,
  `MixedBitDepths` and `FrameChanged`. Callers can then react to a specific
  problem without comparing strings.
- **Split `UnsupportedImageSize`.** Today it covers odd crop sizes, and its
  `Display` text ("even width and height required") is wrong for anything else
  it might cover (oversized frames, allocation failure; review P8/P10). Use
  separate variants such as `OddCrop`, `TooLarge` and `AllocationFailed`.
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
  4:4:4 support can be added later without another break.
- **`BitDepth::num_bits(self) -> u32` as a `const fn`**, taking `self` (it is
  `Copy`) and returning the type the rest of the API uses.

## NAL units

- **Make `RbspData::data` private.** An RBSP must end in
  `rbsp_trailing_bits` (H.264 7.3.2.11). The emulation-prevention buffer bound
  (review P9) relies on the last byte never being `0x00`. With a public
  `Vec<u8>`, any caller can break that invariant. Construct it only inside the
  crate, or check the trailing bits in a fallible constructor.
- **`InitialNalUnits::IntoIter = core::array::IntoIter<NalUnit, 3>`**
  instead of `alloc::vec::IntoIter`, so iterating does not allocate.
- **Fallible serialization (review P10)**, if wanted for wasm or no_std
  users: `NalUnit::to_annex_b_data` and `to_nal_unit` return
  `Result<Vec<u8>, Error>` and report `AllocationFailed`. Adding `try_*`
  variants alone would not break anything, but only makes sense once the error
  variant above exists.

## Writer and encoder

- **`H264Writer::new(w) -> Self`.** It cannot fail, but returns `Result`.

## SEI

- **Typed UUID.** Consider a newtype for the 16-byte `uuid` of
  `UserDataUnregistered` instead of a bare `[u8; 16]` public field. Low
  priority.
